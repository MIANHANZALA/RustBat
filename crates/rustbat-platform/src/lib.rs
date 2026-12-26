//! Windows platform integration helpers (opt-in associations, long paths, printing descriptors).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[cfg(windows)]
mod win_certs;
#[cfg(windows)]
mod win_print;

#[cfg(windows)]
pub use win_certs::{
    CertChainReport, CertTrustStatus, StoreCertDetail, WindowsSignedDigest,
    list_windows_store_cert_details, sign_digest_with_windows_cert, verify_cert_chain_windows,
};
#[cfg(windows)]
pub use win_print::{
    default_windows_printer_native, list_windows_printers_native, print_rgba_pages_native,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaPage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[cfg(windows)]
pub fn print_png_pages_native(
    pages: &[PrintPageImage],
    opts: &PrintOptions,
    output_file: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut decoded = Vec::with_capacity(pages.len());
    for page in pages {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&page.png_bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| {
            PlatformError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("PNG decode failed: {e}"),
            ))
        })?;
        let mut buf = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| PlatformError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "PNG dimensions are too large"
                )))?
        ];
        let info = reader.next_frame(&mut buf).map_err(|e| {
            PlatformError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("PNG decode failed: {e}"),
            ))
        })?;
        let pixels = png_to_rgba(
            &buf[..info.buffer_size()],
            info.color_type,
            info.bit_depth,
            info.width,
            info.height,
        )?;
        decoded.push(RgbaPage {
            width: info.width,
            height: info.height,
            pixels,
        });
    }
    print_rgba_pages_native(&decoded, opts, output_file, cancel)
}

#[cfg(windows)]
#[allow(clippy::chunks_exact_to_as_chunks)]
fn png_to_rgba(
    data: &[u8],
    color: png::ColorType,
    depth: png::BitDepth,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    if depth != png::BitDepth::Eight {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "only 8-bit PNG pages are supported",
        )));
    }
    let n = width as usize * height as usize;
    let mut out = Vec::with_capacity(n * 4);
    match color {
        png::ColorType::Rgba => out.extend_from_slice(data),
        png::ColorType::Rgb => {
            for p in data.chunks_exact(3) {
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        png::ColorType::Grayscale => {
            for &v in data {
                out.extend_from_slice(&[v, v, v, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for p in data.chunks_exact(2) {
                out.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        png::ColorType::Indexed => {
            return Err(PlatformError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "indexed PNG output was not expanded by decoder",
            )));
        }
    }
    Ok(out)
}

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("Platform operation unsupported on this OS")]
    Unsupported,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, PlatformError>;

/// Validate the portable inputs required by Windows certificate signing.
pub fn validate_windows_signing_input(thumbprint_hex: &str, sha256_digest: &[u8]) -> Result<()> {
    if thumbprint_hex.trim().is_empty() {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "certificate thumbprint is missing",
        )));
    }
    if sha256_digest.len() != 32 {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "SHA-256 digest must contain exactly 32 bytes",
        )));
    }
    let normalized: String = thumbprint_hex
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != ':')
        .collect();
    if normalized.is_empty() || !normalized.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "certificate thumbprint must be hexadecimal",
        )));
    }
    if !normalized.len().is_multiple_of(2) {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "certificate thumbprint must contain complete hexadecimal bytes",
        )));
    }
    Ok(())
}

/// Paper stock requested for native printing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaperSize {
    #[default]
    Letter,
    Legal,
    A4,
    A3,
}

/// Duplex orientation requested for native printing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DuplexMode {
    #[default]
    Simplex,
    LongEdge,
    ShortEdge,
}

impl PaperSize {
    /// Windows `DMPAPER_*` value used by `DEVMODEW.dmPaperSize`.
    #[must_use]
    pub const fn win32_dm_paper_size(self) -> i16 {
        match self {
            Self::Letter => 1,
            Self::Legal => 5,
            Self::A3 => 8,
            Self::A4 => 9,
        }
    }
}

