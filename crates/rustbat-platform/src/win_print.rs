use crate::{DuplexMode, PlatformError, PrintOptions, Result, RgbaPage, parse_page_range};
use std::{
    ffi::c_void,
    mem::size_of,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::{
        Foundation::GetLastError,
        Graphics::{
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDCW, DEVMODEW, DIB_RGB_COLORS,
                DM_COPIES, DM_DUPLEX, DM_ORIENTATION, DM_OUT_BUFFER, DM_PAPERSIZE,
                DMDUP_HORIZONTAL, DMDUP_SIMPLEX, DMDUP_VERTICAL, DMORIENT_LANDSCAPE,
                DMORIENT_PORTRAIT, DeleteDC, GetDeviceCaps, HORZRES, SRCCOPY, StretchDIBits,
                VERTRES,
            },
            Printing::{
                ClosePrinter, DocumentPropertiesW, EnumPrintersW, GetDefaultPrinterW, OpenPrinterW,
                PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_INFO_4W,
            },
        },
    },
    core::PCWSTR,
};

#[repr(C)]
struct DocInfoW {
    cb_size: i32,
    doc_name: PCWSTR,
    output: PCWSTR,
    datatype: PCWSTR,
    kind: u32,
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn StartDocW(hdc: windows::Win32::Graphics::Gdi::HDC, info: *const DocInfoW) -> i32;
    fn StartPage(hdc: windows::Win32::Graphics::Gdi::HDC) -> i32;
    fn EndPage(hdc: windows::Win32::Graphics::Gdi::HDC) -> i32;
    fn EndDoc(hdc: windows::Win32::Graphics::Gdi::HDC) -> i32;
    fn AbortDoc(hdc: windows::Win32::Graphics::Gdi::HDC) -> i32;
}

