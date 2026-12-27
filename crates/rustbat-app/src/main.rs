//! RustBat native desktop application entrypoint.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use iced::{Font, Size, Subscription, Task, Theme, keyboard, window};
use rustbat_convert::{
    compare_documents, compress_pdf, export_docx, export_html, export_markdown, export_page_png,
    export_pptx, export_svg, export_xlsx, merge_pdfs, split_pdf_range,
};
use rustbat_core::{config::AppConfig, logging, panic as rb_panic, paths::AppPaths};
use rustbat_design::motion;
use rustbat_editor::{
    EditorHistory, InstalledFont, TextAlign, TextFontFamily, TextStyle, WatermarkColor,
    add_page_numbers, add_watermark, apply_inline_region_edit, delete_page, duplicate_page,
    edit_text_line_in_place, extract_clickable_text_lines, extract_editable_page_text,
    insert_styled_text_box, list_installed_pc_fonts, reorder_pages, replace_page_text_styled,
    rewrite_page_text_styled, rotate_page,
};
use rustbat_pdf::{PdfDocument, create_test_pdf};
use rustbat_render::{AsyncRenderPool, RenderRequest};
use rustbat_security::{sanitize_document, scrub_metadata};
use rustbat_storage::{ReadingState, SessionState, Storage};
use rustbat_ui::{DialogKind, Message, RustBatUi};

#[derive(Debug, Clone)]
struct CliArgs {
    parity_fixture: bool,
    parity_capture: bool,
    parity_out: PathBuf,
    parity_screens: Vec<String>,
    parity_width: f32,
    parity_height: f32,
    parity_scale: Option<f32>,
    parity_suffix: String,
    open_files: Vec<PathBuf>,
}

impl CliArgs {
    fn parse() -> Self {
        let mut args = std::env::args().skip(1);
        let mut parity_fixture = false;
        let mut parity_capture = false;
        let mut parity_out = PathBuf::from("ui-validation/native");
        let mut parity_screens = vec!["home".to_string()];
        let mut parity_width = 1707.0f32;
        let mut parity_height = 1067.0f32;
        let mut parity_scale = None;
        let mut parity_suffix = "2560x1600_150".to_string();
        let mut open_files = Vec::new();

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--parity-fixture" => parity_fixture = true,
                "--parity-capture" => parity_capture = true,
                "--parity-out" => {
                    if let Some(v) = args.next() {
                        parity_out = PathBuf::from(v);
                    }
                }
                "--parity-screens" => {
                    if let Some(v) = args.next() {
                        parity_screens = v
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                    }
                }
                "--parity-width" => {
                    if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                        parity_width = v;
                    }
                }
                "--parity-height" => {
                    if let Some(v) = args.next().and_then(|s| s.parse().ok()) {
                        parity_height = v;
                    }
                }
                "--parity-scale" => {
                    if let Some(v) = args
                        .next()
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| v.is_finite() && *v > 0.0)
                    {
                        parity_scale = Some(v);
                    }
                }
                "--parity-suffix" => {
                    if let Some(v) = args.next() {
                        parity_suffix = v;
                    }
                }
                other if !other.starts_with('-') => {
                    open_files.push(PathBuf::from(other));
                }
                _ => {}
            }
        }
        Self {
            parity_fixture,
            parity_capture,
            parity_out,
            parity_screens,
            parity_width,
            parity_height,
            parity_scale,
            parity_suffix,
            open_files,
        }
    }
}

#[derive(Debug, Clone)]
enum AppMsg {
    Ui(Message),
    CaptureStep,
    ScreenshotSaved(window::Id, window::Screenshot),
    KeyPressed(keyboard::Key, keyboard::Modifiers),
    ModifiersChanged(keyboard::Modifiers),
    MouseWheel(f32),
    CloseRequested(window::Id),
    FileDropped(PathBuf),
    AnimTick,
    StatusTick,
}

struct App {
    ui: RustBatUi,
    cli: CliArgs,
    capture_queue: Vec<(String, bool)>,
    capture_index: usize,
    window_id: Option<window::Id>,
    storage: Option<Storage>,
    paths: AppPaths,
    config: AppConfig,
    edit_histories: HashMap<usize, EditorHistory>,
    render_pool: AsyncRenderPool,
    last_status: Option<String>,
    status_expires_at: Option<std::time::Instant>,
    ctrl_held: bool,
    installed_fonts: Vec<InstalledFont>,
}

impl App {
    fn boot(
        cli: CliArgs,
        paths: AppPaths,
        config: AppConfig,
        storage: Option<Storage>,
    ) -> (Self, Task<AppMsg>) {
        let mut ui = if cli.parity_fixture {
            RustBatUi::new_with_parity_fixture()
        } else {
            let mut u = RustBatUi::new_production();
            u.theme = match config.theme {
                rustbat_core::config::ThemePreference::Dark => rustbat_ui::ThemeMode::Dark,
                rustbat_core::config::ThemePreference::Oled => rustbat_ui::ThemeMode::Oled,
                rustbat_core::config::ThemePreference::System
                | rustbat_core::config::ThemePreference::Light => rustbat_ui::ThemeMode::Light,
            };
            if let Some(db) = &storage
                && let Ok(recents) = db.recents(20)
            {
                for r in recents {
                    let p = PathBuf::from(&r.path);
                    if !p.is_file() {
                        continue;
                    }
                    let size_label = std::fs::metadata(&p)
                        .map(|m| {
                            let bytes = m.len();
                            if bytes < 1024 {
                                format!("{bytes} B")
                            } else if bytes < 1_048_576 {
                                format!("{:.0} KB", bytes as f64 / 1024.0)
                            } else {
                                format!("{:.1} MB", bytes as f64 / 1_048_576.0)
                            }
                        })
                        .unwrap_or_else(|_| "\u{2014}".into());
                    let page_label = PdfDocument::open_file(&p, None)
                        .map(|document| format!("{} pages", document.page_count()))
                        .unwrap_or_else(|_| "Page count unavailable".into());
                    u.library.push(rustbat_ui::LibraryItem {
                        title: r.display_name,
                        collection: "Recent".into(),
                        last_opened: "Recent".into(),
                        size_label,
                        page_label,
                        starred: db.is_starred(&r.path).unwrap_or(false),
                        fixture_index: None,
                        path: Some(p),
                    });
                }
            }
            if let Some(db) = &storage
                && let Ok(snapshots) = db.list_recovery_snapshots()
            {
                let count = snapshots.len();
                u.recovery_snapshot_ids = snapshots
                    .iter()
                    .map(|snapshot| snapshot.doc_id.clone())
                    .collect();
                if count > 0 {
                    u.status_message = Some(format!(
                        "{count} recovery snapshot{} available. Review recovery copies before saving over original files.",
                        if count == 1 { " is" } else { "s are" }
                    ));
                }
            }
            u
        };

        for file in &cli.open_files {
            if ui.open_pdf_path(file.clone()).is_ok()
                && let Some(db) = &storage
            {
                let name = file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Document");
                let _ = db.record_open(&file.to_string_lossy(), name);
            }
        }

        if !cli.parity_fixture
            && config.restore_last_session
            && let Some(db) = &storage
            && let Ok(Some(session)) = db.session_state()
        {
            for raw_path in &session.document_paths {
                let path = PathBuf::from(raw_path);
                if !ui.tabs.iter().any(|tab| tab.path.as_ref() == Some(&path))
                    && ui.open_pdf_path(path.clone()).is_ok()
                {
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Document");
                    let _ = db.record_open(raw_path, name);
                }
                if let Some(index) = ui
                    .tabs
                    .iter()
                    .position(|tab| tab.path.as_ref() == Some(&path))
                    && let Ok(Some(reading)) = db.reading_state(raw_path)
                {
                    let tab = &mut ui.tabs[index];
                    tab.page_index = (reading.page as usize).min(tab.page_count.saturating_sub(1));
                    tab.zoom_pct = (reading.zoom * 100.0).round().clamp(25.0, 300.0) as u32;
                    ui.active_tab = index;
                    ui.re_render_active_page();
                }
            }
            if !ui.tabs.is_empty() {
                if let Some(path) = session.document_paths.get(session.active_document)
                    && let Some(index) = ui.tabs.iter().position(|tab| {
                        tab.path
                            .as_ref()
                            .is_some_and(|candidate| candidate.to_string_lossy() == *path)
                    })
                {
                    ui.active_tab = index;
                }
                ui.screen = rustbat_ui::Screen::Workspace;
            }
        }

        let mut capture_queue = Vec::new();
        if cli.parity_capture && cli.parity_fixture {
            for dark in [false, true] {
                for s in &cli.parity_screens {
                    capture_queue.push((s.clone(), dark));
                }
            }
            if let Some((first_screen, dark)) = capture_queue.first() {
                ui.apply_parity_screen(first_screen, *dark);
            }
        }

        let init_task = if cli.parity_capture && cli.parity_fixture && !capture_queue.is_empty() {
            Task::perform(
                async {
                    tokio_sleep(Duration::from_millis(350)).await;
                },
                |()| AppMsg::CaptureStep,
            )
        } else {
            Task::none()
        };

        (
            Self {
                ui: {
                    ui.viewport_width = if cli.parity_capture {
                        cli.parity_width
                    } else {
                        1280.0
                    };
                    ui.viewport_height = if cli.parity_capture {
                        cli.parity_height
                    } else {
                        800.0
                    };
                    ui
                },
                cli: cli.clone(),
                capture_queue,
                capture_index: 0,
                window_id: None,
                storage,
                paths,
                config,
                edit_histories: HashMap::new(),
                render_pool: AsyncRenderPool::new(
                    std::thread::available_parallelism()
                        .map_or(1, usize::from)
                        .clamp(1, 4),
                    32,
                    12,
                    128 * 1024 * 1024,
                ),
                last_status: None,
                status_expires_at: None,
                ctrl_held: false,
                installed_fonts: if cli.parity_fixture {
                    Vec::new()
                } else {
                    list_installed_pc_fonts()
                },
            },
            init_task,
        )
    }

    fn update(&mut self, msg: AppMsg) -> Task<AppMsg> {
        if matches!(msg, AppMsg::StatusTick) {
            if self
                .status_expires_at
                .is_some_and(|at| std::time::Instant::now() >= at)
            {
                self.ui.status_message = None;
                self.last_status = None;
                self.status_expires_at = None;
            }
            return Task::none();
        }
        let task = self.update_inner(msg);
        if self.ui.status_message != self.last_status {
            self.last_status = self.ui.status_message.clone();
            if self.ui.status_message.is_some() {
                self.status_expires_at =
                    Some(std::time::Instant::now() + Duration::from_millis(3500));
            } else {
                self.status_expires_at = None;
            }
        }
        task
    }