impl DuplexMode {
    /// Windows `DMDUP_*` value used by `DEVMODEW.dmDuplex`.
    #[must_use]
    pub const fn win32_dm_duplex(self) -> i16 {
        match self {
            Self::Simplex => 1,
            Self::LongEdge => 2,
            Self::ShortEdge => 3,
        }
    }
}

/// Parse a 1-based page selection. Empty input and `All` select every page.
pub fn parse_page_range(spec: &str, total_pages: usize) -> Result<Vec<usize>> {
    let invalid = || {
        PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid page range",
        ))
    };
    let spec = spec.trim();
    if spec.is_empty() || spec.eq_ignore_ascii_case("all") {
        return Ok((1..=total_pages).collect());
    }
    let mut pages = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err(invalid());
        }
        if let Some((first, last)) = part.split_once('-') {
            let first = first.trim().parse::<usize>().map_err(|_| invalid())?;
            let last = last.trim().parse::<usize>().map_err(|_| invalid())?;
            if first == 0 || first > last || last > total_pages {
                return Err(invalid());
            }
            pages.extend(first..=last);
        } else {
            let page = part.parse::<usize>().map_err(|_| invalid())?;
            if page == 0 || page > total_pages {
                return Err(invalid());
            }
            pages.push(page);
        }
    }
    Ok(pages)
}

/// One PNG page to send to a Windows printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintPageImage {
    pub png_bytes: Vec<u8>,
}

/// Print pre-rendered PNG pages through native Windows GDI.
pub fn print_png_pages_to_windows_printer(
    pages: &[PrintPageImage],
    opts: &PrintOptions,
    output_file_for_virtual_printer: Option<&Path>,
) -> Result<()> {
    if pages.is_empty() {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "at least one page is required",
        )));
    }
    if opts.copies == 0 {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "copies must be at least one",
        )));
    }
    if opts.copies > i16::MAX as u32 {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "copies exceeds the Windows printer limit",
        )));
    }
    if pages
        .iter()
        .any(|page| !page.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
    {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "each page must contain PNG data",
        )));
    }
    #[cfg(windows)]
    {
        print_png_pages_native(
            pages,
            opts,
            output_file_for_virtual_printer,
            &AtomicBool::new(false),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (opts, output_file_for_virtual_printer);
        Err(PlatformError::Unsupported)
    }
}

/// User-selected settings for a native PDF print request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrintOptions {
    pub printer_name: Option<String>,
    pub copies: u32,
    pub page_range: Option<String>,
    pub landscape: bool,
    pub duplex: bool,
    pub paper_size: PaperSize,
    pub duplex_mode: DuplexMode,
    pub grayscale: bool,
    pub fit_to_page: bool,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            printer_name: None,
            copies: 1,
            page_range: None,
            landscape: false,
            duplex: false,
            paper_size: PaperSize::Letter,
            duplex_mode: DuplexMode::Simplex,
            grayscale: false,
            fit_to_page: true,
        }
    }
}

/// Ensure long Windows paths retain Unicode and avoid the 260-char `MAX_PATH` limit.
#[must_use]
pub fn normalize_windows_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if cfg!(windows) && s.len() >= 240 && !s.starts_with(r"\\?\") && path.is_absolute() {
        PathBuf::from(format!(r"\\?\{s}"))
    } else {
        path.to_path_buf()
    }
}

/// Format an opt-in command string for opening PDFs with `RustBat`.
#[must_use]
pub fn open_with_command(exe_path: &Path) -> String {
    format!("\"{}\" \"%1\"", exe_path.display())
}

/// Preview the command used by a Windows file association without changing the registry.
#[must_use]
pub fn file_association_preview(exe_path: &Path) -> String {
    open_with_command(exe_path)
}

/// Return installed printer names. Discovery failures are treated as an empty list.
#[must_use]
pub fn list_windows_printers() -> Vec<String> {
    #[cfg(windows)]
    {
        list_windows_printers_native().unwrap_or_default()
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// Request printing through the OS PDF handler using the supported native options.
/// Options unsupported by the shell based handler fail explicitly instead of being ignored.
pub fn print_pdf_with_options(path: &Path, opts: &PrintOptions) -> Result<()> {
    if !path.is_file() {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "PDF file not found",
        )));
    }
    if opts.copies == 0 {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "copies must be at least one",
        )));
    }
    #[cfg(windows)]
    {
        let _ = opts;
        Err(PlatformError::Unsupported)
    }
    #[cfg(not(windows))]
    {
        let _ = opts;
        Err(PlatformError::Unsupported)
    }
}