fn win_error(what: &str) -> PlatformError {
    let code = unsafe { GetLastError().0 };
    PlatformError::Io(std::io::Error::other(format!(
        "{what} failed (Win32 error {code})"
    )))
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn list_windows_printers_native() -> Result<Vec<String>> {
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let mut needed = 0u32;
    let mut returned = 0u32;
    let _ = unsafe { EnumPrintersW(flags, PCWSTR::null(), 4, None, &mut needed, &mut returned) };
    if needed == 0 {
        return Ok(Vec::new());
    }
    let info_size = size_of::<PRINTER_INFO_4W>();
    let byte_len = needed as usize;
    let mut storage = vec![0u64; byte_len.div_ceil(size_of::<u64>())];
    let buffer_len = storage.len().saturating_mul(size_of::<u64>());
    let buffer =
        unsafe { std::slice::from_raw_parts_mut(storage.as_mut_ptr().cast::<u8>(), buffer_len) };
    unsafe {
        EnumPrintersW(
            flags,
            PCWSTR::null(),
            4,
            Some(buffer),
            &mut needed,
            &mut returned,
        )
    }
    .map_err(|e| PlatformError::Io(std::io::Error::other(format!("EnumPrintersW failed: {e}"))))?;
    let entries_len = returned as usize;
    let required_len = entries_len.checked_mul(info_size).ok_or_else(|| {
        PlatformError::Io(std::io::Error::other(
            "EnumPrintersW entry count overflowed",
        ))
    })?;
    if required_len > buffer_len {
        return Err(PlatformError::Io(std::io::Error::other(
            "EnumPrintersW returned more entries than fit in its buffer",
        )));
    }
    let entries = unsafe {
        std::slice::from_raw_parts(storage.as_ptr().cast::<PRINTER_INFO_4W>(), entries_len)
    };
    Ok(entries
        .iter()
        .filter_map(|p| unsafe { p.pPrinterName.to_string().ok() })
        .collect())
}

pub fn default_windows_printer_native() -> Result<Option<String>> {
    let mut n = 0u32;
    unsafe {
        let _ = GetDefaultPrinterW(windows::core::PWSTR::null(), &mut n);
    }
    if n == 0 {
        return Ok(None);
    }
    let mut b = vec![0u16; n as usize];
    if unsafe { GetDefaultPrinterW(windows::core::PWSTR(b.as_mut_ptr()), &mut n) }.0 == 0 {
        return Err(win_error("GetDefaultPrinterW"));
    }
    if let Some(last) = b.iter().position(|c| *c == 0) {
        b.truncate(last);
    }
    Ok(Some(String::from_utf16_lossy(&b)))
}

#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn print_rgba_pages_native(
    pages: &[RgbaPage],
    opts: &PrintOptions,
    output_file: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<()> {
    if pages.is_empty() {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "at least one page is required",
        )));
    }
    let selected_pages = parse_page_range(opts.page_range.as_deref().unwrap_or(""), pages.len())?;
    if opts.copies == 0 || opts.copies > i16::MAX as u32 {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "copies must be between 1 and 32767",
        )));
    }
    for p in pages {
        let expected = (p.width as usize)
            .checked_mul(p.height as usize)
            .and_then(|v| v.checked_mul(4));
        if p.width == 0 || p.height == 0 || expected != Some(p.pixels.len()) {
            return Err(PlatformError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid RGBA page dimensions or buffer length",
            )));
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "printing cancelled",
        )));
    }
    let name = match &opts.printer_name {
        Some(s) => s.clone(),
        None => default_windows_printer_native()?.ok_or_else(|| {
            PlatformError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no default printer is configured",
            ))
        })?,
    };
    let printer = wide(&name);
    let driver = wide("WINSPOOL");
    let mut devmode_words = None;
    let mut printer_handle = windows::Win32::Foundation::HANDLE::default();
    if unsafe { OpenPrinterW(PCWSTR(printer.as_ptr()), &mut printer_handle, None) }.is_ok() {
        let required = unsafe {
            DocumentPropertiesW(
                windows::Win32::Foundation::HWND::default(),
                printer_handle,
                PCWSTR(printer.as_ptr()),
                None,
                None,
                0,
            )
        };
        if required >= size_of::<DEVMODEW>() as i32 {
            let word_count = (required as usize).div_ceil(size_of::<u64>());
            let mut storage = vec![0u64; word_count];
            let dm = storage.as_mut_ptr().cast::<DEVMODEW>();
            let status = unsafe {
                DocumentPropertiesW(
                    windows::Win32::Foundation::HWND::default(),
                    printer_handle,
                    PCWSTR(printer.as_ptr()),
                    Some(dm),
                    None,
                    DM_OUT_BUFFER.0,
                )
            };
            if status >= 0 {
                unsafe {
                    (*dm).dmFields |= DM_ORIENTATION | DM_PAPERSIZE | DM_DUPLEX | DM_COPIES;
                    (*dm).Anonymous1.Anonymous1.dmOrientation = if opts.landscape {
                        DMORIENT_LANDSCAPE as i16
                    } else {
                        DMORIENT_PORTRAIT as i16
                    };
                    (*dm).Anonymous1.Anonymous1.dmPaperSize = opts.paper_size.win32_dm_paper_size();
                    (*dm).dmDuplex = match if opts.duplex && opts.duplex_mode == DuplexMode::Simplex
                    {
                        DuplexMode::LongEdge
                    } else {
                        opts.duplex_mode
                    } {
                        DuplexMode::Simplex => DMDUP_SIMPLEX,
                        DuplexMode::LongEdge => DMDUP_VERTICAL,
                        DuplexMode::ShortEdge => DMDUP_HORIZONTAL,
                    };
                    (*dm).Anonymous1.Anonymous1.dmCopies = opts.copies as i16;
                }
                devmode_words = Some(storage);
            }
        }
        let _ = unsafe { ClosePrinter(printer_handle) };
    }
    let devmode_ptr = devmode_words
        .as_ref()
        .map(|v| v.as_ptr().cast::<DEVMODEW>());
    let software_copies = if devmode_ptr.is_some() {
        1
    } else {
        opts.copies
    };
    let hdc = unsafe {
        CreateDCW(
            PCWSTR(driver.as_ptr()),
            PCWSTR(printer.as_ptr()),
            PCWSTR::null(),
            devmode_ptr,
        )
    };
    if hdc.0.is_null() {
        return Err(win_error("CreateDCW"));
    }
    let mut doc_name = wide("RustBat document");
    let output = output_file.map(|p| wide(&p.to_string_lossy()));
    let info = DocInfoW {
        cb_size: size_of::<DocInfoW>() as i32,
        doc_name: PCWSTR(doc_name.as_mut_ptr()),
        output: output
            .as_ref()
            .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
        datatype: PCWSTR::null(),
        kind: 0,
    };
    let mut started = false;
    let result = (|| {
        if unsafe { StartDocW(hdc, &info) } <= 0 {
            return Err(win_error("StartDocW"));
        }
        started = true;
        let page_w = unsafe { GetDeviceCaps(hdc, HORZRES) }.max(1);
        let page_h = unsafe { GetDeviceCaps(hdc, VERTRES) }.max(1);
        for _copy in 0..software_copies {
            for page_number in &selected_pages {
                let page = &pages[*page_number - 1];
                if cancel.load(Ordering::Relaxed) {
                    return Err(PlatformError::Io(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "printing cancelled",
                    )));
                }
                let mut pixels = Vec::with_capacity(page.pixels.len());
                for px in page.pixels.chunks_exact(4) {
                    if opts.grayscale {
                        let gray = (0.2126 * f64::from(px[0])
                            + 0.7152 * f64::from(px[1])
                            + 0.0722 * f64::from(px[2]))
                        .round() as u8;
                        pixels.extend_from_slice(&[gray, gray, gray, 0]);
                    } else {
                        pixels.extend_from_slice(&[px[2], px[1], px[0], 0]);
                    }
                }
                let (dw, dh) = (page_w, page_h);
                let scale = if opts.fit_to_page {
                    (dw as f64 / page.width as f64).min(dh as f64 / page.height as f64)
                } else {
                    1.0
                };
                let (w, h) = (
                    (page.width as f64 * scale) as i32,
                    (page.height as f64 * scale) as i32,
                );
                let (x, y) = ((dw - w) / 2, (dh - h) / 2);
                if unsafe { StartPage(hdc) } <= 0 {
                    return Err(win_error("StartPage"));
                }
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: page.width as i32,
                        biHeight: -(page.height as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        biSizeImage: pixels.len() as u32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let rc = unsafe {
                    StretchDIBits(
                        hdc,
                        x,
                        y,
                        w,
                        h,
                        0,
                        0,
                        page.width as i32,
                        page.height as i32,
                        Some(pixels.as_ptr().cast::<c_void>()),
                        &bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    )
                };
                if rc == 0 || rc == -1 {
                    return Err(win_error("StretchDIBits"));
                }
                if unsafe { EndPage(hdc) } <= 0 {
                    return Err(win_error("EndPage"));
                }
            }
        }
        if unsafe { EndDoc(hdc) } <= 0 {
            return Err(win_error("EndDoc"));
        }
        started = false;
        Ok(())
    })();
    if result.is_err() && started {
        unsafe {
            AbortDoc(hdc);
        }
    }
    unsafe {
        let _ = DeleteDC(hdc);
    }
    result
}