    fn update_inner(&mut self, msg: AppMsg) -> Task<AppMsg> {
        match msg {
            AppMsg::Ui(Message::OpenFileDialog) => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("PDF documents", &["pdf"])
                    .pick_file()
                {
                    match self.ui.open_pdf_path(path.clone()) {
                        Ok(()) => {
                            if let Some(db) = &self.storage {
                                let name = path
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("Document");
                                let _ = db.record_open(&path.to_string_lossy(), name);
                            }
                        }
                        Err(err) => self.ui.status_message = Some(err),
                    }
                }
                self.persist_session();
                Task::none()
            }
            AppMsg::Ui(Message::CreateBlankPdf) => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("PDF document", &["pdf"])
                    .set_file_name("Untitled.pdf")
                    .save_file()
                    && let Ok(bytes) = create_test_pdf("Untitled", &[("Untitled", "")])
                    && rustbat_core::atomic_file::write(&path, &bytes).is_ok()
                {
                    let _ = self.ui.open_pdf_path(path);
                }
                Task::none()
            }
            AppMsg::Ui(Message::ExportCurrentPng) => {
                if let Some(tab) = self.ui.tabs.get(self.ui.active_tab)
                    && let Some(bytes) = &tab.pdf_bytes
                {
                    let default_name = format!("page-{}.png", tab.page_index + 1);
                    if let Some(out_path) = rfd::FileDialog::new()
                        .add_filter("PNG image", &["png"])
                        .set_file_name(&default_name)
                        .save_file()
                    {
                        let cancel = AtomicBool::new(false);
                        if let Ok(png_bytes) =
                            export_page_png(Arc::clone(bytes), tab.page_index, 2.0, &cancel)
                        {
                            let _ = rustbat_core::atomic_file::write(&out_path, &png_bytes);
                        }
                    }
                }
                Task::none()
            }
            AppMsg::Ui(Message::ToggleTheme) => {
                self.ui.update(Message::ToggleTheme);
                self.config.theme = match self.ui.theme {
                    rustbat_ui::ThemeMode::Light => rustbat_core::config::ThemePreference::Light,
                    rustbat_ui::ThemeMode::Dark => rustbat_core::config::ThemePreference::Dark,
                    rustbat_ui::ThemeMode::Oled => rustbat_core::config::ThemePreference::Oled,
                };
                if !self.cli.parity_capture {
                    let _ = self.config.save(&self.paths.config_file);
                }
                Task::none()
            }
            AppMsg::Ui(Message::SaveDocumentAs) => {
                self.save_active_as();
                Task::none()
            }
            AppMsg::Ui(Message::SaveSymbolSvg) => {
                self.save_brand_svg(false);
                Task::none()
            }
            AppMsg::Ui(Message::SaveWordmarkSvg) => {
                self.save_brand_svg(true);
                Task::none()
            }
            AppMsg::Ui(Message::ExportDocx) => {
                self.export_active("docx");
                Task::none()
            }
            AppMsg::Ui(Message::ExportHtml) => {
                self.export_active("html");
                Task::none()
            }
            AppMsg::Ui(Message::ExportMarkdown) => {
                self.export_active("md");
                Task::none()
            }
            AppMsg::Ui(Message::ExportXlsx) => {
                self.export_document_package("xlsx");
                Task::none()
            }
            AppMsg::Ui(Message::ExportPptx) => {
                self.export_document_package("pptx");
                Task::none()
            }
            AppMsg::Ui(Message::ExportSvg) => {
                self.export_document_package("svg");
                Task::none()
            }
            AppMsg::Ui(Message::SanitizeDocument) => {
                self.sanitize_active_document();
                Task::none()
            }
            AppMsg::Ui(Message::PrintDocument) => {
                self.print_active();
                Task::none()
            }
            AppMsg::Ui(Message::OpenDialog(
                kind @ (DialogKind::Print
                | DialogKind::Ocr
                | DialogKind::Sign
                | DialogKind::Protect
                | DialogKind::Recovery),
            )) => {
                self.ui.update(Message::OpenDialog(kind));
                match kind {
                    DialogKind::Print => {
                        self.ui.available_printers = rustbat_platform::list_windows_printers();
                        #[cfg(windows)]
                        if let Ok(Some(default)) =
                            rustbat_platform::default_windows_printer_native()
                            && let Some(index) = self
                                .ui
                                .available_printers
                                .iter()
                                .position(|p| p == &default)
                        {
                            self.ui.selected_printer_idx = index;
                        }
                    }
                    DialogKind::Ocr => {
                        let (detection, recognition) =
                            rustbat_ocr::discover_local_models(&self.paths.root.join("models"));
                        if self.ui.ocr_detection_model.is_none() {
                            self.ui.ocr_detection_model = detection;
                        }
                        if self.ui.ocr_recognition_model.is_none() {
                            self.ui.ocr_recognition_model = recognition;
                        }
                    }
                    DialogKind::Sign => {
                        self.ui.windows_cert_details =
                            rustbat_platform::list_windows_store_cert_details()
                                .unwrap_or_default()
                                .into_iter()
                                .map(|cert| rustbat_ui::WindowsCertSummary {
                                    subject: cert.subject,
                                    issuer: cert.issuer,
                                    has_private_key: cert.has_private_key,
                                    expired: cert.expired,
                                })
                                .collect();
                        self.ui.windows_cert_count = self.ui.windows_cert_details.len();
                    }
                    DialogKind::Protect => {
                        self.ui.security_summary = self
                            .ui
                            .tabs
                            .get(self.ui.active_tab)
                            .and_then(|tab| tab.pdf_bytes.as_deref())
                            .and_then(|bytes| lopdf::Document::load_mem(bytes).ok())
                            .map(|doc| {
                                let report = rustbat_security::inspect_security(&doc);
                                rustbat_ui::SecuritySummary {
                                    encrypted: report.encrypted,
                                    has_metadata_stream: report.has_metadata_stream,
                                    has_javascript: report.has_javascript,
                                    has_launch_action: report.has_launch_action,
                                    has_embedded_files: report.has_embedded_files,
                                }
                            });
                    }
                    DialogKind::Recovery => {
                        self.ui.recovery_snapshot_ids = self
                            .storage
                            .as_ref()
                            .and_then(|db| db.list_recovery_snapshots().ok())
                            .unwrap_or_default()
                            .into_iter()
                            .map(|snapshot| snapshot.doc_id)
                            .collect();
                    }
                    _ => unreachable!(),
                }
                Task::none()
            }
            AppMsg::Ui(Message::ExecuteNativePrint) => {
                self.execute_native_print();
                Task::none()
            }
            AppMsg::Ui(Message::PickOcrDetectionModel) => {
                self.pick_ocr_model(true);
                Task::none()
            }
            AppMsg::Ui(Message::PickOcrRecognitionModel) => {
                self.pick_ocr_model(false);
                Task::none()
            }
            AppMsg::Ui(Message::RunOcrCurrentPage) => {
                self.run_ocr_current_page();
                Task::none()
            }
            AppMsg::Ui(Message::SignPdfWithKeyAndCert) => {
                self.sign_active_pdf();
                Task::none()
            }
            AppMsg::Ui(Message::VerifyActivePdfSignature) => {
                self.verify_active_signature();
                Task::none()
            }
            AppMsg::Ui(Message::MovePageLeft) => {
                self.move_active_page(-1);
                Task::none()
            }
            AppMsg::Ui(Message::MovePageRight) => {
                self.move_active_page(1);
                Task::none()
            }
            AppMsg::Ui(Message::DeleteCurrentPage) => {
                self.delete_active_page();
                Task::none()
            }
            AppMsg::Ui(Message::DuplicateCurrentPage) => {
                self.duplicate_active_page();
                Task::none()
            }
            AppMsg::Ui(Message::RotateCurrentPage) => {
                self.rotate_active_page();
                Task::none()
            }
            AppMsg::Ui(Message::InsertTextBox) => {
                let style = self.current_edit_style();
                let draft = self.ui.edit_text_content.text();
                let content = if draft.trim().is_empty() {
                    "Text".to_string()
                } else {
                    draft
                };
                self.apply_editor_op("Insert text box", |doc, idx| {
                    insert_styled_text_box(doc, idx, 72.0, 700.0, 468.0, &content, style)
                        .map_err(|e| e.to_string())?;
                    Ok(idx)
                });
                Task::none()
            }
            AppMsg::Ui(Message::LoadPageTextToEditor) => {
                self.load_active_page_text_into_editor();
                Task::none()
            }
            AppMsg::Ui(Message::ApplyPageTextEdit) => {
                let style = self.current_edit_style();
                let full_text = self.ui.edit_text_content.text();
                self.apply_editor_op("Edit page text", |doc, idx| {
                    rewrite_page_text_styled(doc, idx, &full_text, style)
                        .map_err(|e| e.to_string())?;
                    Ok(idx)
                });
                Task::none()
            }
            AppMsg::Ui(Message::ReplacePageTextEdit) => {
                let style = self.current_edit_style();
                let find = self.ui.edit_find.clone();
                let replace = self.ui.edit_replace.clone();
                if find.is_empty() {
                    self.ui.status_message = Some("Enter text to find before replacing".into());
                    return Task::none();
                }
                self.apply_editor_op("Replace text", |doc, idx| {
                    replace_page_text_styled(doc, idx, &find, &replace, style)
                        .map_err(|e| e.to_string())?;
                    Ok(idx)
                });
                self.load_active_page_text_into_editor();
                Task::none()
            }
            AppMsg::Ui(Message::SetWorkspaceMode(rustbat_ui::WorkspaceMode::Edit)) => {
                self.ui
                    .update(Message::SetWorkspaceMode(rustbat_ui::WorkspaceMode::Edit));
                self.load_active_page_text_into_editor();
                Task::none()
            }
            AppMsg::Ui(Message::CommitInlineEdit)
            | AppMsg::Ui(Message::CanvasAction(
                rustbat_ui::canvas_overlay::CanvasAction::CommitInlineEdit,
            )) => {
                self.commit_active_inline_edit();
                Task::none()
            }
            AppMsg::Ui(Message::CancelInlineEdit) => {
                self.ui.inline_edit = None;
                Task::none()
            }
            AppMsg::Ui(Message::AddWatermark) => {
                self.apply_editor_op("Add watermark", |doc, idx| {
                    add_watermark(doc, "DRAFT", WatermarkColor::Gray(170), 24.0)
                        .map_err(|e| e.to_string())?;
                    Ok(idx)
                });
                Task::none()
            }
            AppMsg::Ui(Message::AddPageNumbers) => {
                self.apply_editor_op("Add page numbers", |doc, idx| {
                    add_page_numbers(doc, 1, 10.0).map_err(|e| e.to_string())?;
                    Ok(idx)
                });
                Task::none()
            }
            AppMsg::Ui(Message::UndoEdit) => {
                self.undo_active_edit();
                Task::none()
            }
            AppMsg::Ui(Message::RedoEdit) => {
                self.redo_active_edit();
                Task::none()
            }
            AppMsg::Ui(Message::MergePdfs) => {
                self.merge_pdfs_dialog();
                Task::none()
            }
            AppMsg::Ui(Message::SplitCurrentPdf) => {
                self.split_active_pdf();
                Task::none()
            }
            AppMsg::Ui(Message::CompressCurrentPdf) => {
                self.compress_active_pdf();
                Task::none()
            }
            AppMsg::Ui(Message::ComparePdfs) => {
                self.compare_pdfs_dialog();
                Task::none()
            }
            AppMsg::Ui(Message::ScrubMetadata) => {
                self.scrub_active_metadata();
                Task::none()
            }
            AppMsg::Ui(Message::RestoreRecoverySnapshot(doc_id)) => {
                self.restore_recovery_snapshot(&doc_id);
                Task::none()
            }
            AppMsg::Ui(Message::DiscardRecoverySnapshot(doc_id)) => {
                let result = self
                    .storage
                    .as_ref()
                    .ok_or_else(|| "Recovery storage is unavailable".to_string())
                    .and_then(|db| {
                        let id = if doc_id.is_empty() {
                            db.list_recovery_snapshots()
                                .map_err(|e| e.to_string())?
                                .first()
                                .map(|s| s.doc_id.clone())
                                .ok_or_else(|| "No recovery snapshots are available".to_string())?
                        } else {
                            doc_id
                        };
                        db.remove_recovery_snapshot(&id)
                            .map_err(|e| e.to_string())?
                            .then_some(id)
                            .ok_or_else(|| "Recovery snapshot was not found".to_string())
                    });
                self.ui.status_message = Some(match result {
                    Ok(id) => format!("Discarded recovery snapshot {id}"),
                    Err(err) => format!("Could not discard recovery snapshot: {err}"),
                });
                Task::none()
            }
            AppMsg::Ui(Message::FlattenFormFields) => {
                self.apply_editor_op("Flatten form fields", |doc, idx| {
                    rustbat_forms::flatten_form_fields(doc).map_err(|e| e.to_string())?;
                    Ok(idx)
                });
                Task::none()
            }
            AppMsg::Ui(Message::ValidateRequiredFields) => {
                self.validate_active_form();
                Task::none()
            }
            AppMsg::Ui(Message::ResetFormFields) => {
                self.reset_active_form();
                Task::none()
            }
            AppMsg::Ui(Message::RedactText(needle)) => {
                self.redact_active_text(&needle);
                Task::none()
            }
            AppMsg::Ui(Message::ImportDocxToPdf) => {
                self.import_docx_dialog();
                Task::none()
            }
            AppMsg::Ui(Message::RunBatchOperation) => {
                self.run_batch_compression();
                Task::none()
            }
            AppMsg::AnimTick => {
                self.ui.tick_animations(std::time::Instant::now());
                Task::none()
            }
            AppMsg::Ui(Message::EncryptActivePdf) => {
                self.protect_active_pdf(true);
                Task::none()
            }
            AppMsg::Ui(Message::DecryptActivePdf) => {
                self.protect_active_pdf(false);
                Task::none()
            }
            AppMsg::Ui(Message::SaveDocument) => {
                let save_target = self
                    .ui
                    .tabs
                    .get(self.ui.active_tab)
                    .and_then(|tab| Some((tab.path.clone()?, tab.pdf_bytes.clone()?)));
                let result = save_target
                    .as_ref()
                    .ok_or_else(|| "No file-backed document is open".to_string())
                    .and_then(|(path, bytes)| {
                        rustbat_core::atomic_file::write_validated(path, bytes, |temp| {
                            rustbat_pdf::PdfDocument::open_file(temp, None)
                                .map(|_| ())
                                .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
                        })
                        .map_err(|e| e.to_string())
                    });
                self.ui.status_message = Some(match result {
                    Ok(()) => {
                        if let Some(tab) = self.ui.tabs.get_mut(self.ui.active_tab) {
                            tab.dirty = false;
                        }
                        if let (Some(db), Some((path, _))) = (&self.storage, save_target) {
                            let _ = db.remove_recovery_snapshot(&path.to_string_lossy());
                        }
                        "PDF saved".into()
                    }
                    Err(err) => format!("Save failed: {err}"),
                });
                Task::none()
            }
            AppMsg::Ui(Message::SaveAndClosePending) => {
                let pending = self.ui.pending_close;
                match pending {
                    Some(rustbat_ui::PendingClose::Tab(idx)) => {
                        let save_res = self.save_tab_by_index(idx);
                        match save_res {
                            Ok(()) => {
                                self.ui.pending_close = None;
                                self.ui.dialog = DialogKind::None;
                                self.ui.dialog_transition =
                                    rustbat_design::motion::Transition::idle(0.0);
                                if idx < self.ui.tabs.len() {
                                    self.ui.tabs.remove(idx);
                                    if self.ui.tabs.is_empty() {
                                        self.ui.screen = rustbat_ui::Screen::Home;
                                    } else {
                                        self.ui.active_tab =
                                            self.ui.active_tab.min(self.ui.tabs.len() - 1);
                                    }
                                }
                                self.ui.status_message = Some("Saved and closed tab".into());
                                self.persist_session();
                            }
                            Err(err) => {
                                self.ui.status_message = Some(format!("Save failed: {err}"));
                            }
                        }
                        Task::none()
                    }
                    Some(rustbat_ui::PendingClose::Window) => {
                        let dirty_indices: Vec<usize> = self
                            .ui
                            .tabs
                            .iter()
                            .enumerate()
                            .filter(|(_, t)| t.dirty)
                            .map(|(i, _)| i)
                            .collect();
                        for idx in dirty_indices {
                            if let Err(err) = self.save_tab_by_index(idx) {
                                self.ui.status_message = Some(format!("Save failed: {err}"));
                                return Task::none();
                            }
                        }
                        self.ui.pending_close = None;
                        self.ui.dialog = DialogKind::None;
                        self.ui.dialog_transition = rustbat_design::motion::Transition::idle(0.0);
                        self.persist_session();
                        window::oldest().then(|opt| opt.map_or(Task::none(), window::close))
                    }
                    None => {
                        self.ui.update(Message::SaveAndClosePending);
                        Task::none()
                    }
                }
            }
            AppMsg::Ui(Message::DiscardAndClosePending) => {
                let is_window = matches!(
                    self.ui.pending_close,
                    Some(rustbat_ui::PendingClose::Window)
                );
                self.ui.update(Message::DiscardAndClosePending);
                self.persist_session();
                if is_window {
                    window::oldest().then(|opt| opt.map_or(Task::none(), window::close))
                } else {
                    Task::none()
                }
            }
            AppMsg::Ui(Message::ToggleReduceMotion) => {
                self.ui.update(Message::ToggleReduceMotion);
                self.config.reduce_motion = self.ui.reduce_motion;
                if !self.cli.parity_capture {
                    let _ = self.config.save(&self.paths.config_file);
                }
                Task::none()
            }
            AppMsg::Ui(Message::ToggleStar(idx)) => {
                self.ui.update(Message::ToggleStar(idx));
                if let Some(item) = self.ui.library.get(idx)
                    && let (Some(db), Some(path)) = (&self.storage, &item.path)
                {
                    let _ = db.set_starred(&path.to_string_lossy(), item.starred);
                }
                Task::none()
            }
            AppMsg::Ui(Message::WindowResized(width, height)) => {
                self.ui.update(Message::WindowResized(width, height));
                Task::none()
            }
            AppMsg::Ui(m) => {
                let previous_page = self
                    .ui
                    .tabs
                    .get(self.ui.active_tab)
                    .map(|tab| tab.page_index);
                let previous_tab = self.ui.active_tab;
                self.ui.update(m);
                let page_changed = self
                    .ui
                    .tabs
                    .get(self.ui.active_tab)
                    .map(|tab| tab.page_index)
                    != previous_page;
                let tab_changed = self.ui.active_tab != previous_tab;
                if page_changed {
                    self.prefetch_adjacent_pages();
                }
                if (page_changed || tab_changed)
                    && self.ui.workspace_mode == rustbat_ui::WorkspaceMode::Edit
                {
                    self.load_active_page_text_into_editor();
                }
                self.persist_session();
                Task::none()
            }
            AppMsg::KeyPressed(key, mods) => {
                if mods.command() && mods.shift() && key.as_ref() == keyboard::Key::Character("s") {
                    self.save_active_as();
                    return Task::none();
                }
                if mods.command() {
                    match key.as_ref() {
                        keyboard::Key::Character("s") if !mods.shift() => {
                            return self.update(AppMsg::Ui(Message::SaveDocument));
                        }
                        keyboard::Key::Character("p") => {
                            self.ui.update(Message::OpenDialog(DialogKind::Print));
                            self.ui.available_printers = rustbat_platform::list_windows_printers();
                            #[cfg(windows)]
                            if let Ok(Some(default)) =
                                rustbat_platform::default_windows_printer_native()
                                && let Some(index) = self
                                    .ui
                                    .available_printers
                                    .iter()
                                    .position(|p| p == &default)
                            {
                                self.ui.selected_printer_idx = index;
                            }
                        }
                        keyboard::Key::Character("z") if !mods.shift() => {
                            self.undo_active_edit();
                        }
                        keyboard::Key::Character("y") => {
                            self.redo_active_edit();
                        }
                        keyboard::Key::Character("k") => {
                            self.ui
                                .update(Message::OpenDialog(DialogKind::CommandPalette));
                        }
                        keyboard::Key::Character("f") => {
                            self.ui.update(Message::OpenDialog(DialogKind::FindInDoc));
                            self.ui.run_search();
                        }
                        keyboard::Key::Character("o") => {
                            return self.update(AppMsg::Ui(Message::OpenFileDialog));
                        }
                        keyboard::Key::Character("n") => {
                            return self.update(AppMsg::Ui(Message::CreateBlankPdf));
                        }
                        keyboard::Key::Character("w") => {
                            let idx = self.ui.active_tab;
                            self.ui.update(Message::CloseTab(idx));
                        }
                        keyboard::Key::Character("=") | keyboard::Key::Character("+") => {
                            self.ui.update(Message::ZoomIn);
                        }
                        keyboard::Key::Character("-") => {
                            self.ui.update(Message::ZoomOut);
                        }
                        keyboard::Key::Character("0") => {
                            self.ui.update(Message::FitPage);
                        }
                        _ => {}
                    }
                } else {
                    match key.as_ref() {
                        keyboard::Key::Named(keyboard::key::Named::Escape) => {
                            self.ui.update(Message::CloseDialog);
                        }
                        keyboard::Key::Named(keyboard::key::Named::ArrowRight)
                        | keyboard::Key::Named(keyboard::key::Named::PageDown) => {
                            let previous_page = self
                                .ui
                                .tabs
                                .get(self.ui.active_tab)
                                .map(|tab| tab.page_index);
                            self.ui.update(Message::NextPage);
                            if self
                                .ui
                                .tabs
                                .get(self.ui.active_tab)
                                .map(|tab| tab.page_index)
                                != previous_page
                            {
                                self.prefetch_adjacent_pages();
                            }
                        }
                        keyboard::Key::Named(keyboard::key::Named::ArrowLeft)
                        | keyboard::Key::Named(keyboard::key::Named::PageUp) => {
                            let previous_page = self
                                .ui
                                .tabs
                                .get(self.ui.active_tab)
                                .map(|tab| tab.page_index);
                            self.ui.update(Message::PrevPage);
                            if self
                                .ui
                                .tabs
                                .get(self.ui.active_tab)
                                .map(|tab| tab.page_index)
                                != previous_page
                            {
                                self.prefetch_adjacent_pages();
                            }
                        }
                        _ => {}
                    }
                }
                self.persist_session();
                Task::none()
            }
            AppMsg::FileDropped(path) => {
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                    && self.ui.open_pdf_path(path.clone()).is_ok()
                    && let Some(db) = &self.storage
                {
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Document");
                    let _ = db.record_open(&path.to_string_lossy(), name);
                }
                self.persist_session();
                Task::none()
            }
            AppMsg::CaptureStep => {
                if self.window_id.is_none() {
                    return window::oldest().then(|opt| match opt {
                        Some(id) => window::screenshot(id)
                            .map(move |shot| AppMsg::ScreenshotSaved(id, shot)),
                        None => Task::none(),
                    });
                }
                let id = self.window_id.unwrap();
                window::screenshot(id).map(move |shot| AppMsg::ScreenshotSaved(id, shot))
            }
            AppMsg::ScreenshotSaved(id, shot) => {
                self.window_id = Some(id);
                if let Some((screen, dark)) = self.capture_queue.get(self.capture_index) {
                    let theme_str = if *dark { "dark" } else { "light" };
                    let _ = std::fs::create_dir_all(&self.cli.parity_out);
                    let file_name =
                        format!("{screen}__{theme_str}__{}.png", self.cli.parity_suffix);
                    let out_path = self.cli.parity_out.join(file_name);
                    let _ = save_rgba_png(&out_path, shot.size.width, shot.size.height, &shot.rgba);
                }

                self.capture_index += 1;
                if let Some((next_screen, dark)) =
                    self.capture_queue.get(self.capture_index).cloned()
                {
                    self.ui.apply_parity_screen(&next_screen, dark);
                    Task::perform(
                        async {
                            tokio_sleep(Duration::from_millis(220)).await;
                        },
                        |()| AppMsg::CaptureStep,
                    )
                } else {
                    window::close(id)
                }
            }
            AppMsg::ModifiersChanged(mods) => {
                self.ctrl_held = mods.control() || mods.command();
                Task::none()
            }
            AppMsg::MouseWheel(delta_y) => {
                if self.ctrl_held
                    && self.ui.screen == rustbat_ui::Screen::Workspace
                    && delta_y.abs() > 0.0
                {
                    if delta_y > 0.0 {
                        self.ui.update(Message::ZoomIn);
                    } else {
                        self.ui.update(Message::ZoomOut);
                    }
                    self.persist_session();
                }
                Task::none()
            }
            AppMsg::CloseRequested(id) => {
                if !self.cli.parity_capture && self.ui.tabs.iter().any(|t| t.dirty) {
                    self.ui.pending_close = Some(rustbat_ui::PendingClose::Window);
                    self.ui
                        .update(Message::OpenDialog(DialogKind::UnsavedChanges));
                    Task::none()
                } else {
                    window::close(id)
                }
            }
            AppMsg::StatusTick => Task::none(),
        }
    }

    fn persist_session(&self) {
        if self.cli.parity_capture {
            return;
        }
        if let Some(db) = &self.storage {
            let document_paths = self
                .ui
                .tabs
                .iter()
                .filter_map(|tab| {
                    tab.path
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned())
                })
                .collect::<Vec<_>>();
            let _ = db.save_session_state(&SessionState {
                document_paths,
                active_document: self.ui.active_tab,
            });
            for tab in &self.ui.tabs {
                if let Some(path) = &tab.path {
                    let _ = db.save_reading_state(
                        &path.to_string_lossy(),
                        &ReadingState {
                            page: tab.page_index as u32,
                            zoom: tab.zoom_pct as f32 / 100.0,
                            scroll_x: 0.0,
                            scroll_y: 0.0,
                        },
                    );
                }
            }
        }
    }

    fn subscription(&self) -> Subscription<AppMsg> {
        let resizes = window::resize_events()
            .map(|(_id, size)| AppMsg::Ui(Message::WindowResized(size.width, size.height)));
        let close_reqs = window::close_requests().map(AppMsg::CloseRequested);
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed { key, modifiers, .. } => {
                Some(AppMsg::KeyPressed(key, modifiers))
            }
            keyboard::Event::ModifiersChanged(modifiers) => {
                Some(AppMsg::ModifiersChanged(modifiers))
            }
            _ => None,
        });
        let events = iced::event::listen_with(|event, _status, _id| match event {
            iced::Event::Window(window::Event::FileDropped(path)) => {
                Some(AppMsg::FileDropped(path))
            }
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta }) => {
                let y = match delta {
                    iced::mouse::ScrollDelta::Lines { y, .. }
                    | iced::mouse::ScrollDelta::Pixels { y, .. } => y,
                };
                Some(AppMsg::MouseWheel(y))
            }
            _ => None,
        });
        let mut subs = vec![keys, events, resizes, close_reqs];
        if self.ui.has_active_animation() {
            subs.push(iced::time::every(motion::TICK).map(|_| AppMsg::AnimTick));
        }
        if self.status_expires_at.is_some() {
            subs.push(iced::time::every(Duration::from_millis(250)).map(|_| AppMsg::StatusTick));
        }
        Subscription::batch(subs)
    }

    fn prefetch_adjacent_pages(&self) {
        let Some(tab) = self.ui.tabs.get(self.ui.active_tab) else {
            return;
        };
        let (Some(path), Some(pdf_bytes)) = (&tab.path, &tab.pdf_bytes) else {
            return;
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut hasher);
        let request = RenderRequest {
            doc_id: hasher.finish(),
            generation: 1,
            page_index: tab.page_index,
            scale: (tab.zoom_pct as f32 / 100.0).clamp(0.25, 3.0) * 1.25,
            priority: 1,
            pdf_bytes: Arc::clone(pdf_bytes),
        };
        let _ = self.render_pool.prefetch_adjacent(&request);
    }

    fn protect_active_pdf(&mut self, encrypt: bool) {
        let Some((path, bytes)) = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| Some((tab.path.clone()?, tab.pdf_bytes.clone()?)))
        else {
            self.ui.status_message = Some("Password protection requires a file-backed PDF".into());
            return;
        };
        let result = if encrypt {
            rustbat_security::encrypt_pdf_with_password(
                &bytes,
                &self.ui.user_password,
                &self.ui.owner_password,
                rustbat_security::PdfPermissions::default(),
            )
        } else {
            rustbat_security::decrypt_pdf_with_password(&bytes, &self.ui.user_password)
        };
        let result = result
            .map_err(|error| error.to_string())
            .and_then(|output| {
                rustbat_core::atomic_file::write_validated(&path, &output, |temp| {
                    let data = std::fs::read(temp)
                        .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))?;
                    lopdf::Document::load_mem(&data)
                        .map(|_| ())
                        .map_err(|error| rustbat_core::Error::InvalidInput(error.to_string()))
                })
                .map_err(|error| error.to_string())?;
                Ok(output)
            });
        match result {
            Ok(output) => {
                if let Some(tab) = self.ui.tabs.get_mut(self.ui.active_tab) {
                    tab.pdf_bytes = Some(Arc::new(output));
                }
                self.ui.user_password.clear();
                self.ui.owner_password.clear();
                self.ui.status_message = Some(if encrypt {
                    format!(
                        "Encrypted PDF saved to {} (original preserved as backup)",
                        path.display()
                    )
                } else {
                    format!(
                        "Encryption removed; PDF saved to {} (original preserved as backup)",
                        path.display()
                    )
                });
                self.ui.security_summary = self
                    .ui
                    .tabs
                    .get(self.ui.active_tab)
                    .and_then(|tab| tab.pdf_bytes.as_deref())
                    .and_then(|data| lopdf::Document::load_mem(data).ok())
                    .map(|doc| {
                        let report = rustbat_security::inspect_security(&doc);
                        rustbat_ui::SecuritySummary {
                            encrypted: report.encrypted,
                            has_metadata_stream: report.has_metadata_stream,
                            has_javascript: report.has_javascript,
                            has_launch_action: report.has_launch_action,
                            has_embedded_files: report.has_embedded_files,
                        }
                    });
            }
            Err(error) => {
                self.ui.status_message = Some(format!(
                    "{} failed: {error}",
                    if encrypt { "Encryption" } else { "Decryption" }
                ))
            }
        }
    }

    fn save_active_as(&mut self) {
        let Some(bytes) = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| tab.pdf_bytes.clone())
        else {
            self.ui.status_message = Some("No document is open".into());
            return;
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF documents", &["pdf"])
            .set_file_name("document.pdf")
            .save_file()
        {
            let previous_path = self
                .ui
                .tabs
                .get(self.ui.active_tab)
                .and_then(|tab| tab.path.clone());
            let result = rustbat_core::atomic_file::write_validated(&path, &bytes, |temp| {
                PdfDocument::open_file(temp, None)
                    .map(|_| ())
                    .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
            });
            match result {
                Ok(()) => {
                    if let Some(db) = &self.storage {
                        if let Some(old_path) = previous_path {
                            let _ = db.remove_recovery_snapshot(&old_path.to_string_lossy());
                        }
                        let _ = db.remove_recovery_snapshot(&path.to_string_lossy());
                    }
                    if let Some(tab) = self.ui.tabs.get_mut(self.ui.active_tab) {
                        tab.path = Some(path);
                        tab.dirty = false;
                    }
                    self.ui.status_message = Some("PDF saved to new file".into());
                    self.persist_session();
                }
                Err(err) => self.ui.status_message = Some(format!("Save As failed: {err}")),
            }
        }
    }

    fn save_tab_by_index(&mut self, idx: usize) -> Result<(), String> {
        let Some((path, bytes)) = self
            .ui
            .tabs
            .get(idx)
            .and_then(|tab| Some((tab.path.clone()?, tab.pdf_bytes.clone()?)))
        else {
            return Err("No file-backed PDF path for this tab".into());
        };
        rustbat_core::atomic_file::write_validated(&path, &bytes, |temp| {
            rustbat_pdf::PdfDocument::open_file(temp, None)
                .map(|_| ())
                .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
        })
        .map_err(|e| e.to_string())?;
        if let Some(db) = &self.storage {
            let _ = db.remove_recovery_snapshot(&path.to_string_lossy());
        }
        if let Some(tab) = self.ui.tabs.get_mut(idx) {
            tab.dirty = false;
        }
        Ok(())
    }

    fn save_brand_svg(&mut self, wordmark: bool) {
        let (label, filename, bytes) = if wordmark {
            (
                "Wordmark",
                "rustbat-wordmark.svg",
                rustbat_design::wordmark_svg(self.ui.is_dark()),
            )
        } else {
            (
                "Symbol",
                "rustbat-infinity.svg",
                rustbat_design::INFINITY_MARK_SVG.as_bytes().to_vec(),
            )
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("SVG image", &["svg"])
            .set_file_name(filename)
            .save_file()
        {
            self.ui.status_message = Some(match rustbat_core::atomic_file::write(&path, &bytes) {
                Ok(()) => format!("{label} SVG saved to {}", path.display()),
                Err(err) => format!("{label} SVG save failed: {err}"),
            });
        }
    }

    fn export_active(&mut self, format: &str) {
        let Some(bytes) = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| tab.pdf_bytes.clone())
        else {
            self.ui.status_message = Some("Open a PDF file first".into());
            return;
        };
        let doc = match PdfDocument::from_bytes((*bytes).clone(), None) {
            Ok(doc) => doc,
            Err(err) => {
                self.ui.status_message = Some(format!("Export failed: {err}"));
                return;
            }
        };
        let (label, extension, contents) = match format {
            "docx" => ("DOCX", "docx", export_docx(&doc).map_err(|e| e.to_string())),
            "html" => (
                "HTML",
                "html",
                export_html(&doc)
                    .map(|s| s.into_bytes())
                    .map_err(|e| e.to_string()),
            ),
            _ => (
                "Markdown",
                "md",
                export_markdown(&doc)
                    .map(|s| s.into_bytes())
                    .map_err(|e| e.to_string()),
            ),
        };
        let contents = match contents {
            Ok(contents) => contents,
            Err(err) => {
                self.ui.status_message = Some(format!("{label} export failed: {err}"));
                return;
            }
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(label, &[extension])
            .set_file_name(format!("document.{extension}"))
            .save_file()
        {
            self.ui.status_message =
                Some(match rustbat_core::atomic_file::write(&path, &contents) {
                    Ok(()) => format!("{label} exported to {}", path.display()),
                    Err(err) => format!("{label} export save failed: {err}"),
                });
        }
    }

    fn export_document_package(&mut self, format: &str) {
        let Some(tab) = self.ui.tabs.get(self.ui.active_tab) else {
            self.ui.status_message = Some("Open a PDF file first".into());
            return;
        };
        let Some(bytes) = tab.pdf_bytes.clone() else {
            self.ui.status_message = Some("The active document has no PDF data to export".into());
            return;
        };
        let page_index = tab.page_index;
        let stem = tab
            .title
            .rsplit_once('.')
            .map_or(tab.title.as_str(), |(name, _)| name)
            .to_string();
        let doc = match PdfDocument::from_bytes((*bytes).clone(), None) {
            Ok(doc) => doc,
            Err(err) => {
                self.ui.status_message = Some(format!("Export failed: {err}"));
                return;
            }
        };
        let (label, ext, contents) = match format {
            "xlsx" => ("XLSX", "xlsx", export_xlsx(&doc)),
            "pptx" => ("PPTX", "pptx", export_pptx(&doc)),
            _ => (
                "SVG",
                "svg",
                export_svg(&doc, page_index).map(String::into_bytes),
            ),
        };
        let contents = match contents {
            Ok(contents) => contents,
            Err(err) => {
                self.ui.status_message = Some(format!("{label} export failed: {err}"));
                return;
            }
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(label, &[ext])
            .set_file_name(format!("{stem}.{ext}"))
            .save_file()
        {
            let result = rustbat_core::atomic_file::write_validated(&path, &contents, |temp| {
                let written = std::fs::read(temp)
                    .map_err(|err| rustbat_core::Error::InvalidInput(err.to_string()))?;
                let valid = if ext == "svg" {
                    let text = std::str::from_utf8(&written)
                        .map_err(|err| rustbat_core::Error::InvalidInput(err.to_string()))?;
                    text.trim_start().starts_with("<svg") || text.trim_start().starts_with("<?xml")
                } else {
                    written.starts_with(b"PK\x03\x04")
                };
                if valid && !written.is_empty() {
                    Ok(())
                } else {
                    Err(rustbat_core::Error::InvalidInput(format!(
                        "Generated {label} file failed validation"
                    )))
                }
            });
            self.ui.status_message = Some(match result {
                Ok(()) => format!("{label} exported to {}", path.display()),
                Err(err) => format!("{label} export save failed: {err}"),
            });
        }
    }

    fn sanitize_active_document(&mut self) {
        let Some(tab) = self.ui.tabs.get(self.ui.active_tab) else {
            self.ui.status_message = Some("Open a PDF file first".into());
            return;
        };
        let Some(bytes) = tab.pdf_bytes.clone() else {
            self.ui.status_message = Some("The active document has no PDF data to sanitize".into());
            return;
        };
        let default_name = format!("{}-sanitized.pdf", tab.title.trim_end_matches(".pdf"));
        let cleaned = match sanitize_document(&bytes) {
            Ok(cleaned) => cleaned,
            Err(err) => {
                self.ui.status_message = Some(format!("PDF sanitization failed: {err}"));
                return;
            }
        };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PDF document", &["pdf"])
            .set_file_name(default_name)
            .save_file()
        {
            let result = rustbat_core::atomic_file::write_validated(&path, &cleaned, |temp| {
                PdfDocument::open_file(temp, None)
                    .map(|_| ())
                    .map_err(|err| rustbat_core::Error::InvalidInput(err.to_string()))
            });
            self.ui.status_message = Some(match result {
                Ok(()) => format!("Sanitized PDF saved to {}", path.display()),
                Err(err) => format!("PDF sanitization save failed: {err}"),
            });
        }
    }

    fn print_active(&mut self) {
        let result = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| tab.path.as_ref())
            .ok_or_else(|| "Active document has no file-backed PDF".to_string())
            .and_then(|path| rustbat_platform::print_pdf_file(path).map_err(|e| e.to_string()));
        self.ui.status_message = Some(match result {
            Ok(()) => "Print request sent to the operating system".into(),
            Err(err) => format!("Print unavailable: {err}"),
        });
    }

    fn execute_native_print(&mut self) {
        let result = (|| -> Result<(), String> {
            let tab = self
                .ui
                .tabs
                .get(self.ui.active_tab)
                .ok_or("No active document")?;
            let bytes = tab
                .pdf_bytes
                .as_ref()
                .ok_or("Active document has no PDF data")?;
            let current = tab.page_index;
            let indices: Vec<usize> = if self.ui.print_current_page_only {
                vec![current]
            } else {
                let trimmed = self.ui.print_page_range.trim();
                rustbat_platform::parse_page_range(trimmed, tab.page_count)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|p| p - 1)
                    .collect()
            };
            let cancel = AtomicBool::new(false);
            let mut pages = Vec::with_capacity(indices.len());
            for index in indices {
                let rendered = rustbat_render::PdfRenderer::render_page(
                    Arc::clone(bytes),
                    index,
                    1.5,
                    &cancel,
                )
                .map_err(|e| e.to_string())?;
                pages.push(rustbat_platform::RgbaPage {
                    width: rendered.width,
                    height: rendered.height,
                    pixels: rendered.rgba,
                });
            }
            let paper_size = match self.ui.print_paper_size_idx {
                1 => rustbat_platform::PaperSize::Legal,
                2 => rustbat_platform::PaperSize::A4,
                3 => rustbat_platform::PaperSize::A3,
                _ => rustbat_platform::PaperSize::Letter,
            };
            let duplex_mode = match self.ui.print_duplex_mode_idx {
                1 => rustbat_platform::DuplexMode::LongEdge,
                2 => rustbat_platform::DuplexMode::ShortEdge,
                _ => rustbat_platform::DuplexMode::Simplex,
            };
            let options = rustbat_platform::PrintOptions {
                printer_name: self
                    .ui
                    .available_printers
                    .get(self.ui.selected_printer_idx)
                    .cloned(),
                copies: self.ui.print_copies,
                page_range: None,
                landscape: self.ui.print_landscape,
                duplex: duplex_mode != rustbat_platform::DuplexMode::Simplex,
                paper_size,
                duplex_mode,
                grayscale: self.ui.print_grayscale,
                fit_to_page: true,
            };
            #[cfg(windows)]
            {
                rustbat_platform::print_rgba_pages_native(&pages, &options, None, &cancel)
                    .map_err(|e| e.to_string())
            }
            #[cfg(not(windows))]
            {
                let _ = (pages, options);
                Err("native Windows printing is unavailable on this platform".into())
            }
        })();
        self.ui.status_message = Some(match result {
            Ok(()) => "Print job submitted to the selected printer".into(),
            Err(e) => format!("Print failed: {e}"),
        });
    }

    fn pick_ocr_model(&mut self, detection: bool) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("RTEN model", &["rten"])
            .pick_file()
        {
            if detection {
                self.ui.ocr_detection_model = Some(path);
            } else {
                self.ui.ocr_recognition_model = Some(path);
            }
            self.ui.ocr_status = "Model selected".into();
        }
    }

    fn run_ocr_current_page(&mut self) {
        let result = (|| -> Result<(Vec<u8>, usize, usize), String> {
            let tab = self
                .ui
                .tabs
                .get(self.ui.active_tab)
                .ok_or("No active document")?;
            let bytes = tab
                .pdf_bytes
                .as_ref()
                .ok_or("Active document has no PDF data")?;
            let detection = self
                .ui
                .ocr_detection_model
                .as_ref()
                .ok_or("Select a detection model first")?;
            let recognition = self
                .ui
                .ocr_recognition_model
                .as_ref()
                .ok_or("Select a recognition model first")?;
            let page = rustbat_render::PdfRenderer::render_page(
                Arc::clone(bytes),
                tab.page_index,
                1.5,
                &AtomicBool::new(false),
            )
            .map_err(|e| e.to_string())?;
            let runtime =
                rustbat_ocr::OcrRuntime::load(detection, recognition).map_err(|e| e.to_string())?;
            let (output, recognized) = runtime
                .ocr_rgba_into_pdf(
                    bytes,
                    tab.page_index,
                    &page.rgba,
                    page.width,
                    page.height,
                    &AtomicBool::new(false),
                )
                .map_err(|e| e.to_string())?;
            Ok((output, recognized.words.len(), tab.page_index))
        })();
        match result {
            Ok((output, count, page_index)) => {
                let active = self.ui.active_tab;
                let current = self.ui.tabs[active].pdf_bytes.clone().unwrap();
                let history = self
                    .edit_histories
                    .entry(active)
                    .or_insert_with(|| EditorHistory::new(20));
                if !history.can_undo() && !history.can_redo() {
                    history.push_bytes((*current).clone());
                }
                history.push_bytes(output.clone());
                if let Some(tab) = self.ui.tabs.get_mut(active) {
                    tab.pdf_bytes = Some(Arc::new(output));
                }
                self.ui.re_render_active_page();
                let snapshot = self
                    .storage
                    .as_ref()
                    .and_then(|db| {
                        self.ui.tabs.get(active).and_then(|tab| {
                            tab.path
                                .as_ref()
                                .map(|path| (db, path, tab.pdf_bytes.as_deref().unwrap()))
                        })
                    })
                    .map(|(db, path, bytes)| {
                        db.save_recovery_snapshot(
                            &path.to_string_lossy(),
                            &path.to_string_lossy(),
                            bytes,
                        )
                        .map(|_| ())
                    })
                    .transpose();
                self.ui.ocr_status = match snapshot {
                    Ok(_) => format!(
                        "OCR added {count} words to page {} (Ctrl+S to save)",
                        page_index + 1
                    ),
                    Err(e) => format!("OCR applied, but recovery snapshot failed: {e}"),
                };
            }
            Err(e) => self.ui.ocr_status = format!("OCR failed: {e}"),
        }
    }

    fn sign_active_pdf(&mut self) {
        let result = (|| -> Result<String, String> {
            let tab = self
                .ui
                .tabs
                .get(self.ui.active_tab)
                .ok_or("No active document")?;
            let bytes = tab
                .pdf_bytes
                .as_ref()
                .ok_or("Active document has no PDF data")?;
            let key_path = rfd::FileDialog::new()
                .add_filter("Private key", &["pem", "der"])
                .pick_file()
                .ok_or("Key selection cancelled")?;
            let cert_path = rfd::FileDialog::new()
                .add_filter("Certificate", &["pem", "der"])
                .pick_file()
                .ok_or("Certificate selection cancelled")?;
            let key = rustbat_signatures::load_pkcs8_key_pem_or_der(
                &std::fs::read(key_path).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let cert = rustbat_signatures::load_cert_pem_or_der(
                &std::fs::read(cert_path).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            let signed = rustbat_signatures::sign_pdf_pkcs7(
                bytes,
                &key,
                &cert,
                &rustbat_signatures::SignatureMetadata {
                    signer: "Local signer".into(),
                    reason: None,
                    location: None,
                    timestamp_utc: "local signing time unavailable".into(),
                },
            )
            .map_err(|e| e.to_string())?;
            let output = rfd::FileDialog::new()
                .add_filter("PDF document", &["pdf"])
                .set_file_name("signed.pdf")
                .save_file()
                .ok_or("Save location selection cancelled")?;
            rustbat_core::atomic_file::write_validated(&output, &signed, |temp| {
                PdfDocument::open_file(temp, None)
                    .map(|_| ())
                    .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
            })
            .map_err(|e| e.to_string())?;
            let report =
                rustbat_signatures::verify_pdf_pkcs7(&signed).map_err(|e| e.to_string())?;
            let (trust_status, trust_label) = match report.signer_cert_der.as_deref() {
                Some(der) => match rustbat_platform::verify_cert_chain_windows(der) {
                    Ok(chain) => (
                        Self::map_windows_trust(chain.status),
                        format!("{:?} — {}", chain.status, chain.detail),
                    ),
                    Err(err) => (
                        rustbat_signatures::ExternalTrustStatus::Invalid,
                        format!("Invalid — {err}"),
                    ),
                },
                None => (
                    rustbat_signatures::ExternalTrustStatus::Invalid,
                    "Not checked (no signer certificate embedded)".into(),
                ),
            };
            let validation = rustbat_signatures::SignatureValidationReport {
                kind: rustbat_signatures::SignatureValidationKind::CryptographicPkcs7,
                valid: Some(report.signature_valid),
                detail: report.detail.clone(),
                signer_cert_der: report.signer_cert_der.clone(),
            };
            Ok(format!(
                "Signed PDF saved; PKCS#7 cryptographic validity: {}; Windows CA trust status: {}; Overall: {} ({})",
                if report.signature_valid {
                    "Valid"
                } else {
                    "Invalid"
                },
                trust_label,
                rustbat_signatures::combine_pkcs7_and_trust_status(
                    &validation,
                    trust_status,
                    false
                )
                .human_label(),
                output.display()
            ))
        })();
        self.ui.status_message = Some(match result {
            Ok(s) => s,
            Err(e) => format!("PDF signing failed: {e}"),
        });
    }

    fn verify_active_signature(&mut self) {
        let result = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| tab.pdf_bytes.as_ref())
            .ok_or("No active PDF".to_string())
            .and_then(|bytes| {
                rustbat_signatures::verify_pdf_pkcs7(bytes).map_err(|e| e.to_string())
            });
        let status = match result {
            Ok(report) => {
                let cryptographic = format!(
                    "PKCS#7 cryptographic validity: {} — {}",
                    if report.signature_valid {
                        "Valid"
                    } else {
                        "Invalid"
                    },
                    report.detail
                );
                let supplied_cert = report.signer_cert_der.clone().or_else(|| {
                    rfd::FileDialog::new()
                        .add_filter("X.509 certificate (DER)", &["der", "cer"])
                        .pick_file()
                        .and_then(|path| std::fs::read(path).ok())
                });
                let (trust_status, trust) = match supplied_cert.as_deref() {
                    Some(der) => match rustbat_platform::verify_cert_chain_windows(der) {
                        Ok(chain) => (Self::map_windows_trust(chain.status), format!("Windows CA trust status: {:?} — {}", chain.status, chain.detail)),
                        Err(err) => (rustbat_signatures::ExternalTrustStatus::Invalid, format!("Windows CA trust status: Invalid — {err}")),
                    },
                    None => (rustbat_signatures::ExternalTrustStatus::Invalid, "Windows CA trust status: Not checked (no embedded certificate; certificate selection cancelled or unreadable)".to_string()),
                };
                let validation = rustbat_signatures::SignatureValidationReport {
                    kind: rustbat_signatures::SignatureValidationKind::CryptographicPkcs7,
                    valid: Some(report.signature_valid),
                    detail: report.detail.clone(),
                    signer_cert_der: supplied_cert,
                };
                format!(
                    "{cryptographic}\n{trust}\nOverall: {}",
                    rustbat_signatures::combine_pkcs7_and_trust_status(
                        &validation,
                        trust_status,
                        false
                    )
                    .human_label()
                )
            }
            Err(e) => format!("Unable to verify: {e}"),
        };
        self.ui.signature_status = status.clone();
        self.ui.status_message = Some(status);
    }

    fn map_windows_trust(
        status: rustbat_platform::CertTrustStatus,
    ) -> rustbat_signatures::ExternalTrustStatus {
        match status {
            rustbat_platform::CertTrustStatus::Trusted => {
                rustbat_signatures::ExternalTrustStatus::Trusted
            }
            rustbat_platform::CertTrustStatus::UntrustedRoot => {
                rustbat_signatures::ExternalTrustStatus::UntrustedRoot
            }
            rustbat_platform::CertTrustStatus::Expired => {
                rustbat_signatures::ExternalTrustStatus::Expired
            }
            rustbat_platform::CertTrustStatus::Revoked => {
                rustbat_signatures::ExternalTrustStatus::Revoked
            }
            rustbat_platform::CertTrustStatus::Invalid
            | rustbat_platform::CertTrustStatus::UnsupportedPlatform => {
                rustbat_signatures::ExternalTrustStatus::Invalid
            }
        }
    }

    fn apply_editor_op<F>(&mut self, op_name: &str, f: F)
    where
        F: FnOnce(&mut lopdf::Document, usize) -> Result<usize, String>,
    {
        let active = self.ui.active_tab;
        let Some((current_bytes, page_idx)) = self
            .ui
            .tabs
            .get(active)
            .and_then(|tab| Some((tab.pdf_bytes.clone()?, tab.page_index)))
        else {
            self.ui.status_message = Some("Open a PDF file first".into());
            return;
        };
        let mut doc = match lopdf::Document::load_mem(&current_bytes) {
            Ok(d) => d,
            Err(err) => {
                self.ui.status_message = Some(format!("{op_name} failed: {err}"));
                return;
            }
        };
        let new_page = match f(&mut doc, page_idx) {
            Ok(p) => p,
            Err(err) => {
                self.ui.status_message = Some(format!("{op_name} failed: {err}"));
                return;
            }
        };
        let mut out = Vec::new();
        if let Err(err) = doc.save_to(&mut out) {
            self.ui.status_message = Some(format!("{op_name} save failed: {err}"));
            return;
        }
        let history = self
            .edit_histories
            .entry(active)
            .or_insert_with(|| EditorHistory::new(20));
        if !history.can_undo() && !history.can_redo() {
            history.push_bytes((*current_bytes).clone());
        }
        history.push_bytes(out.clone());
        let page_count = doc.get_pages().len();
        if let Some(tab) = self.ui.tabs.get_mut(active) {
            tab.pdf_bytes = Some(Arc::new(out));
            tab.page_count = page_count;
            tab.page_index = new_page.min(page_count.saturating_sub(1));
            tab.page_thumbnails.remove(&tab.page_index);
            tab.dirty = true;
        }
        self.ui.re_render_active_page();
        if let (Some(db), Some(path)) = (
            &self.storage,
            self.ui.tabs.get(active).and_then(|tab| tab.path.as_ref()),
        ) && let Err(err) = db.save_recovery_snapshot(
            &path.to_string_lossy(),
            &path.to_string_lossy(),
            self.ui.tabs[active]
                .pdf_bytes
                .as_deref()
                .map_or(&[], |bytes| bytes.as_slice()),
        ) {
            self.ui.status_message = Some(format!(
                "{op_name} applied; recovery snapshot failed: {err}"
            ));
            return;
        }
        self.ui.status_message = Some(format!("{op_name} applied (Ctrl+S to save)"));
    }

    fn commit_active_inline_edit(&mut self) {
        let Some(inline) = self.ui.inline_edit.take() else {
            return;
        };
        let style = self.current_edit_style();
        let op_name = if inline.text.is_empty() {
            "Delete text line"
        } else {
            "Edit page text"
        };
        self.apply_editor_op(op_name, |doc, idx| {
            if !inline.op_indices.is_empty() {
                edit_text_line_in_place(
                    doc,
                    idx,
                    &inline.op_indices,
                    inline.origin_pdf,
                    inline.width_pt,
                    &inline.text,
                    style.clone(),
                )
                .map_err(|e| e.to_string())?;
            } else {
                apply_inline_region_edit(doc, idx, inline.norm_rect, &inline.text, style.clone())
                    .map_err(|e| e.to_string())?;
            }
            Ok(idx)
        });
        self.load_active_page_text_into_editor();
    }

    fn current_edit_style(&self) -> TextStyle {
        const COLORS: [[u8; 3]; 6] = [
            [20, 22, 26],
            [100, 104, 116],
            [220, 25, 56],
            [37, 99, 235],
            [22, 163, 74],
            [124, 58, 237],
        ];
        let custom_font_path = self.ui.selected_pc_font.as_deref().and_then(|family| {
            self.installed_fonts
                .iter()
                .find(|f| f.family == family)
                .and_then(|f| f.variant_path(self.ui.edit_bold, self.ui.edit_italic))
                .map(std::path::Path::to_path_buf)
        });
        TextStyle {
            family: match self.ui.edit_font_family {
                1 => TextFontFamily::Times,
                2 => TextFontFamily::Courier,
                _ => TextFontFamily::Helvetica,
            },
            size_pt: f32::from(self.ui.edit_font_size.clamp(8, 72)),
            bold: self.ui.edit_bold,
            italic: self.ui.edit_italic,
            underline: self.ui.edit_underline,
            rgb: COLORS[self.ui.edit_color_idx.min(5)],
            align: match self.ui.edit_align {
                1 => TextAlign::Center,
                2 => TextAlign::Right,
                _ => TextAlign::Left,
            },
            line_height_factor: 1.35,
            custom_font_path,
        }
    }

    fn load_active_page_text_into_editor(&mut self) {
        if self.ui.installed_fonts.is_empty() && !self.installed_fonts.is_empty() {
            self.ui.installed_fonts = self
                .installed_fonts
                .iter()
                .map(|f| f.family.clone())
                .collect();
        }
        let Some(tab) = self.ui.tabs.get(self.ui.active_tab) else {
            self.ui.page_text_lines.clear();
            return;
        };
        let Some(bytes) = tab.pdf_bytes.as_deref() else {
            self.ui.page_text_lines.clear();
            return;
        };
        let page_index = tab.page_index;
        match lopdf::Document::load_mem(bytes) {
            Ok(doc) => {
                self.ui.page_text_lines = extract_clickable_text_lines(&doc, page_index)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|l| rustbat_ui::canvas_overlay::ClickableTextLine {
                        text: l.text,
                        norm_rect: l.norm_rect,
                        font_size_pt: l.font_size_pt,
                        op_indices: l.op_indices,
                        origin_pdf: l.origin_pdf,
                        width_pt: l.width_pt,
                        font_family: l.font_family,
                        bold: l.bold,
                        italic: l.italic,
                        rgb: l.rgb,
                    })
                    .collect();
                match extract_editable_page_text(&doc, page_index) {
                    Ok(extracted) => {
                        self.ui.edit_text_content =
                            iced::widget::text_editor::Content::with_text(&extracted);
                    }
                    Err(err) => {
                        self.ui.status_message = Some(format!("Could not read page text: {err}"));
                    }
                }
            }
            Err(err) => {
                self.ui.page_text_lines.clear();
                self.ui.status_message = Some(format!("Could not read page text: {err}"));
            }
        }
    }

    fn move_active_page(&mut self, delta: isize) {
        self.apply_editor_op("Reorder page", |doc, idx| {
            let count = doc.get_pages().len();
            let target = idx as isize + delta;
            if target < 0 || target as usize >= count {
                return Err("Page is already at the boundary".into());
            }
            let target = target as usize;
            let mut order: Vec<usize> = (0..count).collect();
            order.swap(idx, target);
            reorder_pages(doc, &order).map_err(|e| e.to_string())?;
            Ok(target)
        });
    }

    fn delete_active_page(&mut self) {
        self.apply_editor_op("Delete page", |doc, idx| {
            delete_page(doc, idx).map_err(|e| e.to_string())?;
            Ok(idx.saturating_sub(1))
        });
    }

    fn duplicate_active_page(&mut self) {
        self.apply_editor_op("Duplicate page", |doc, idx| {
            duplicate_page(doc, idx).map_err(|e| e.to_string())?;
            Ok(idx + 1)
        });
    }

    fn rotate_active_page(&mut self) {
        self.apply_editor_op("Rotate page", |doc, idx| {
            rotate_page(doc, idx, 90).map_err(|e| e.to_string())?;
            Ok(idx)
        });
    }

    fn undo_active_edit(&mut self) {
        let active = self.ui.active_tab;
        let Some(prev) = self
            .edit_histories
            .get_mut(&active)
            .and_then(|h| h.undo().map(<[u8]>::to_vec))
        else {
            self.ui.status_message = Some("Nothing to undo".into());
            return;
        };
        let page_count = lopdf::Document::load_mem(&prev)
            .map(|d| d.get_pages().len())
            .unwrap_or(1);
        if let Some(tab) = self.ui.tabs.get_mut(active) {
            tab.pdf_bytes = Some(Arc::new(prev));
            tab.page_count = page_count;
            tab.page_index = tab.page_index.min(page_count.saturating_sub(1));
        }
        self.ui.re_render_active_page();
        self.ui.status_message = Some("Undid last PDF edit".into());
    }

    fn redo_active_edit(&mut self) {
        let active = self.ui.active_tab;
        let Some(next) = self
            .edit_histories
            .get_mut(&active)
            .and_then(|h| h.redo().map(<[u8]>::to_vec))
        else {
            self.ui.status_message = Some("Nothing to redo".into());
            return;
        };
        let page_count = lopdf::Document::load_mem(&next)
            .map(|d| d.get_pages().len())
            .unwrap_or(1);
        if let Some(tab) = self.ui.tabs.get_mut(active) {
            tab.pdf_bytes = Some(Arc::new(next));
            tab.page_count = page_count;
            tab.page_index = tab.page_index.min(page_count.saturating_sub(1));
        }
        self.ui.re_render_active_page();
        self.ui.status_message = Some("Redid PDF edit".into());
    }

    fn merge_pdfs_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new()
            .add_filter("PDF documents", &["pdf"])
            .pick_files()
        else {
            return;
        };
        if files.len() < 2 {
            self.ui.status_message = Some("Select at least 2 PDF files to merge".into());
            return;
        }
        let mut inputs = Vec::with_capacity(files.len());
        for f in &files {
            match std::fs::read(f) {
                Ok(b) => inputs.push(b),
                Err(err) => {
                    self.ui.status_message = Some(format!("Failed reading {}: {err}", f.display()));
                    return;
                }
            }
        }
        let merged = match merge_pdfs(&inputs) {
            Ok(b) => b,
            Err(err) => {
                self.ui.status_message = Some(format!("Merge failed: {err}"));
                return;
            }
        };
        if let Some(out_path) = rfd::FileDialog::new()
            .add_filter("PDF document", &["pdf"])
            .set_file_name("merged.pdf")
            .save_file()
        {
            match rustbat_core::atomic_file::write_validated(&out_path, &merged, |temp| {
                PdfDocument::open_file(temp, None)
                    .map(|_| ())
                    .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
            }) {
                Ok(()) => {
                    let pages = PdfDocument::open_file(&out_path, None)
                        .map(|document| document.page_count())
                        .unwrap_or(0);
                    let opened = self.ui.open_pdf_path(out_path.clone());
                    self.ui.status_message = Some(match opened {
                        Ok(()) => format!(
                            "Merged {} PDFs into {} ({pages} pages)",
                            files.len(),
                            out_path.display()
                        ),
                        Err(err) => format!(
                            "Merged {} PDFs into {} ({pages} pages), but could not open it: {err}",
                            files.len(),
                            out_path.display()
                        ),
                    });
                }
                Err(err) => self.ui.status_message = Some(format!("Merge save failed: {err}")),
            }
        }
    }

    fn restore_recovery_snapshot(&mut self, doc_id: &str) {
        let result = self
            .storage
            .as_ref()
            .ok_or_else(|| "Recovery storage is unavailable".to_string())
            .and_then(|db| {
                let snapshot = if doc_id.is_empty() {
                    db.list_recovery_snapshots()
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .next()
                        .ok_or_else(|| "No recovery snapshots are available".to_string())?
                } else {
                    db.load_recovery_snapshot(doc_id)
                        .map_err(|e| e.to_string())?
                        .ok_or_else(|| "Recovery snapshot was not found".to_string())?
                };
                let bytes = snapshot.pdf_bytes;
                let temp_path = std::env::temp_dir().join(format!(
                    "rustbat-recovery-{}.pdf",
                    snapshot.doc_id.replace(['/', '\\', ':'], "_")
                ));
                rustbat_core::atomic_file::write_validated(&temp_path, &bytes, |temp| {
                    PdfDocument::open_file(temp, None)
                        .map(|_| ())
                        .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
                })
                .map_err(|e| e.to_string())?;
                self.ui.open_pdf_path(temp_path.clone())?;
                if let Some(tab) = self.ui.tabs.get_mut(self.ui.active_tab) {
                    tab.title = format!(
                        "{} (recovered)",
                        PathBuf::from(&snapshot.original_path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("Document.pdf")
                    );
                    tab.path = Some(temp_path);
                }
                Ok(snapshot.doc_id)
            });
        self.ui.status_message = Some(match result {
            Ok(id) => format!(
                "Restored recovery snapshot {id} into a temporary tab; original file was not changed"
            ),
            Err(err) => format!("Could not restore recovery snapshot: {err}"),
        });
    }

    fn redact_active_text(&mut self, needle: &str) {
        let active = self.ui.active_tab;
        let Some(current) = self
            .ui
            .tabs
            .get(active)
            .and_then(|tab| tab.pdf_bytes.clone())
        else {
            self.ui.status_message = Some("Open a PDF file first".into());
            return;
        };
        let risks = match lopdf::Document::load_mem(&current) {
            Ok(doc) => rustbat_security::inspect_redaction_risks(&doc),
            Err(err) => {
                self.ui.status_message = Some(format!("Redaction inspection failed: {err}"));
                return;
            }
        };
        let redacted = match rustbat_security::redact_text_in_pdf(&current, needle) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.ui.status_message = Some(format!("Redaction failed: {err}"));
                return;
            }
        };
        let history = self
            .edit_histories
            .entry(active)
            .or_insert_with(|| EditorHistory::new(20));
        if !history.can_undo() && !history.can_redo() {
            history.push_bytes((*current).clone());
        }
        history.push_bytes(redacted.clone());
        let page_count = lopdf::Document::load_mem(&redacted)
            .map(|doc| doc.get_pages().len())
            .unwrap_or(1)
            .max(1);
        if let Some(tab) = self.ui.tabs.get_mut(active) {
            tab.pdf_bytes = Some(Arc::new(redacted));
            tab.page_count = page_count;
            tab.page_index = tab.page_index.min(page_count - 1);
        }
        self.ui.re_render_active_page();
        let risk_count = risks.pages_with_images.len() + risks.pages_with_composite_fonts.len();
        self.ui.status_message = Some(if risk_count > 0 {
            format!(
                "Text redaction applied; review carefully: image content on {} page(s), composite fonts on {} page(s) may contain uninspected text. Ctrl+S to save",
                risks.pages_with_images.len(),
                risks.pages_with_composite_fonts.len()
            )
        } else {
            "Text redaction applied and verified; Ctrl+S to save".into()
        });
    }

    fn import_docx_dialog(&mut self) {
        let Some(input) = rfd::FileDialog::new()
            .add_filter("Word documents", &["docx"])
            .pick_file()
        else {
            return;
        };
        let bytes = match std::fs::read(&input) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.ui.status_message = Some(format!("DOCX read failed: {err}"));
                return;
            }
        };
        let pdf = match rustbat_convert::import_docx_to_pdf(&bytes) {
            Ok(pdf) => pdf,
            Err(err) => {
                self.ui.status_message = Some(format!("DOCX import failed: {err}"));
                return;
            }
        };
        let default_name = input
            .file_stem()
            .and_then(|s| s.to_str())
            .map_or_else(|| "document.pdf".to_string(), |s| format!("{s}.pdf"));
        let Some(output) = rfd::FileDialog::new()
            .add_filter("PDF document", &["pdf"])
            .set_file_name(default_name)
            .save_file()
        else {
            return;
        };
        match rustbat_core::atomic_file::write_validated(&output, &pdf, |temp| {
            PdfDocument::open_file(temp, None)
                .map(|_| ())
                .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
        }) {
            Ok(()) => match self.ui.open_pdf_path(output.clone()) {
                Ok(()) => {
                    self.ui.status_message = Some(format!("Imported DOCX to {}", output.display()))
                }
                Err(err) => {
                    self.ui.status_message =
                        Some(format!("PDF saved but could not open tab: {err}"))
                }
            },
            Err(err) => self.ui.status_message = Some(format!("DOCX PDF save failed: {err}")),
        }
    }

    fn run_batch_compression(&mut self) {
        let Some(files) = rfd::FileDialog::new()
            .add_filter("PDF documents", &["pdf"])
            .pick_files()
        else {
            return;
        };
        let selected = files.len();
        let mut succeeded = 0usize;
        let mut failures = Vec::new();
        for input in files {
            let outcome = (|| -> Result<(), String> {
                let bytes = std::fs::read(&input)
                    .map_err(|e| format!("{}: read failed: {e}", input.display()))?;
                let compressed = compress_pdf(&bytes)
                    .map_err(|e| format!("{}: compression failed: {e}", input.display()))?;
                let output = rustbat_batch::unique_output_path_from_template(
                    input.parent().unwrap_or_else(|| std::path::Path::new(".")),
                    "{stem}.{op}.pdf",
                    &input,
                    1,
                    "compressed",
                );
                rustbat_core::atomic_file::write_validated(&output, &compressed, |temp| {
                    PdfDocument::open_file(temp, None)
                        .map(|_| ())
                        .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
                })
                .map_err(|e| format!("{}: save failed: {e}", output.display()))
            })();
            match outcome {
                Ok(()) => succeeded += 1,
                Err(err) => failures.push(err),
            }
        }
        self.ui.status_message = Some(if failures.is_empty() {
            format!(
                "Compressed {succeeded} of {selected} PDF(s); unique outputs saved beside source files"
            )
        } else {
            format!(
                "Batch compression: {succeeded}/{selected} succeeded; {} failed: {}",
                failures.len(),
                failures.join("; ")
            )
        });
    }

    fn split_active_pdf(&mut self) {
        let Some(tab) = self.ui.tabs.get(self.ui.active_tab) else {
            self.ui.status_message = Some("Open a PDF file first".into());
            return;
        };
        let Some(bytes) = tab.pdf_bytes.as_ref() else {
            self.ui.status_message = Some("Active document has no PDF bytes".into());
            return;
        };
        let page_idx = tab.page_index;
        let split_bytes = match split_pdf_range(bytes, page_idx, page_idx) {
            Ok(b) => b,
            Err(err) => {
                self.ui.status_message = Some(format!("Split failed: {err}"));
                return;
            }
        };
        if let Some(out_path) = rfd::FileDialog::new()
            .add_filter("PDF document", &["pdf"])
            .set_file_name(format!("page-{}.pdf", page_idx + 1))
            .save_file()
        {
            match rustbat_core::atomic_file::write_validated(&out_path, &split_bytes, |temp| {
                PdfDocument::open_file(temp, None)
                    .map(|_| ())
                    .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
            }) {
                Ok(()) => {
                    self.ui.status_message = Some(format!(
                        "Extracted page {} to {} (1 page)",
                        page_idx + 1,
                        out_path.display()
                    ));
                }
                Err(err) => self.ui.status_message = Some(format!("Split save failed: {err}")),
            }
        }
    }

    fn compress_active_pdf(&mut self) {
        let Some(bytes) = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| tab.pdf_bytes.clone())
        else {
            self.ui.status_message = Some("Open a PDF file first".into());
            return;
        };
        let before = bytes.len();
        let compressed = match compress_pdf(&bytes) {
            Ok(b) => b,
            Err(err) => {
                self.ui.status_message = Some(format!("Compress failed: {err}"));
                return;
            }
        };
        let after = compressed.len();
        if let Some(out_path) = rfd::FileDialog::new()
            .add_filter("PDF document", &["pdf"])
            .set_file_name("compressed.pdf")
            .save_file()
        {
            match rustbat_core::atomic_file::write_validated(&out_path, &compressed, |temp| {
                PdfDocument::open_file(temp, None)
                    .map(|_| ())
                    .map_err(|e| rustbat_core::Error::InvalidInput(e.to_string()))
            }) {
                Ok(()) => {
                    self.ui.status_message = Some(format!(
                        "Compressed PDF saved to {} ({before} B -> {after} B)",
                        out_path.display()
                    ));
                }
                Err(err) => self.ui.status_message = Some(format!("Compress save failed: {err}")),
            }
        }
    }

    fn compare_pdfs_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new()
            .add_filter("PDF documents", &["pdf"])
            .pick_files()
        else {
            return;
        };
        if files.len() != 2 {
            self.ui.status_message = Some("Select exactly 2 PDF files to compare".into());
            return;
        }
        let left = match PdfDocument::open_file(&files[0], None) {
            Ok(d) => d,
            Err(err) => {
                self.ui.status_message = Some(format!("Open left PDF failed: {err}"));
                return;
            }
        };
        let right = match PdfDocument::open_file(&files[1], None) {
            Ok(d) => d,
            Err(err) => {
                self.ui.status_message = Some(format!("Open right PDF failed: {err}"));
                return;
            }
        };
        match compare_documents(&left, &right) {
            Ok(diff) => {
                self.ui.status_message = Some(format!(
                    "Compare: {} changed page(s), left={}, right={}",
                    diff.changed_pages.len(),
                    diff.left_pages,
                    diff.right_pages
                ));
            }
            Err(err) => {
                self.ui.status_message = Some(format!(
                    "Compare failed for {} and {}: {err}",
                    files[0].display(),
                    files[1].display()
                ))
            }
        }
    }

    fn validate_active_form(&mut self) {
        let Some(bytes) = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| tab.pdf_bytes.as_ref())
        else {
            self.ui.status_message = Some("Open a PDF before validating form fields".into());
            return;
        };
        match lopdf::Document::load_mem(bytes) {
            Ok(document) => {
                let missing = rustbat_forms::validate_required_fields(&document);
                self.ui.status_message = Some(if missing.is_empty() {
                    "All required form fields are complete".into()
                } else {
                    format!("Missing required form fields: {}", missing.join(", "))
                });
            }
            Err(err) => self.ui.status_message = Some(format!("Form validation failed: {err}")),
        }
    }

    fn reset_active_form(&mut self) {
        let Some(bytes) = self
            .ui
            .tabs
            .get(self.ui.active_tab)
            .and_then(|tab| tab.pdf_bytes.clone())
        else {
            self.ui.status_message = Some("Open a PDF before resetting form fields".into());
            return;
        };
        let mut document = match lopdf::Document::load_mem(&bytes) {
            Ok(document) => document,
            Err(err) => {
                self.ui.status_message = Some(format!("Form reset failed: {err}"));
                return;
            }
        };
        if let Err(err) = rustbat_forms::reset_form_fields(&mut document) {
            self.ui.status_message = Some(format!("Form reset failed: {err}"));
            return;
        }
        let mut reset_bytes = Vec::new();
        if let Err(err) = document.save_to(&mut reset_bytes) {
            self.ui.status_message = Some(format!("Form reset could not serialize the PDF: {err}"));
            return;
        }
        let page_count = document.get_pages().len().max(1);
        if let Some(tab) = self.ui.tabs.get_mut(self.ui.active_tab) {
            tab.pdf_bytes = Some(Arc::new(reset_bytes));
            tab.page_count = page_count;
            tab.page_index = tab.page_index.min(page_count - 1);
        }
        self.ui.re_render_active_page();
        self.ui.status_message =
            Some("Form fields reset to their defaults; save the PDF to keep the changes".into());
    }

    fn scrub_active_metadata(&mut self) {
        self.apply_editor_op("Scrub metadata", |doc, idx| {
            scrub_metadata(doc);
            Ok(idx)
        });
    }

    fn view(&self) -> iced::Element<'_, AppMsg> {
        self.ui.view().map(AppMsg::Ui)
    }

    fn theme(&self) -> Theme {
        if self.ui.is_dark() {
            Theme::Dark
        } else {
            Theme::Light
        }
    }
}