/// Request the operating system's native print handler for a local PDF file.
pub fn print_pdf_file(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "PDF file not found",
        )));
    }
    #[cfg(windows)]
    {
        let _ = path;
        Err(PlatformError::Unsupported)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(PlatformError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_signing_input_rejects_missing_thumbprint_and_invalid_digest() {
        assert!(validate_windows_signing_input("", &[0; 32]).is_err());
        assert!(validate_windows_signing_input("ABC", &[0; 32]).is_err());
        assert!(validate_windows_signing_input("AA:BB", &[0; 31]).is_err());
        assert!(validate_windows_signing_input("AA:BB", &[]).is_err());
        assert!(validate_windows_signing_input("not-hex", &[0; 32]).is_err());
        assert!(validate_windows_signing_input("AA:BB", &[0; 32]).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn sign_digest_rejects_invalid_inputs_before_certificate_store_access() {
        for thumbprint in ["", "not-hex", "ABC"] {
            assert!(sign_digest_with_windows_cert(thumbprint, &[0; 32]).is_err());
        }
        for digest in [&[][..], &[0; 31][..], &[0; 33][..]] {
            assert!(sign_digest_with_windows_cert("AABB", digest).is_err());
        }
    }

    #[test]
    fn parses_page_range_forms_and_checks_bounds() {
        assert_eq!(parse_page_range("", 5).unwrap(), vec![1, 2, 3, 4, 5]);
        assert_eq!(parse_page_range(" All ", 3).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_page_range("2", 4).unwrap(), vec![2]);
        assert_eq!(
            parse_page_range("1, 3-5,2", 5).unwrap(),
            vec![1, 3, 4, 5, 2]
        );
        for invalid in ["0", "6", "3-2", "1-6", "1,,2", "1-x", "1-2-3"] {
            assert!(parse_page_range(invalid, 5).is_err(), "accepted {invalid}");
        }
    }

    #[test]
    fn maps_paper_and_duplex_to_devmode_values() {
        assert_eq!(PaperSize::Letter.win32_dm_paper_size(), 1);
        assert_eq!(PaperSize::Legal.win32_dm_paper_size(), 5);
        assert_eq!(PaperSize::A3.win32_dm_paper_size(), 8);
        assert_eq!(PaperSize::A4.win32_dm_paper_size(), 9);
        assert_eq!(DuplexMode::Simplex.win32_dm_duplex(), 1);
        assert_eq!(DuplexMode::LongEdge.win32_dm_duplex(), 2);
        assert_eq!(DuplexMode::ShortEdge.win32_dm_duplex(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn windows_cert_chain_rejects_empty_and_invalid_der() {
        let empty = verify_cert_chain_windows(&[]).unwrap();
        assert_eq!(empty.status, CertTrustStatus::Invalid);
        let invalid = verify_cert_chain_windows(b"not-valid-x509-der").unwrap();
        assert_eq!(invalid.status, CertTrustStatus::Invalid);
        // Also ensure read-only CurrentUser\MY store enumeration completes without panicking.
        let _ = list_windows_store_cert_details().unwrap();
    }

    #[test]
    fn builds_quoted_open_with_command() {
        let cmd = open_with_command(Path::new(r"C:\Program Files\RustBat\RustBat.exe"));
        assert_eq!(cmd, r#""C:\Program Files\RustBat\RustBat.exe" "%1""#);
    }

    #[test]
    fn association_preview_is_the_open_command_without_side_effects() {
        let path = Path::new(r"C:\Program Files\RustBat\RustBat.exe");
        assert_eq!(file_association_preview(path), open_with_command(path));
    }

    #[test]
    fn print_rejects_missing_files_and_zero_copies() {
        let missing = Path::new("this-file-does-not-exist-rustbat.pdf");
        assert!(matches!(
            print_pdf_with_options(missing, &PrintOptions::default()),
            Err(PlatformError::Io(_))
        ));

        let opts = PrintOptions {
            copies: 0,
            ..PrintOptions::default()
        };
        let existing = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(matches!(
            print_pdf_with_options(&existing, &opts),
            Err(PlatformError::Io(_))
        ));
    }

    #[test]
    fn printer_listing_is_empty_off_windows() {
        let _ = list_windows_printers();
        if !cfg!(windows) {
            assert!(list_windows_printers().is_empty());
        }
    }

    #[cfg(windows)]
    #[test]
    fn microsoft_print_to_pdf_writes_a_pdf_when_available() {
        let printers = list_windows_printers_native().unwrap_or_default();
        let Some(printer) = printers
            .into_iter()
            .find(|name| name.eq_ignore_ascii_case("Microsoft Print to PDF"))
        else {
            return;
        };
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "rustbat-print-test-{}-{unique}.pdf",
            std::process::id()
        ));
        let page = RgbaPage {
            width: 2,
            height: 2,
            pixels: vec![
                240, 30, 50, 255, 30, 200, 70, 255, 40, 70, 230, 255, 230, 220, 30, 255,
            ],
        };
        let opts = PrintOptions {
            printer_name: Some(printer),
            ..PrintOptions::default()
        };
        let result = print_rgba_pages_native(&[page], &opts, Some(&path), &AtomicBool::new(false));
        let exists = path.is_file();
        let bytes = std::fs::read(&path).ok();
        let _ = std::fs::remove_file(&path);
        result.expect("Microsoft Print to PDF job should complete");
        assert!(exists, "virtual printer should create the PDF");
        let bytes = bytes.expect("virtual printer output should be readable");
        assert!(!bytes.is_empty());
        assert!(bytes.starts_with(b"%PDF"));
    }

    #[test]
    fn png_print_requires_pages_and_at_least_one_copy() {
        let empty: [PrintPageImage; 0] = [];
        assert!(
            print_png_pages_to_windows_printer(&empty, &PrintOptions::default(), None).is_err()
        );
        let valid_header = [PrintPageImage {
            png_bytes: b"\x89PNG\r\n\x1a\npage".to_vec(),
        }];
        let no_copies = PrintOptions {
            copies: 0,
            ..PrintOptions::default()
        };
        assert!(print_png_pages_to_windows_printer(&valid_header, &no_copies, None).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn native_print_honors_pre_cancelled_request() {
        use std::sync::atomic::AtomicBool;
        let cancelled = AtomicBool::new(true);
        let page = RgbaPage {
            width: 1,
            height: 1,
            pixels: vec![0, 0, 0, 255],
        };
        assert!(matches!(
            print_rgba_pages_native(&[page], &PrintOptions::default(), None, &cancelled),
            Err(PlatformError::Io(_))
        ));
    }

    #[test]
    fn png_print_validates_input_and_reports_unsupported_platform() {
        assert!(matches!(
            print_png_pages_to_windows_printer(&[], &PrintOptions::default(), None),
            Err(PlatformError::Io(_))
        ));
        let pages = [PrintPageImage {
            png_bytes: b"bad".to_vec(),
        }];
        assert!(matches!(
            print_png_pages_to_windows_printer(&pages, &PrintOptions::default(), None),
            Err(PlatformError::Io(_))
        ));
        let pages = [PrintPageImage {
            png_bytes: b"\x89PNG\r\n\x1a\nfixture".to_vec(),
        }];
        let opts = PrintOptions {
            copies: 0,
            ..PrintOptions::default()
        };
        assert!(matches!(
            print_png_pages_to_windows_printer(&pages, &opts, None),
            Err(PlatformError::Io(_))
        ));
        if !cfg!(windows) {
            assert!(matches!(
                print_png_pages_to_windows_printer(&pages, &PrintOptions::default(), None),
                Err(PlatformError::Unsupported)
            ));
        }
    }
}