async fn tokio_sleep(dur: Duration) {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(dur);
        let _ = tx.send(());
    });
    let _ = rx.recv();
}

fn save_rgba_png(path: &PathBuf, width: u32, height: u32, bytes: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(file, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(bytes).map_err(|e| e.to_string())
}

fn main() -> iced::Result {
    let cli = CliArgs::parse();
    let paths = AppPaths::discover()
        .unwrap_or_else(|_| AppPaths::from_root(PathBuf::from(".rustbat-data")));
    let _ = std::fs::create_dir_all(&paths.logs_dir);
    let _ = logging::init(&paths.logs_dir);
    rb_panic::install_hook();
    let config = AppConfig::load(&paths.config_file).unwrap_or_default();
    let storage = rustbat_storage::open(&paths.database_file).ok();

    let icon = load_window_icon();
    let size = if cli.parity_capture {
        Size::new(cli.parity_width, cli.parity_height)
    } else {
        Size::new(1280.0, 800.0)
    };
    let mut settings = window::Settings {
        size,
        min_size: Some(Size::new(640.0, 480.0)),
        decorations: !cli.parity_capture,
        resizable: true,
        exit_on_close_request: false,
        icon,
        ..window::Settings::default()
    };
    if cli.parity_capture {
        settings.position = window::Position::Specific(iced::Point::new(0.0, 0.0));
    }

    let storage_cell = std::cell::RefCell::new(storage);
    let parity_scale = cli.parity_scale;
    let application = iced::application(
        move || {
            let st = storage_cell.borrow_mut().take();
            App::boot(cli.clone(), paths.clone(), config.clone(), st)
        },
        App::update,
        App::view,
    )
    .subscription(App::subscription)
    .title("RustBat")
    .default_font(Font::with_name("Segoe UI"))
    .theme(App::theme)
    .window(settings);
    if let Some(scale) = parity_scale {
        application.scale_factor(move |_| scale).run()
    } else {
        application.run()
    }
}

fn load_window_icon() -> Option<window::Icon> {
    let bytes = include_bytes!("../../../assets/branding/RustBat-Infinity-64.png");
    let dec = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    window::icon::from_rgba(buf, info.width, info.height).ok()
}
