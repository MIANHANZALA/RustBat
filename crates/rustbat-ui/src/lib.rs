//! High-fidelity native Iced UI for RustBat's Home Dashboard and Document Workspace.
//!
//! All colors, typography, spacing, icons, and branding SVGs come from `rustbat-design`,
//! derived from the live computed CSS of `design-reference/original/RustBat-Studio-06.html`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use iced::alignment::{Horizontal, Vertical};
use iced::border::Radius;
use iced::font::Weight;
use iced::widget::{
    Column, Row, Space, Stack, button, container, image, responsive, scrollable, svg, text,
    text_editor, text_input, tooltip,
};
use iced::{Background, Border, Color, Element, Length, Padding, Shadow};
use rustbat_annotations::{Annotation, AnnotationKind, AnnotationStore};
use rustbat_design::{
    COLLECTION_COLORS, DARK, LIGHT, OLED, Palette, QUICK_ACTIONS, Rgb, fixture_cover_svg,
    fixture_page_svg, icon_svg, layout, motion, pdf_badge_svg, wordmark_svg,
};
use rustbat_pdf::PdfDocument;
use rustbat_render::PdfRenderer;
use rustbat_search::{CommandItem, DocumentSearchIndex, SearchOptions, rank_commands};

pub mod canvas_overlay;
mod styles;
use styles::{
    c, card_btn_style, icon_btn_style, outline_btn_style, pad, panel_style, primary_btn_style,
    toggle_btn_style, transparent_btn_style, ui_font,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
    Oled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    AllTools,
    Recent,
    Starred,
    Collection(usize),
    Workspace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceMode {
    Read,
    Edit,
    Annotate,
    Organize,
    FillAndSign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspacePanel {
    Pages,
    Bookmarks,
    Annotations,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    None,
    About,
    Settings,
    CommandPalette,
    FindInDoc,
    Recovery,
    Batch,
    Print,
    Ocr,
    Sign,
    Protect,
    DocumentInfo,
    UnsavedChanges,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingClose {
    Tab(usize),
    Window,
}

#[derive(Debug, Clone)]
pub struct SecuritySummary {
    pub encrypted: bool,
    pub has_metadata_stream: bool,
    pub has_javascript: bool,
    pub has_launch_action: bool,
    pub has_embedded_files: bool,
}

#[derive(Debug, Clone)]
pub struct LibraryItem {
    pub title: String,
    pub collection: String,
    pub last_opened: String,
    pub size_label: String,
    pub page_label: String,
    pub starred: bool,
    pub fixture_index: Option<usize>,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct WindowsCertSummary {
    pub subject: String,
    pub issuer: String,
    pub has_private_key: bool,
    pub expired: bool,
}

#[derive(Debug, Clone)]
pub struct OpenTab {
    pub title: String,
    pub section: String,
    pub page_index: usize,
    pub page_count: usize,
    pub zoom_pct: u32,
    pub rotation_deg: u16,
    pub fixture_cover: Option<usize>,
    pub pdf_bytes: Option<Arc<Vec<u8>>>,
    pub search_index: Option<DocumentSearchIndex>,
    pub rendered_page: Option<image::Handle>,
    pub rendered_aspect: f32,
    pub page_thumbnails: HashMap<usize, image::Handle>,
    pub page_marks: HashMap<usize, Vec<canvas_overlay::Mark>>,
    pub canvas_undo: HashMap<usize, Vec<Vec<canvas_overlay::Mark>>>,
    pub canvas_redo: HashMap<usize, Vec<Vec<canvas_overlay::Mark>>>,
    pub selected_mark: Option<usize>,
    pub editing_mark: Option<usize>,
    pub dirty: bool,
    pub path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CommentEntry {
    pub author: String,
    pub initials: String,
    pub time: String,
    pub page_num: usize,
    pub text: String,
    pub resolved: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    WindowResized(f32, f32),
    ResizeInspector(f32),
    CanvasAction(canvas_overlay::CanvasAction),
    Navigate(Screen),
    ToggleTheme,
    ToggleGridView(bool),
    ToggleStar(usize),
    OpenFileDialog,
    OpenDocument(usize),
    ShowDocumentInfo(usize),
    CreateBlankPdf,
    SaveDocument,
    SaveDocumentAs,
    SaveSymbolSvg,
    SaveWordmarkSvg,
    PrintDocument,
    CyclePrinter,
    PrintCopiesDec,
    PrintCopiesInc,
    TogglePrintLandscape,
    TogglePrintGrayscale,
    TogglePrintCurrentPage,
    CyclePrintPaperSize,
    CyclePrintDuplexMode,
    PrintPageRangeChanged(String),
    ExecuteNativePrint,
    PickOcrDetectionModel,
    PickOcrRecognitionModel,
    RunOcrCurrentPage,
    SignPdfWithKeyAndCert,
    VerifyActivePdfSignature,
    CloseTab(usize),
    SaveAndClosePending,
    DiscardAndClosePending,
    CancelPendingClose,
    SelectTab(usize),
    SetWorkspaceMode(WorkspaceMode),
    ToggleComments,
    ToggleLeftPanel,
    ShowWorkspacePanel(WorkspacePanel),
    PrevPage,
    NextPage,
    ZoomIn,
    ZoomOut,
    FitPage,
    RotatePage,
    MovePageLeft,
    MovePageRight,
    DeleteCurrentPage,
    DuplicateCurrentPage,
    RotateCurrentPage,
    UndoEdit,
    RedoEdit,
    InsertTextBox,
    EditTextAction(text_editor::Action),
    EditFindChanged(String),
    EditReplaceChanged(String),
    EditSetFontFamily(usize),
    EditFontSizeDec,
    EditFontSizeInc,
    EditToggleBold,
    EditToggleItalic,
    EditToggleUnderline,
    EditSetAlign(usize),
    EditSetColor(usize),
    EditFontFilterChanged(String),
    EditSelectPcFont(Option<String>),
    EditInlineTextChanged(String),
    SelectedLineEditorAction(text_editor::Action),
    LoadPageTextToEditor,
    ApplyPageTextEdit,
    ReplacePageTextEdit,
    CommitInlineEdit,
    CancelInlineEdit,
    AddWatermark,
    AddPageNumbers,
    MergePdfs,
    SplitCurrentPdf,
    CompressCurrentPdf,
    ComparePdfs,
    ScrubMetadata,
    ExportCurrentPng,
    ExportDocx,
    ExportHtml,
    ExportMarkdown,
    ExportXlsx,
    ExportPptx,
    ExportSvg,
    SanitizeDocument,
    RestoreRecoverySnapshot(String),
    DiscardRecoverySnapshot(String),
    FlattenFormFields,
    ValidateRequiredFields,
    ResetFormFields,
    RedactText(String),
    ImportDocxToPdf,
    RunBatchOperation,
    ToggleSelectAllPages,
    OpenDialog(DialogKind),
    CloseDialog,
    SelectTool(usize),
    CommentDraftChanged(String),
    PostComment,
    ToggleResolveComment(usize),
    SearchQueryChanged(String),
    ToggleSearchCase,
    ToggleSearchWholeWord,
    ToggleSearchRegex,
    JumpToPage(usize),
    ToggleReduceMotion,
    UndoAnnotation,
    RedoAnnotation,
    Noop,
    ProtectUserPasswordChanged(String),
    ProtectOwnerPasswordChanged(String),
    EncryptActivePdf,
    DecryptActivePdf,
}

pub struct RustBatUi {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub inspector_width: f32,
    pub theme: ThemeMode,
    pub screen: Screen,
    pub grid_view: bool,
    pub fixture_mode: bool,
    pub library: Vec<LibraryItem>,
    pub collections: Vec<String>,
    pub tabs: Vec<OpenTab>,
    pub active_tab: usize,
    pub workspace_mode: WorkspaceMode,
    pub select_all_pages: bool,
    pub show_comments: bool,
    pub show_left_panel: bool,
    pub workspace_panel: WorkspacePanel,
    pub active_tool: usize,
    pub comments: Vec<CommentEntry>,
    pub comment_draft: String,
    pub comment_filter: usize,
    pub search_query: String,
    pub search_results: Vec<(usize, String)>,
    pub search_error: Option<String>,
    pub search_case_sensitive: bool,
    pub search_whole_word: bool,
    pub search_regex: bool,
    pub reduce_motion: bool,
    pub annotations: AnnotationStore,
    pub dialog: DialogKind,
    pub pending_close: Option<PendingClose>,
    pub status_message: Option<String>,
    pub available_printers: Vec<String>,
    pub selected_printer_idx: usize,
    pub print_copies: u32,
    pub print_landscape: bool,
    pub print_grayscale: bool,
    pub print_current_page_only: bool,
    pub print_paper_size_idx: usize,
    pub print_duplex_mode_idx: usize,
    pub print_page_range: String,
    pub ocr_detection_model: Option<PathBuf>,
    pub ocr_recognition_model: Option<PathBuf>,
    pub ocr_status: String,
    pub windows_cert_count: usize,
    pub signature_status: String,
    pub windows_cert_details: Vec<WindowsCertSummary>,
    pub recovery_snapshot_ids: Vec<String>,
    pub document_info_index: Option<usize>,
    pub security_summary: Option<SecuritySummary>,
    pub user_password: String,
    pub owner_password: String,
    pub edit_text_content: text_editor::Content,
    pub selected_line_content: text_editor::Content,
    pub selected_line_focused: bool,
    pub edit_find: String,
    pub edit_replace: String,
    pub edit_font_family: usize,
    pub edit_font_size: u16,
    pub edit_bold: bool,
    pub edit_italic: bool,
    pub edit_underline: bool,
    pub edit_align: usize,
    pub edit_color_idx: usize,
    pub page_text_lines: Vec<canvas_overlay::ClickableTextLine>,
    pub installed_fonts: Vec<String>,
    pub font_filter: String,
    pub selected_pc_font: Option<String>,
    pub inline_edit: Option<canvas_overlay::InlineEditState>,
    pub panel_transition: motion::Transition,
    pub dialog_transition: motion::Transition,
    pub theme_transition: motion::Transition,
    pub tab_transition: motion::Transition,
    animation_last_tick: Instant,
    dialog_visual: DialogKind,
}

impl Default for RustBatUi {
    fn default() -> Self {
        Self::new_production()
    }
}

impl RustBatUi {
    /// RGB swatch lookup matching the Edit inspector color picker.
    #[must_use]
    pub fn edit_color_rgb(idx: usize) -> [u8; 3] {
        const COLORS: [[u8; 3]; 6] = [
            [20, 22, 26],
            [100, 104, 116],
            [220, 25, 56],
            [37, 99, 235],
            [22, 163, 74],
            [124, 58, 237],
        ];
        COLORS[idx.min(5)]
    }

    fn closest_color_swatch(rgb: [u8; 3]) -> usize {
        (0..6)
            .min_by_key(|&i| {
                let s = Self::edit_color_rgb(i);
                let dr = i32::from(rgb[0]) - i32::from(s[0]);
                let dg = i32::from(rgb[1]) - i32::from(s[1]);
                let db = i32::from(rgb[2]) - i32::from(s[2]);
                dr * dr + dg * dg + db * db
            })
            .unwrap_or(0)
    }

    fn match_installed_font(installed: &[String], target: &str) -> (usize, Option<String>) {
        let lower = target.trim().to_ascii_lowercase();
        let class_idx = if lower.contains("times")
            || lower.contains("georgia")
            || lower.contains("cambria")
            || lower.contains("garamond")
            || lower.contains("serif")
        {
            1 // Serif
        } else if lower.contains("courier") || lower.contains("consolas") || lower.contains("mono")
        {
            2 // Mono
        } else {
            0 // Sans
        };
        if !lower.is_empty() {
            if let Some(exact) = installed.iter().find(|f| f.to_ascii_lowercase() == lower) {
                return (class_idx, Some(exact.clone()));
            }
            if let Some(partial) = installed.iter().find(|f| {
                let fl = f.to_ascii_lowercase();
                fl.contains(&lower) || lower.contains(&fl)
            }) {
                return (class_idx, Some(partial.clone()));
            }
        }
        // Fallback to closest installed font matching the family class.
        let fallbacks: &[&str] = match class_idx {
            1 => &["Times New Roman", "Georgia", "Cambria"],
            2 => &["Courier New", "Consolas"],
            _ => &["Arial", "Segoe UI", "Calibri"],
        };
        for fb in fallbacks {
            if let Some(found) = installed.iter().find(|f| f.eq_ignore_ascii_case(fb)) {
                return (class_idx, Some(found.clone()));
            }
        }
        (class_idx, None)
    }

    /// Clean production state — zero sample documents.
    #[must_use]
    pub fn new_production() -> Self {
        Self {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            inspector_width: 300.0,
            theme: ThemeMode::Light,
            screen: Screen::Home,
            grid_view: false,
            fixture_mode: false,
            library: Vec::new(),
            collections: vec!["Design".into(), "Research".into(), "Business".into()],
            tabs: Vec::new(),
            active_tab: 0,
            workspace_mode: WorkspaceMode::Read,
            select_all_pages: false,
            show_comments: false,
            show_left_panel: true,
            workspace_panel: WorkspacePanel::Pages,
            active_tool: 0,
            comments: Vec::new(),
            comment_draft: String::new(),
            comment_filter: 0,
            search_query: String::new(),
            search_results: Vec::new(),
            search_error: None,
            search_case_sensitive: false,
            search_whole_word: false,
            search_regex: false,
            reduce_motion: false,
            annotations: AnnotationStore::new(),
            dialog: DialogKind::None,
            pending_close: None,
            status_message: None,
            available_printers: Vec::new(),
            selected_printer_idx: 0,
            print_copies: 1,
            print_landscape: false,
            print_grayscale: false,
            print_current_page_only: false,
            print_paper_size_idx: 0,
            print_duplex_mode_idx: 0,
            print_page_range: String::new(),
            ocr_detection_model: None,
            ocr_recognition_model: None,
            ocr_status: "Models not selected".into(),
            windows_cert_count: 0,
            signature_status: "No signature operation performed".into(),
            windows_cert_details: Vec::new(),
            recovery_snapshot_ids: Vec::new(),
            document_info_index: None,
            security_summary: None,
            user_password: String::new(),
            owner_password: String::new(),
            edit_text_content: text_editor::Content::new(),
            selected_line_content: text_editor::Content::new(),
            selected_line_focused: false,
            edit_find: String::new(),
            edit_replace: String::new(),
            edit_font_family: 0,
            edit_font_size: 12,
            edit_bold: false,
            edit_italic: false,
            edit_underline: false,
            edit_align: 0,
            edit_color_idx: 0,
            page_text_lines: Vec::new(),
            installed_fonts: Vec::new(),
            font_filter: String::new(),
            selected_pc_font: None,
            inline_edit: None,
            panel_transition: motion::Transition::idle(1.0),
            dialog_transition: motion::Transition::idle(0.0),
            theme_transition: motion::Transition::idle(0.0),
            tab_transition: motion::Transition::idle(1.0),
            animation_last_tick: Instant::now(),
            dialog_visual: DialogKind::None,
        }
    }

    /// Dev-only parity fixture reproducing `RustBat-Studio-06.html` exactly.
    #[must_use]
    pub fn new_with_parity_fixture() -> Self {
        let names = [
            (
                "Forma â€” Brand Guidelines",
                "Design",
                "Just now",
                "4.8 MB",
                "1 / 8",
                true,
            ),
            (
                "Alpine Atlas",
                "Research",
                "18 min ago",
                "12.6 MB",
                "3 / 8",
                false,
            ),
            (
                "Orbit Design System",
                "Design",
                "1 hour ago",
                "8.3 MB",
                "2 / 8",
                false,
            ),
            (
                "Annual Report 2025",
                "Business",
                "3 hours ago",
                "3.1 MB",
                "5 / 8",
                true,
            ),
            (
                "Studio Agreement",
                "Business",
                "Yesterday",
                "1.2 MB",
                "1 / 8",
                false,
            ),
            (
                "Research Notes",
                "Research",
                "Yesterday",
                "2.6 MB",
                "1 / 8",
                false,
            ),
            (
                "Project Proposal",
                "Design",
                "Dec 19",
                "4.5 MB",
                "1 / 8",
                false,
            ),
            (
                "Invoice 1042",
                "Business",
                "Dec 18",
                "0.7 MB",
                "1 / 8",
                false,
            ),
        ];
        let library = names
            .iter()
            .enumerate()
            .map(
                |(i, &(title, col, last, size, page, starred))| LibraryItem {
                    title: title.into(),
                    collection: col.into(),
                    last_opened: last.into(),
                    size_label: size.into(),
                    page_label: page.into(),
                    starred,
                    fixture_index: Some(i),
                    path: None,
                },
            )
            .collect();

        let tabs = vec![
            OpenTab {
                title: "Forma â€” Brand Guidelines.pdf".into(),
                section: "Cover".into(),
                page_index: 0,
                page_count: 8,
                zoom_pct: 105,
                rotation_deg: 0,
                fixture_cover: Some(0),
                pdf_bytes: None,
                search_index: None,
                rendered_page: None,
                rendered_aspect: 1.25,
                page_thumbnails: HashMap::new(),
                page_marks: HashMap::new(),
                canvas_undo: HashMap::new(),
                canvas_redo: HashMap::new(),
                selected_mark: None,
                editing_mark: None,
                dirty: false,
                path: None,
            },
            OpenTab {
                title: "Alpine Atlas.pdf".into(),
                section: "The high country".into(),
                page_index: 2,
                page_count: 8,
                zoom_pct: 100,
                rotation_deg: 0,
                fixture_cover: Some(1),
                pdf_bytes: None,
                search_index: None,
                rendered_page: None,
                rendered_aspect: 1.25,
                page_thumbnails: HashMap::new(),
                page_marks: HashMap::new(),
                canvas_undo: HashMap::new(),
                canvas_redo: HashMap::new(),
                selected_mark: None,
                editing_mark: None,
                dirty: false,
                path: None,
            },
        ];

        let comments = vec![CommentEntry {
            author: "Maya Chen".into(),
            initials: "MC".into(),
            time: "9:41 AM".into(),
            page_num: 1,
            text: "Can we use this ribbon pattern on the chapter dividers too?".into(),
            resolved: false,
        }];

        Self {
            viewport_width: 1280.0,
            viewport_height: 800.0,
            inspector_width: 300.0,
            theme: ThemeMode::Light,
            screen: Screen::Home,
            grid_view: false,
            fixture_mode: true,
            library,
            collections: vec!["Design".into(), "Research".into(), "Business".into()],
            tabs,
            active_tab: 0,
            workspace_mode: WorkspaceMode::Read,
            select_all_pages: false,
            show_comments: false,
            show_left_panel: true,
            workspace_panel: WorkspacePanel::Pages,
            active_tool: 0,
            comments,
            comment_draft: String::new(),
            comment_filter: 0,
            search_query: String::new(),
            search_results: Vec::new(),
            search_error: None,
            search_case_sensitive: false,
            search_whole_word: false,
            search_regex: false,
            reduce_motion: false,
            annotations: AnnotationStore::new(),
            dialog: DialogKind::None,
            pending_close: None,
            status_message: None,
            available_printers: Vec::new(),
            selected_printer_idx: 0,
            print_copies: 1,
            print_landscape: false,
            print_grayscale: false,
            print_current_page_only: false,
            print_paper_size_idx: 0,
            print_duplex_mode_idx: 0,
            print_page_range: String::new(),
            ocr_detection_model: None,
            ocr_recognition_model: None,
            ocr_status: "Models not selected".into(),
            windows_cert_count: 0,
            signature_status: "No signature operation performed".into(),
            windows_cert_details: Vec::new(),
            recovery_snapshot_ids: Vec::new(),
            document_info_index: None,
            security_summary: None,
            user_password: String::new(),
            owner_password: String::new(),
            edit_text_content: text_editor::Content::new(),
            selected_line_content: text_editor::Content::new(),
            selected_line_focused: false,
            edit_find: String::new(),
            edit_replace: String::new(),
            edit_font_family: 0,
            edit_font_size: 12,
            edit_bold: false,
            edit_italic: false,
            edit_underline: false,
            edit_align: 0,
            edit_color_idx: 0,
            page_text_lines: Vec::new(),
            installed_fonts: Vec::new(),
            font_filter: String::new(),
            selected_pc_font: None,
            inline_edit: None,
            panel_transition: motion::Transition::idle(1.0),
            dialog_transition: motion::Transition::idle(0.0),
            theme_transition: motion::Transition::idle(0.0),
            tab_transition: motion::Transition::idle(1.0),
            animation_last_tick: Instant::now(),
            dialog_visual: DialogKind::None,
        }
    }

    /// Apply a named parity screen preset for automated screenshot comparison.
    pub fn apply_parity_screen(&mut self, screen_name: &str, dark: bool) {
        self.theme = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        self.dialog = DialogKind::None;
        match screen_name {
            "home" => {
                self.screen = Screen::Home;
                self.grid_view = false;
            }
            "home_grid" => {
                self.screen = Screen::Home;
                self.grid_view = true;
            }
            "all_tools" => {
                self.screen = Screen::AllTools;
                self.grid_view = false;
            }
            "starred" => {
                self.screen = Screen::Starred;
                self.grid_view = false;
            }
            "about_dlg" => {
                self.screen = Screen::Home;
                self.dialog = DialogKind::About;
            }
            "settings_dlg" => {
                self.screen = Screen::Home;
                self.dialog = DialogKind::Settings;
                self.reduce_motion = true;
            }
            "workspace_read" => {
                self.screen = Screen::Workspace;
                self.workspace_mode = WorkspaceMode::Read;
                self.show_comments = false;
                self.show_left_panel = true;
            }
            "workspace_comments" => {
                self.screen = Screen::Workspace;
                self.workspace_mode = WorkspaceMode::Read;
                self.show_comments = true;
                self.show_left_panel = true;
            }
            "workspace_edit" => {
                self.screen = Screen::Workspace;
                self.workspace_mode = WorkspaceMode::Edit;
                self.show_comments = false;
                self.show_left_panel = true;
            }
            "workspace_annotate" => {
                self.screen = Screen::Workspace;
                self.workspace_mode = WorkspaceMode::Annotate;
                self.show_comments = false;
                self.show_left_panel = true;
            }
            "workspace_organize" => {
                self.screen = Screen::Workspace;
                self.workspace_mode = WorkspaceMode::Organize;
                self.show_comments = false;
                self.show_left_panel = false;
            }
            "workspace_sign" => {
                self.screen = Screen::Workspace;
                self.workspace_mode = WorkspaceMode::FillAndSign;
                self.show_comments = false;
                self.show_left_panel = true;
            }
            _ => {
                self.screen = Screen::Home;
            }
        }
        self.dialog_visual = self.dialog;
        self.dialog_transition = motion::Transition::idle(if self.dialog == DialogKind::None {
            0.0
        } else {
            1.0
        });
    }

    /// Open a real PDF from disk into a workspace tab and render page 0 via `hayro`.
    pub fn open_pdf_path(&mut self, path: PathBuf) -> Result<(), String> {
        let doc = PdfDocument::open_file(&path, None).map_err(|e| e.to_string())?;
        let raw = doc.raw_bytes();
        let page_count = doc.page_count().max(1);
        let title = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Document.pdf")
            .to_string();
        let cancel = AtomicBool::new(false);
        let rendered = PdfRenderer::render_page(Arc::clone(&raw), 0, 1.5, &cancel);
        let (handle, rendered_aspect) = match rendered {
            Ok(page) => {
                let aspect = page.height as f32 / page.width.max(1) as f32;
                (
                    Some(image::Handle::from_rgba(page.width, page.height, page.rgba)),
                    aspect,
                )
            }
            Err(error) => {
                self.status_message = Some(format!("Could not render initial page: {error}"));
                (None, 1.294)
            }
        };

        let mut page_thumbnails = HashMap::new();
        for page_idx in 0..page_count.min(32) {
            if let Some(thumb) = render_page_thumbnail(&raw, page_idx) {
                page_thumbnails.insert(page_idx, thumb);
            }
        }

        let tab = OpenTab {
            title: title.clone(),
            section: "Page 1".into(),
            page_index: 0,
            page_count,
            zoom_pct: 100,
            rotation_deg: 0,
            fixture_cover: None,
            pdf_bytes: Some(raw),
            search_index: None,
            rendered_page: handle,
            rendered_aspect,
            page_thumbnails,
            page_marks: HashMap::new(),
            canvas_undo: HashMap::new(),
            canvas_redo: HashMap::new(),
            selected_mark: None,
            editing_mark: None,
            dirty: false,
            path: Some(path.clone()),
        };
        let size_mb = std::fs::metadata(&path)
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
        self.library.insert(
            0,
            LibraryItem {
                title: title.trim_end_matches(".pdf").to_string(),
                collection: "Recent".into(),
                last_opened: "Just now".into(),
                size_label: size_mb,
                page_label: format!("1 / {page_count}"),
                starred: false,
                fixture_index: None,
                path: Some(path),
            },
        );
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        self.screen = Screen::Workspace;
        self.workspace_mode = WorkspaceMode::Read;
        Ok(())
    }

    /// Replace the tab's PDF bytes and invalidate text extracted from the previous document.
    pub fn set_tab_pdf_bytes(&mut self, tab_index: usize, bytes: Option<Arc<Vec<u8>>>) {
        if let Some(tab) = self.tabs.get_mut(tab_index) {
            tab.pdf_bytes = bytes;
            tab.search_index = None;
            tab.page_thumbnails.clear();
        }
    }

    pub fn re_render_active_page(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if let Some(bytes) = &tab.pdf_bytes {
                let scale = (tab.zoom_pct as f32 / 100.0).clamp(0.25, 3.0) * 1.25;
                let cancel = AtomicBool::new(false);
                if let Ok(page) =
                    PdfRenderer::render_page(Arc::clone(bytes), tab.page_index, scale, &cancel)
                {
                    tab.rendered_aspect = page.height as f32 / page.width.max(1) as f32;
                    tab.rendered_page =
                        Some(image::Handle::from_rgba(page.width, page.height, page.rgba));
                }
                if !tab.page_thumbnails.contains_key(&tab.page_index)
                    && let Some(thumb) = render_page_thumbnail(bytes, tab.page_index)
                {
                    tab.page_thumbnails.insert(tab.page_index, thumb);
                }
            }
            tab.section = format!("Page {}", tab.page_index + 1);
        }
    }

    pub fn view_home_quick_spacing(&self) -> (f32, f32) {
        (15.0, 15.0)
    }

    pub fn run_search(&mut self) {
        self.search_results.clear();
        self.search_error = None;
        if self.search_query.trim().is_empty() {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            if tab.search_index.is_none() {
                let pages = if let Some(bytes) = &tab.pdf_bytes {
                    match PdfDocument::from_bytes((**bytes).clone(), None)
                        .and_then(|document| document.extract_all_text())
                    {
                        Ok(pages) => pages,
                        Err(error) => {
                            self.search_error = Some(error.to_string());
                            return;
                        }
                    }
                } else {
                    vec![
                        format!(
                            "Cover â€” {} A practical guide to using the Forma identity.",
                            tab.title
                        ),
                        "Overview â€” The system starts with a single, expressive shape.".into(),
                        "The identity â€” Keep the wordmark clear of busy imagery.".into(),
                        "Clear space â€” Give the symbol space to breathe.".into(),
                        "Color system â€” Primary crimson #dc1938 / #df1838.".into(),
                        "Typography â€” Segoe UI 14px base scale.".into(),
                        "Applications â€” Print and digital layouts.".into(),
                        "Delivery â€” RustBat sample document.".into(),
                    ]
                };
                tab.search_index = Some(DocumentSearchIndex::from_pages(pages));
            }
        } else {
            return;
        }
        let cancel = AtomicBool::new(false);
        let opts = SearchOptions {
            case_sensitive: self.search_case_sensitive,
            whole_word: self.search_whole_word,
            use_regex: self.search_regex,
            page_range: None,
        };
        let result = self.tabs[self.active_tab]
            .search_index
            .as_ref()
            .expect("search index initialized above")
            .search(&self.search_query, &opts, &cancel);
        match result {
            Ok(hits) => {
                self.search_error = None;
                for p in hits {
                    for m in p.matches {
                        self.search_results.push((p.page_index, m.snippet));
                    }
                }
            }
            Err(error) => self.search_error = Some(error.to_string()),
        }
    }

    #[must_use]
    pub fn palette(&self) -> Palette {
        match self.theme {
            ThemeMode::Light => LIGHT,
            ThemeMode::Dark => DARK,
            ThemeMode::Oled => OLED,
        }
    }

    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.theme == ThemeMode::Dark
    }

    #[must_use]
    pub fn has_active_animation(&self) -> bool {
        self.panel_transition.is_active()
            || self.dialog_transition.is_active()
            || self.theme_transition.is_active()
            || self.tab_transition.is_active()
    }

    /// Advances every UI transition from monotonic wall time. Returns true while frames remain.
    pub fn tick_animations(&mut self, now: Instant) -> bool {
        let dt = now.saturating_duration_since(self.animation_last_tick);
        self.animation_last_tick = now;
        self.panel_transition.advance(dt);
        self.dialog_transition.advance(dt);
        self.theme_transition.advance(dt);
        self.tab_transition.advance(dt);
        if !self.dialog_transition.is_active() && self.dialog_transition.to == 0.0 {
            self.dialog_visual = DialogKind::None;
        }
        self.has_active_animation()
    }

    pub fn update(&mut self, msg: Message) {
        match msg {
            Message::WindowResized(width, height) => {
                self.viewport_width = width.max(320.0);
                self.viewport_height = height.max(240.0);
            }
            Message::ResizeInspector(dx) => {
                let max_w = (self.viewport_width * 0.48).clamp(260.0, 560.0);
                self.inspector_width = (self.inspector_width - dx).clamp(240.0, max_w);
            }
            Message::Navigate(s) => self.screen = s,
            Message::ToggleTheme => {
                let target = if self.theme_transition.to < 0.5 {
                    1.0
                } else {
                    0.0
                };
                self.theme_transition = motion::Transition::start(
                    self.theme_transition.value(),
                    target,
                    motion::THEME_SWITCH,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
                self.theme = if self.fixture_mode {
                    if self.is_dark() {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    }
                } else {
                    match self.theme {
                        ThemeMode::Light => ThemeMode::Dark,
                        ThemeMode::Dark => ThemeMode::Oled,
                        ThemeMode::Oled => ThemeMode::Light,
                    }
                };
            }
            Message::ToggleGridView(g) => self.grid_view = g,
            Message::ToggleStar(idx) => {
                if let Some(item) = self.library.get_mut(idx) {
                    item.starred = !item.starred;
                    self.status_message = Some(
                        if item.starred {
                            "Added to Starred"
                        } else {
                            "Removed from Starred"
                        }
                        .into(),
                    );
                }
            }
            Message::OpenDocument(idx) => {
                if self.fixture_mode && idx < self.tabs.len() {
                    self.active_tab = idx;
                    self.screen = Screen::Workspace;
                } else if let Some(item) = self.library.get(idx).cloned() {
                    if let Some(path) = item.path {
                        let _ = self.open_pdf_path(path);
                    } else if self.fixture_mode {
                        self.screen = Screen::Workspace;
                    }
                }
            }
            Message::CloseTab(idx) => {
                if !self.fixture_mode && self.tabs.get(idx).is_some_and(|tab| tab.dirty) {
                    self.pending_close = Some(PendingClose::Tab(idx));
                    self.dialog = DialogKind::UnsavedChanges;
                    self.dialog_visual = DialogKind::UnsavedChanges;
                    self.dialog_transition = motion::Transition::start(
                        self.dialog_transition.value(),
                        1.0,
                        motion::PANEL_SLIDE,
                        self.reduce_motion,
                    );
                    self.animation_last_tick = Instant::now();
                } else if idx < self.tabs.len() {
                    self.tabs.remove(idx);
                    if self.tabs.is_empty() {
                        self.screen = Screen::Home;
                    } else {
                        self.active_tab = self.active_tab.min(self.tabs.len() - 1);
                    }
                }
            }
            Message::CancelPendingClose => {
                self.pending_close = None;
                self.dialog = DialogKind::None;
                self.dialog_transition = motion::Transition::start(
                    self.dialog_transition.value(),
                    0.0,
                    motion::PANEL_SLIDE,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
                if !self.dialog_transition.is_active() {
                    self.dialog_visual = DialogKind::None;
                }
            }
            Message::DiscardAndClosePending => {
                if let Some(PendingClose::Tab(idx)) = self.pending_close.take()
                    && idx < self.tabs.len()
                {
                    self.tabs.remove(idx);
                    if self.tabs.is_empty() {
                        self.screen = Screen::Home;
                    } else {
                        self.active_tab = self.active_tab.min(self.tabs.len() - 1);
                    }
                }
                self.dialog = DialogKind::None;
                self.dialog_transition = motion::Transition::idle(0.0);
                self.dialog_visual = DialogKind::None;
            }
            Message::SaveAndClosePending => {
                self.pending_close = None;
                self.dialog = DialogKind::None;
                self.dialog_transition = motion::Transition::idle(0.0);
                self.dialog_visual = DialogKind::None;
            }
            Message::SelectTab(idx) => {
                if idx < self.tabs.len() {
                    self.tab_transition = motion::Transition::idle(0.0);
                    self.active_tab = idx;
                    self.tab_transition =
                        motion::Transition::start(0.0, 1.0, motion::TAB_IN, self.reduce_motion);
                    self.animation_last_tick = Instant::now();
                }
            }
            Message::SetWorkspaceMode(m) => {
                let panel_target = if m == WorkspaceMode::Organize {
                    0.0
                } else if m == WorkspaceMode::Read {
                    1.0
                } else {
                    if self.show_left_panel { 1.0 } else { 0.0 }
                };
                self.panel_transition = motion::Transition::start(
                    self.panel_transition.value(),
                    panel_target,
                    motion::PANEL_SLIDE,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
                self.workspace_mode = m;
                self.select_all_pages = false;
                if m == WorkspaceMode::Organize {
                    self.show_left_panel = false;
                    self.show_comments = false;
                } else if m == WorkspaceMode::Read {
                    self.show_left_panel = true;
                }
            }
            Message::ToggleComments => {
                self.show_comments = !self.show_comments;
                self.panel_transition = motion::Transition::start(
                    self.panel_transition.value(),
                    if self.show_comments { 1.0 } else { 0.0 },
                    motion::PANEL_SLIDE,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
            }
            Message::ToggleLeftPanel => {
                self.show_left_panel = !self.show_left_panel;
                self.panel_transition = motion::Transition::start(
                    self.panel_transition.value(),
                    if self.show_left_panel { 1.0 } else { 0.0 },
                    motion::PANEL_SLIDE,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
            }
            Message::ShowWorkspacePanel(panel) => {
                self.workspace_panel = panel;
                self.show_left_panel = true;
                self.show_comments = false;
            }
            Message::ToggleSelectAllPages => {
                self.select_all_pages = !self.select_all_pages;
            }
            Message::PrevPage => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab)
                    && tab.page_index > 0
                {
                    tab.page_index -= 1;
                    self.re_render_active_page();
                }
            }
            Message::NextPage => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab)
                    && tab.page_index + 1 < tab.page_count
                {
                    tab.page_index += 1;
                    self.re_render_active_page();
                }
            }
            Message::ZoomIn => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.zoom_pct = (tab.zoom_pct + 10).min(300);
                    self.re_render_active_page();
                }
            }
            Message::ZoomOut => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.zoom_pct = tab.zoom_pct.saturating_sub(10).max(25);
                    self.re_render_active_page();
                }
            }
            Message::FitPage => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.zoom_pct = 100;
                    self.re_render_active_page();
                }
            }
            Message::RotatePage => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.rotation_deg = (tab.rotation_deg + 90) % 360;
                }
            }
            Message::EditTextAction(action) => {
                self.edit_text_content.perform(action);
            }
            Message::EditFindChanged(s) => {
                self.edit_find = s;
            }
            Message::EditReplaceChanged(s) => {
                self.edit_replace = s;
            }
            Message::EditSetFontFamily(family) => {
                self.edit_font_family = family.min(2);
                self.selected_pc_font = None;
                if let Some(inline) = &mut self.inline_edit {
                    inline.font_family_name = None;
                }
            }
            Message::EditFontFilterChanged(s) => {
                self.font_filter = s;
            }
            Message::EditSelectPcFont(font) => {
                self.selected_pc_font = font.clone();
                if let Some(inline) = &mut self.inline_edit {
                    inline.font_family_name = font;
                }
            }
            Message::EditInlineTextChanged(s) => {
                self.selected_line_focused = true;
                self.selected_line_content = text_editor::Content::with_text(&s);
                if let Some(inline) = &mut self.inline_edit {
                    inline.text = s;
                }
            }
            Message::SelectedLineEditorAction(action) => {
                self.selected_line_focused = true;
                self.selected_line_content.perform(action);
                if let Some(inline) = &mut self.inline_edit {
                    let t = self.selected_line_content.text();
                    inline.text = t.trim_end_matches('\n').to_string();
                }
            }
            Message::EditFontSizeDec => {
                self.edit_font_size = self.edit_font_size.saturating_sub(1).max(8);
                if let Some(inline) = &mut self.inline_edit {
                    inline.font_size = f32::from(self.edit_font_size);
                }
            }
            Message::EditFontSizeInc => {
                self.edit_font_size = self.edit_font_size.saturating_add(1).min(72);
                if let Some(inline) = &mut self.inline_edit {
                    inline.font_size = f32::from(self.edit_font_size);
                }
            }
            Message::EditToggleBold => {
                self.edit_bold = !self.edit_bold;
                if let Some(inline) = &mut self.inline_edit {
                    inline.bold = self.edit_bold;
                }
            }
            Message::EditToggleItalic => {
                self.edit_italic = !self.edit_italic;
                if let Some(inline) = &mut self.inline_edit {
                    inline.italic = self.edit_italic;
                }
            }
            Message::EditToggleUnderline => {
                self.edit_underline = !self.edit_underline;
                if let Some(inline) = &mut self.inline_edit {
                    inline.underline = self.edit_underline;
                }
            }
            Message::EditSetAlign(align) => {
                self.edit_align = align.min(2);
            }
            Message::EditSetColor(idx) => {
                self.edit_color_idx = idx.min(5);
                if let Some(inline) = &mut self.inline_edit {
                    inline.rgb = Self::edit_color_rgb(self.edit_color_idx);
                }
            }
            Message::CyclePrinter => {
                if !self.available_printers.is_empty() {
                    self.selected_printer_idx =
                        (self.selected_printer_idx + 1) % self.available_printers.len();
                }
            }
            Message::PrintCopiesDec => {
                self.print_copies = self.print_copies.saturating_sub(1).max(1);
            }
            Message::PrintCopiesInc => {
                self.print_copies = self.print_copies.saturating_add(1);
            }
            Message::TogglePrintLandscape => self.print_landscape = !self.print_landscape,
            Message::TogglePrintGrayscale => self.print_grayscale = !self.print_grayscale,
            Message::TogglePrintCurrentPage => {
                self.print_current_page_only = !self.print_current_page_only;
            }
            Message::CyclePrintPaperSize => {
                self.print_paper_size_idx = (self.print_paper_size_idx + 1) % 4;
            }
            Message::CyclePrintDuplexMode => {
                self.print_duplex_mode_idx = (self.print_duplex_mode_idx + 1) % 3;
            }
            Message::PrintPageRangeChanged(s) => {
                self.print_page_range = s;
            }
            Message::OpenDialog(d) => {
                self.dialog = d;
                self.dialog_visual = d;
                self.dialog_transition = motion::Transition::start(
                    self.dialog_transition.value(),
                    1.0,
                    motion::PANEL_SLIDE,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
            }
            Message::ShowDocumentInfo(idx) => {
                self.document_info_index = Some(idx);
                self.dialog = DialogKind::DocumentInfo;
                self.dialog_visual = DialogKind::DocumentInfo;
                self.dialog_transition = motion::Transition::start(
                    self.dialog_transition.value(),
                    1.0,
                    motion::PANEL_SLIDE,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
            }
            Message::CloseDialog => {
                self.dialog = DialogKind::None;
                self.dialog_transition = motion::Transition::start(
                    self.dialog_transition.value(),
                    0.0,
                    motion::PANEL_SLIDE,
                    self.reduce_motion,
                );
                self.animation_last_tick = Instant::now();
                if !self.dialog_transition.is_active() {
                    self.dialog_visual = DialogKind::None;
                }
            }
            Message::SelectTool(i) => {
                self.active_tool = i;
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    if !matches!(i, 0 | 7 | 8) {
                        tab.editing_mark = None;
                    }
                    if i == 9 {
                        tab.selected_mark = None;
                    }
                }
                if i != 0 && self.workspace_mode == WorkspaceMode::Read {
                    self.status_message = Some(
                        "Read-only mode — switch to Annotate or Edit to use drawing tools".into(),
                    );
                }
            }
            Message::CanvasAction(action) => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    let page = tab.page_index;
                    match action {
                        canvas_overlay::CanvasAction::AddMark(mark) => {
                            let is_text = matches!(
                                mark.tool,
                                canvas_overlay::Tool::TextBox | canvas_overlay::Tool::Note
                            );
                            let marks = tab.page_marks.entry(page).or_default();
                            let undo = tab.canvas_undo.entry(page).or_default();
                            if undo.len() == 100 {
                                undo.remove(0);
                            }
                            undo.push(marks.clone());
                            tab.canvas_redo.entry(page).or_default().clear();
                            marks.push(mark);
                            let idx = marks.len() - 1;
                            tab.selected_mark = Some(idx);
                            tab.editing_mark = if is_text { Some(idx) } else { None };
                            tab.dirty = true;
                        }
                        canvas_overlay::CanvasAction::UpdateEditingText(edit) => {
                            if let Some(idx) = tab.editing_mark
                                && let Some(marks) = tab.page_marks.get_mut(&page)
                                && let Some(mark) = marks.get_mut(idx)
                            {
                                match edit {
                                    canvas_overlay::CanvasTextEdit::Char(ch) => {
                                        mark.text.push(ch);
                                        tab.dirty = true;
                                    }
                                    canvas_overlay::CanvasTextEdit::Backspace => {
                                        if mark.text.pop().is_some() {
                                            tab.dirty = true;
                                        }
                                    }
                                    canvas_overlay::CanvasTextEdit::Newline => {
                                        mark.text.push('\n');
                                        tab.dirty = true;
                                    }
                                    canvas_overlay::CanvasTextEdit::Finish => {
                                        tab.editing_mark = None;
                                    }
                                }
                            }
                        }
                        canvas_overlay::CanvasAction::EraseAt(point) => {
                            if let Some(marks) = tab.page_marks.get_mut(&page)
                                && let Some(i) = marks
                                    .iter()
                                    .enumerate()
                                    .rev()
                                    .find(|(_, m)| canvas_overlay::mark_hits_point(m, point, 18.0))
                                    .map(|(i, _)| i)
                            {
                                let undo = tab.canvas_undo.entry(page).or_default();
                                if undo.len() == 100 {
                                    undo.remove(0);
                                }
                                undo.push(marks.clone());
                                tab.canvas_redo.entry(page).or_default().clear();
                                marks.remove(i);
                                tab.dirty = true;
                                if tab.editing_mark == Some(i) {
                                    tab.editing_mark = None;
                                }
                                if tab.selected_mark == Some(i) {
                                    tab.selected_mark = None;
                                }
                            }
                        }
                        canvas_overlay::CanvasAction::SelectAt(point) => {
                            let hit = tab.page_marks.get(&page).and_then(|marks| {
                                marks
                                    .iter()
                                    .enumerate()
                                    .rev()
                                    .find(|(_, m)| canvas_overlay::mark_hits_point(m, point, 10.0))
                                    .map(|(i, m)| {
                                        (
                                            i,
                                            matches!(
                                                m.tool,
                                                canvas_overlay::Tool::TextBox
                                                    | canvas_overlay::Tool::Note
                                            ),
                                        )
                                    })
                            });
                            tab.selected_mark = hit.map(|(i, _)| i);
                            tab.editing_mark = hit.and_then(|(i, is_text)| is_text.then_some(i));
                        }
                        canvas_overlay::CanvasAction::ActivateOrCreateNote(point) => {
                            let existing = tab.page_marks.get(&page).and_then(|marks| {
                                marks
                                    .iter()
                                    .enumerate()
                                    .rev()
                                    .find(|(_, m)| {
                                        m.tool == canvas_overlay::Tool::Note
                                            && canvas_overlay::mark_hits_point(m, point, 4.0)
                                    })
                                    .map(|(i, _)| i)
                            });
                            if let Some(i) = existing {
                                tab.selected_mark = Some(i);
                                tab.editing_mark = Some(i);
                            } else {
                                let marks = tab.page_marks.entry(page).or_default();
                                let undo = tab.canvas_undo.entry(page).or_default();
                                if undo.len() == 100 {
                                    undo.remove(0);
                                }
                                undo.push(marks.clone());
                                tab.canvas_redo.entry(page).or_default().clear();
                                marks.push(canvas_overlay::Mark {
                                    tool: canvas_overlay::Tool::Note,
                                    points: vec![
                                        point,
                                        iced::Point::new(point.x + 170.0, point.y + 100.0),
                                    ],
                                    text: String::new(),
                                });
                                let idx = marks.len() - 1;
                                tab.selected_mark = Some(idx);
                                tab.editing_mark = Some(idx);
                                tab.dirty = true;
                            }
                        }
                        canvas_overlay::CanvasAction::ActivateTextBox(idx) => {
                            tab.selected_mark = Some(idx);
                            tab.editing_mark = Some(idx);
                        }
                        canvas_overlay::CanvasAction::ResizeMark {
                            index,
                            bottom_right,
                        } => {
                            if let Some(marks) = tab.page_marks.get_mut(&page)
                                && let Some(mark) = marks.get_mut(index)
                                && let Some(a) = mark.points.first().copied()
                            {
                                let b = mark.points.get(1).copied().unwrap_or(a);
                                let tl = iced::Point::new(a.x.min(b.x), a.y.min(b.y));
                                let (min_w, min_h) = match mark.tool {
                                    canvas_overlay::Tool::TextBox => (100.0, 36.0),
                                    canvas_overlay::Tool::Note => (120.0, 70.0),
                                    _ => (16.0, 16.0),
                                };
                                let br = iced::Point::new(
                                    (tl.x + min_w).max(bottom_right.x),
                                    (tl.y + min_h).max(bottom_right.y),
                                );
                                mark.points = vec![tl, br];
                                tab.dirty = true;
                            }
                        }
                        canvas_overlay::CanvasAction::MoveMark { index, delta } => {
                            if let Some(marks) = tab.page_marks.get_mut(&page)
                                && let Some(mark) = marks.get_mut(index)
                            {
                                for pt in &mut mark.points {
                                    pt.x += delta.x;
                                    pt.y += delta.y;
                                }
                                tab.dirty = true;
                            }
                        }
                        canvas_overlay::CanvasAction::SelectTextLine(line_idx) => {
                            self.selected_line_focused = false;
                            if let Some(line) = self.page_text_lines.get(line_idx).cloned() {
                                self.edit_font_size =
                                    line.font_size_pt.round().clamp(8.0, 72.0) as u16;
                                self.edit_bold = line.bold;
                                self.edit_italic = line.italic;
                                self.edit_color_idx = Self::closest_color_swatch(line.rgb);
                                let (fallback_idx, matched_pc) = Self::match_installed_font(
                                    &self.installed_fonts,
                                    &line.font_family,
                                );
                                self.edit_font_family = fallback_idx;
                                self.selected_pc_font = matched_pc.clone();
                                self.selected_line_content =
                                    text_editor::Content::with_text(&line.text);
                                self.inline_edit = Some(canvas_overlay::InlineEditState {
                                    norm_rect: line.norm_rect,
                                    text: line.text.clone(),
                                    font_size: line.font_size_pt.clamp(8.0, 72.0),
                                    rgb: line.rgb,
                                    bold: line.bold,
                                    italic: line.italic,
                                    underline: self.edit_underline,
                                    font_family_name: matched_pc,
                                    op_indices: line.op_indices,
                                    origin_pdf: line.origin_pdf,
                                    width_pt: line.width_pt,
                                });
                            }
                        }
                        canvas_overlay::CanvasAction::SelectTextLines(indices) => {
                            self.selected_line_focused = false;
                            let selected: Vec<canvas_overlay::ClickableTextLine> = indices
                                .into_iter()
                                .filter_map(|i| self.page_text_lines.get(i).cloned())
                                .collect();
                            if let Some(first) = selected.first() {
                                let mut joined = String::new();
                                for (i, line) in selected.iter().enumerate() {
                                    if i > 0 {
                                        let prev = &selected[i - 1];
                                        let vgap = (prev.origin_pdf[1] - line.origin_pdf[1]).abs();
                                        if vgap > prev.font_size_pt.max(line.font_size_pt) * 1.9 {
                                            joined.push('\n');
                                        } else {
                                            joined.push(' ');
                                        }
                                    }
                                    joined.push_str(&line.text);
                                }
                                let min_x1 = selected
                                    .iter()
                                    .map(|l| l.norm_rect[0])
                                    .fold(f32::INFINITY, f32::min);
                                let min_y1 = selected
                                    .iter()
                                    .map(|l| l.norm_rect[1])
                                    .fold(f32::INFINITY, f32::min);
                                let max_x2 = selected
                                    .iter()
                                    .map(|l| l.norm_rect[2])
                                    .fold(f32::NEG_INFINITY, f32::max);
                                let max_y2 = selected
                                    .iter()
                                    .map(|l| l.norm_rect[3])
                                    .fold(f32::NEG_INFINITY, f32::max);
                                let min_x_pdf = selected
                                    .iter()
                                    .map(|l| l.origin_pdf[0])
                                    .fold(f32::INFINITY, f32::min);
                                let max_w_pt =
                                    selected.iter().map(|l| l.width_pt).fold(72.0f32, f32::max);
                                let mut all_ops = Vec::new();
                                for l in &selected {
                                    all_ops.extend_from_slice(&l.op_indices);
                                }
                                self.edit_font_size =
                                    first.font_size_pt.round().clamp(8.0, 72.0) as u16;
                                self.edit_bold = first.bold;
                                self.edit_italic = first.italic;
                                self.edit_color_idx = Self::closest_color_swatch(first.rgb);
                                let (fallback_idx, matched_pc) = Self::match_installed_font(
                                    &self.installed_fonts,
                                    &first.font_family,
                                );
                                self.edit_font_family = fallback_idx;
                                self.selected_pc_font = matched_pc.clone();
                                self.selected_line_content =
                                    text_editor::Content::with_text(&joined);
                                self.inline_edit = Some(canvas_overlay::InlineEditState {
                                    norm_rect: [min_x1, min_y1, max_x2, max_y2],
                                    text: joined,
                                    font_size: first.font_size_pt.clamp(8.0, 72.0),
                                    rgb: first.rgb,
                                    bold: first.bold,
                                    italic: first.italic,
                                    underline: self.edit_underline,
                                    font_family_name: matched_pc,
                                    op_indices: all_ops,
                                    origin_pdf: [min_x_pdf, first.origin_pdf[1]],
                                    width_pt: max_w_pt,
                                });
                            }
                        }
                        canvas_overlay::CanvasAction::StartInlineSelect(norm_rect) => {
                            self.selected_line_focused = false;
                            self.selected_line_content = text_editor::Content::new();
                            self.inline_edit = Some(canvas_overlay::InlineEditState {
                                norm_rect,
                                text: String::new(),
                                font_size: f32::from(self.edit_font_size.clamp(8, 72)),
                                rgb: Self::edit_color_rgb(self.edit_color_idx),
                                bold: self.edit_bold,
                                italic: self.edit_italic,
                                underline: self.edit_underline,
                                font_family_name: self.selected_pc_font.clone(),
                                op_indices: Vec::new(),
                                origin_pdf: [0.0, 0.0],
                                width_pt: 0.0,
                            });
                        }
                        canvas_overlay::CanvasAction::InlineTextEdit(edit) => {
                            if let Some(inline) = &mut self.inline_edit {
                                match edit {
                                    canvas_overlay::CanvasTextEdit::Char(ch) => {
                                        inline.text.push(ch);
                                    }
                                    canvas_overlay::CanvasTextEdit::Backspace => {
                                        inline.text.pop();
                                    }
                                    canvas_overlay::CanvasTextEdit::Newline => {
                                        inline.text.push('\n');
                                    }
                                    canvas_overlay::CanvasTextEdit::Finish => {}
                                }
                                self.selected_line_content =
                                    text_editor::Content::with_text(&inline.text);
                            }
                        }
                        canvas_overlay::CanvasAction::FocusInlineCanvas => {
                            self.selected_line_focused = false;
                        }
                        canvas_overlay::CanvasAction::CommitInlineEdit => {
                            self.selected_line_focused = false;
                        }
                        canvas_overlay::CanvasAction::CancelInlineEdit => {
                            self.selected_line_focused = false;
                            self.inline_edit = None;
                        }
                        canvas_overlay::CanvasAction::ClearEditing => {
                            tab.editing_mark = None;
                        }
                    }
                }
            }
            Message::CommentDraftChanged(s) => self.comment_draft = s,
            Message::PostComment => {
                let txt = self.comment_draft.trim().to_string();
                if !txt.is_empty() {
                    let page_num = self
                        .tabs
                        .get(self.active_tab)
                        .map_or(1, |t| t.page_index + 1);
                    self.comments.push(CommentEntry {
                        author: "You".into(),
                        initials: "Y".into(),
                        time: "Just now".into(),
                        page_num,
                        text: txt.clone(),
                        resolved: false,
                    });
                    self.annotations.add(Annotation {
                        id: format!("c-{}", self.comments.len()),
                        page_index: page_num.saturating_sub(1),
                        kind: AnnotationKind::Text,
                        rect: [72.0, 700.0, 96.0, 724.0],
                        color_rgb: [0.87, 0.09, 0.22],
                        opacity: 1.0,
                        stroke_width: 2.0,
                        author: "You".into(),
                        contents: txt,
                        resolved: false,
                        replies: Vec::new(),
                    });
                    self.comment_draft.clear();
                }
            }
            Message::ToggleResolveComment(idx) => {
                if let Some(cm) = self.comments.get_mut(idx) {
                    cm.resolved = !cm.resolved;
                }
            }
            Message::SearchQueryChanged(q) => {
                self.search_query = q;
                self.run_search();
            }
            Message::ProtectUserPasswordChanged(password) => self.user_password = password,
            Message::ProtectOwnerPasswordChanged(password) => self.owner_password = password,
            Message::EncryptActivePdf | Message::DecryptActivePdf => {}
            Message::ToggleSearchCase => {
                self.search_case_sensitive = !self.search_case_sensitive;
                self.run_search();
            }
            Message::ToggleSearchWholeWord => {
                self.search_whole_word = !self.search_whole_word;
                self.run_search();
            }
            Message::ToggleSearchRegex => {
                self.search_regex = !self.search_regex;
                self.run_search();
            }
            Message::JumpToPage(idx) => {
                if let Some(tab) = self.tabs.get_mut(self.active_tab)
                    && idx < tab.page_count
                {
                    tab.page_index = idx;
                    self.re_render_active_page();
                }
                self.screen = Screen::Workspace;
                if self.dialog == DialogKind::FindInDoc {
                    self.dialog = DialogKind::None;
                    self.dialog_transition = motion::Transition::start(
                        self.dialog_transition.value(),
                        0.0,
                        motion::PANEL_SLIDE,
                        self.reduce_motion,
                    );
                    self.animation_last_tick = Instant::now();
                    if !self.dialog_transition.is_active() {
                        self.dialog_visual = DialogKind::None;
                    }
                }
            }
            Message::ToggleReduceMotion => {
                self.reduce_motion = !self.reduce_motion;
                if self.reduce_motion {
                    self.panel_transition =
                        motion::Transition::idle(if self.show_left_panel { 1.0 } else { 0.0 });
                    self.dialog_transition =
                        motion::Transition::idle(if self.dialog != DialogKind::None {
                            1.0
                        } else {
                            0.0
                        });
                    self.theme_transition = motion::Transition::idle(self.theme_transition.to);
                    self.tab_transition = motion::Transition::idle(1.0);
                    if self.dialog == DialogKind::None {
                        self.dialog_visual = DialogKind::None;
                    }
                }
            }
            Message::UndoAnnotation => {
                self.annotations.undo();
            }
            Message::RedoAnnotation => {
                self.annotations.redo();
            }
            Message::OpenFileDialog
            | Message::CreateBlankPdf
            | Message::SaveDocument
            | Message::SaveDocumentAs
            | Message::SaveSymbolSvg
            | Message::SaveWordmarkSvg
            | Message::PrintDocument
            | Message::ExecuteNativePrint
            | Message::PickOcrDetectionModel
            | Message::PickOcrRecognitionModel
            | Message::RunOcrCurrentPage
            | Message::SignPdfWithKeyAndCert
            | Message::VerifyActivePdfSignature
            | Message::MovePageLeft
            | Message::MovePageRight
            | Message::DeleteCurrentPage
            | Message::DuplicateCurrentPage
            | Message::RotateCurrentPage
            | Message::UndoEdit
            | Message::RedoEdit
            | Message::InsertTextBox
            | Message::LoadPageTextToEditor
            | Message::ApplyPageTextEdit
            | Message::ReplacePageTextEdit
            | Message::CommitInlineEdit
            | Message::CancelInlineEdit
            | Message::AddWatermark
            | Message::AddPageNumbers
            | Message::MergePdfs
            | Message::SplitCurrentPdf
            | Message::CompressCurrentPdf
            | Message::ComparePdfs
            | Message::ScrubMetadata
            | Message::ExportCurrentPng
            | Message::ExportDocx
            | Message::ExportHtml
            | Message::ExportMarkdown
            | Message::ExportXlsx
            | Message::ExportPptx
            | Message::ExportSvg
            | Message::SanitizeDocument
            | Message::RestoreRecoverySnapshot(_)
            | Message::DiscardRecoverySnapshot(_)
            | Message::FlattenFormFields
            | Message::ValidateRequiredFields
            | Message::ResetFormFields
            | Message::RedactText(_)
            | Message::ImportDocxToPdf
            | Message::RunBatchOperation
            | Message::Noop => {}
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let p = self.palette();
        responsive(move |_size| {
            let body: Element<'_, Message> = if self.screen == Screen::Workspace {
                self.view_workspace(p, self.viewport_width, self.viewport_height)
            } else {
                self.view_home(p, self.viewport_width, self.viewport_height)
            };

            let body: Element<'_, Message> = if self.fixture_mode {
                body
            } else {
                // Keep `body` in a constant Stack slot so showing/hiding the bottom-right
                // toast pill never shifts layout or resets child canvas/scroll state.
                let toast: Element<'_, Message> =
                    if let Some(message) = self.status_message.as_deref() {
                        let bottom_pad = if self.screen == Screen::Workspace {
                            48.0
                        } else {
                            20.0
                        };
                        container(
                            container(
                                text(message)
                                    .size(12.5)
                                    .color(c(p.ink))
                                    .wrapping(text::Wrapping::Word),
                            )
                            .max_width(280.0)
                            .padding([9, 14])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(c(p.panel))),
                                border: Border {
                                    color: c(p.accent),
                                    width: 1.0,
                                    radius: Radius::from(10.0),
                                },
                                ..container::Style::default()
                            }),
                        )
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Horizontal::Right)
                        .align_y(Vertical::Bottom)
                        .padding(Padding {
                            top: 0.0,
                            right: 20.0,
                            bottom: bottom_pad,
                            left: 20.0,
                        })
                        .into()
                    } else {
                        Space::new().width(0).height(0).into()
                    };
                Stack::new()
                    .push(body)
                    .push(toast)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            };

            if self.dialog != DialogKind::None || self.dialog_transition.value() > 0.001 {
                Stack::new()
                    .push(body)
                    .push(self.view_dialog(p, self.viewport_width, self.viewport_height))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else {
                body
            }
        })
        .into()
    }

    fn view_home(
        &self,
        p: Palette,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Element<'_, Message> {
        let sidebar_width = if viewport_width >= 1000.0 {
            (viewport_width * 0.17).clamp(layout::SIDEBAR_MIN, layout::SIDEBAR_MAX)
        } else if viewport_width >= 760.0 {
            184.0
        } else {
            60.0
        };
        let sidebar = self.view_sidebar(p, sidebar_width);
        let searchbar = self.view_searchbar(p, (viewport_width - sidebar_width).max(320.0));
        let content = scrollable(self.view_home_content(p, viewport_width, viewport_height))
            .width(Length::Fill)
            .height(Length::Fill);

        let right = Column::new()
            .push(searchbar)
            .push(content)
            .width(Length::Fill)
            .height(Length::Fill);

        // NOTE: Home screen intentionally has NO footer (matches RustBat-Studio-06.html).
        container(
            Row::new()
                .push(sidebar)
                .push(right)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| panel_style(p.panel))
        .into()
    }

    fn view_sidebar(&self, p: Palette, sidebar_width: f32) -> Element<'_, Message> {
        let brand = button(
            svg(cached_wordmark_handle(self.is_dark()))
                .width(Length::Fixed(if sidebar_width <= 60.0 {
                    40.0
                } else {
                    144.0
                }))
                .height(Length::Fixed(34.0)),
        )
        .padding(pad(0.0, 0.0, 0.0, 10.0))
        .style(move |_, _| transparent_btn_style(p.ink))
        .on_press(Message::OpenDialog(DialogKind::About));

        let compact = sidebar_width <= 60.0;
        let nav_item = |icon: &'static str, label: &'static str, target: Screen| {
            let active = self.screen == target;
            let ic_col = if active { p.accent } else { p.secondary };
            let txt_col = if active { p.accent } else { p.secondary };
            let weight = if active {
                Weight::Semibold
            } else {
                Weight::Medium
            };
            button(
                container(
                    Row::new()
                        .spacing(if compact { 0 } else { 13 })
                        .align_y(Vertical::Center)
                        .push(svg_icon(icon, ic_col, 18.0, false))
                        .push(
                            text(if compact { "" } else { label })
                                .size(14)
                                .font(ui_font(weight))
                                .color(c(txt_col)),
                        ),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(if compact {
                    Horizontal::Center
                } else {
                    Horizontal::Left
                })
                .align_y(Vertical::Center),
            )
            .width(Length::Fill)
            .height(Length::Fixed(40.0))
            .padding([0, if compact { 0 } else { 15 }])
            .style(move |_, status| {
                let bg = if active {
                    Some(Background::Color(c(p.tint)))
                } else if matches!(status, button::Status::Hovered) {
                    Some(Background::Color(c(p.hover)))
                } else {
                    None
                };
                button::Style {
                    background: bg,
                    text_color: c(txt_col),
                    border: Border {
                        radius: Radius::from(9.0),
                        ..Border::default()
                    },
                    ..button::Style::default()
                }
            })
            .on_press(Message::Navigate(target))
        };

        let mut col = Column::new()
            .spacing(4)
            .push(brand)
            .push(Space::new().height(33))
            .push(nav_item("home", "Home", Screen::Home))
            .push(nav_item("grid", "All tools", Screen::AllTools))
            .push(nav_item("clock", "Recent", Screen::Recent))
            .push(nav_item("star", "Starred", Screen::Starred))
            .push(Space::new().height(16))
            .push(h_divider(p))
            .push(container(
                Row::new()
                    .padding(pad(16.0, 14.0, 21.0, 14.0))
                    .align_y(Vertical::Center)
                    .push(
                        text(if compact { "" } else { "COLLECTIONS" })
                            .size(11)
                            .font(ui_font(Weight::Semibold))
                            .color(c(p.secondary)),
                    )
                    .push(Space::new().width(Length::Fill))
                    .push(svg_icon(
                        "plus",
                        p.secondary,
                        if compact { 0.0 } else { 15.0 },
                        false,
                    )),
            ));

        for (i, group) in self.collections.iter().enumerate() {
            if compact {
                continue;
            }
            let dot_color = COLLECTION_COLORS[i % COLLECTION_COLORS.len()];
            let active = self.screen == Screen::Collection(i);
            col =
                col.push(
                    button(
                        container(
                            Row::new()
                                .spacing(if compact { 0 } else { 13 })
                                .align_y(Vertical::Center)
                                .push(container(Space::new().width(10).height(10)).style(
                                    move |_| container::Style {
                                        background: Some(Background::Color(c(dot_color))),
                                        border: Border {
                                            radius: Radius::from(3.0),
                                            ..Border::default()
                                        },
                                        ..container::Style::default()
                                    },
                                ))
                                .push(
                                    text(if compact { "" } else { group.as_str() })
                                        .size(14)
                                        .font(ui_font(if active {
                                            Weight::Semibold
                                        } else {
                                            Weight::Medium
                                        }))
                                        .color(c(if active { p.accent } else { p.secondary })),
                                ),
                        )
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_y(Vertical::Center),
                    )
                    .width(Length::Fill)
                    .height(Length::Fixed(40.0))
                    .padding([0, if compact { 0 } else { 15 }])
                    .style(move |_, status| {
                        let bg = if active {
                            Some(Background::Color(c(p.tint)))
                        } else if matches!(status, button::Status::Hovered) {
                            Some(Background::Color(c(p.hover)))
                        } else {
                            None
                        };
                        button::Style {
                            background: bg,
                            text_color: c(p.secondary),
                            border: Border {
                                radius: Radius::from(9.0),
                                ..Border::default()
                            },
                            ..button::Style::default()
                        }
                    })
                    .on_press(Message::Navigate(Screen::Collection(i))),
                );
        }

        col = col
            .push(Space::new().height(Length::Fill))
            .push(nav_item("folder", "On this device", Screen::Recent))
            .push(Space::new().height(6))
            .push(h_divider(p))
            .push(Space::new().height(4))
            .push(
                button(
                    container(
                        Row::new()
                            .spacing(if compact { 0 } else { 13 })
                            .align_y(Vertical::Center)
                            .push(svg_icon("settings", p.secondary, 18.0, false))
                            .push(
                                text(if compact { "" } else { "Settings" })
                                    .size(14)
                                    .font(ui_font(Weight::Medium))
                                    .color(c(p.secondary)),
                            ),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Vertical::Center),
                )
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .padding([0, 15])
                .style(move |_, _| transparent_btn_style(p.secondary))
                .on_press(Message::OpenDialog(DialogKind::Settings)),
            )
            .push(
                button(
                    container(
                        Row::new()
                            .spacing(if compact { 0 } else { 13 })
                            .align_y(Vertical::Center)
                            .push(svg_icon("help", p.secondary, 18.0, false))
                            .push(
                                text(if compact { "" } else { "Help" })
                                    .size(14)
                                    .font(ui_font(Weight::Medium))
                                    .color(c(p.secondary)),
                            ),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Vertical::Center),
                )
                .width(Length::Fill)
                .height(Length::Fixed(40.0))
                .padding([0, if compact { 0 } else { 15 }])
                .style(move |_, _| transparent_btn_style(p.secondary))
                .on_press(Message::OpenDialog(DialogKind::About)),
            );

        let sidebar = container(col)
            .width(Length::Fixed(sidebar_width - 1.0))
            .height(Length::Fill)
            .padding(Padding {
                top: 26.0,
                right: if compact { 0.0 } else { 16.0 },
                bottom: 16.0,
                left: if compact { 0.0 } else { 16.0 },
            })
            .style(move |_| container::Style {
                background: Some(Background::Color(c(p.raised))),
                border: Border::default(),
                ..container::Style::default()
            });

        Row::new()
            .width(Length::Fixed(sidebar_width))
            .height(Length::Fill)
            .push(sidebar)
            .push(
                container(Space::new().width(1).height(Length::Fill))
                    .height(Length::Fill)
                    .style(move |_| panel_style(p.line)),
            )
            .into()
    }

    fn view_searchbar(&self, p: Palette, content_width: f32) -> Element<'_, Message> {
        let kbd = container(text("Ctrl K").size(11).color(c(p.secondary)))
            .padding([2, 6])
            .style(move |_| container::Style {
                background: Some(Background::Color(c(p.panel))),
                border: Border {
                    color: c(p.line),
                    width: 1.0,
                    radius: Radius::from(4.0),
                },
                ..container::Style::default()
            });

        let search_pill = button(
            container(
                Row::new()
                    .spacing(10)
                    .align_y(Vertical::Center)
                    .push(svg_icon("search", p.secondary, 16.0, false))
                    .push(
                        text("Search files and tools")
                            .size(14)
                            .color(c(p.secondary)),
                    )
                    .push(Space::new().width(Length::Fill))
                    .push(kbd),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Vertical::Center),
        )
        .width(Length::Fixed((content_width - 140.0).clamp(140.0, 465.0)))
        .height(Length::Fixed(39.0))
        .padding([0, 12])
        .style(move |_, status| button::Style {
            background: Some(Background::Color(c(
                if matches!(status, button::Status::Hovered) {
                    p.hover
                } else {
                    p.raised
                },
            ))),
            text_color: c(p.secondary),
            border: Border {
                color: c(p.line),
                width: 1.0,
                radius: Radius::from(10.0),
            },
            ..button::Style::default()
        })
        .on_press(Message::OpenDialog(DialogKind::CommandPalette));

        let theme_icon = if self.is_dark() { "sun" } else { "moon" };
        let theme_btn = button(centered_child(svg_icon(theme_icon, p.ink, 17.0, false)))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(32.0))
            .style(move |_, status| icon_btn_style(p, status))
            .on_press(Message::ToggleTheme);

        let help_btn = button(centered_child(svg_icon("help", p.ink, 17.0, false)))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(32.0))
            .style(move |_, status| icon_btn_style(p, status))
            .on_press(Message::OpenDialog(DialogKind::About));

        let profile = button(
            container(
                text("H")
                    .size(13)
                    .font(ui_font(Weight::Bold))
                    .color(c(p.accent)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center),
        )
        .width(Length::Fixed(35.0))
        .height(Length::Fixed(35.0))
        .padding(0)
        .style(move |_, _| button::Style {
            background: Some(Background::Color(c(p.tint))),
            text_color: c(p.accent),
            border: Border {
                radius: Radius::from(18.0),
                ..Border::default()
            },
            ..button::Style::default()
        })
        .on_press(Message::OpenDialog(DialogKind::About));

        container(
            Column::new()
                .push(
                    Row::new()
                        .height(Length::Fixed(layout::SEARCH_HEIGHT - 1.0))
                        .padding(Padding {
                            top: 0.0,
                            right: layout::CONTENT_GUTTER,
                            bottom: 0.0,
                            left: layout::CONTENT_GUTTER,
                        })
                        .spacing(12)
                        .align_y(Vertical::Center)
                        .push(search_pill)
                        .push(Space::new().width(Length::Fill))
                        .push(theme_btn)
                        .push(help_btn)
                        .push(v_divider(p, 20.0))
                        .push(profile),
                )
                .push(h_divider(p)),
        )
        .width(Length::Fill)
        .style(move |_| panel_style(p.panel))
        .into()
    }

    fn view_home_content(
        &self,
        p: Palette,
        viewport_width: f32,
        _viewport_height: f32,
    ) -> Element<'_, Message> {
        let sidebar_width = if viewport_width >= 1000.0 {
            (viewport_width * 0.17).clamp(layout::SIDEBAR_MIN, layout::SIDEBAR_MAX)
        } else if viewport_width >= 760.0 {
            184.0
        } else {
            60.0
        };
        let content_width = (viewport_width - sidebar_width - layout::HOME_SCROLLBAR_RESERVATION)
            .min(layout::CONTENT_MAX_WIDTH);
        let content_gutter = if viewport_width <= 1300.0 {
            (viewport_width * 0.034).min(layout::CONTENT_GUTTER)
        } else {
            layout::CONTENT_GUTTER
        };
        let shelf_gap = if viewport_width <= 1300.0 {
            19.0
        } else {
            layout::SHELF_GAP
        };
        let shelf_cols = if content_width >= 900.0 {
            4
        } else if content_width >= 620.0 {
            3
        } else if content_width >= 360.0 {
            2
        } else {
            1
        };
        let home_cover_height =
            ((content_width - content_gutter * 2.0 - shelf_gap * (shelf_cols - 1) as f32)
                / shelf_cols as f32)
                / layout::HOME_COVER_ASPECT_RATIO;
        let title_str = match self.screen {
            Screen::Home => "Home".to_string(),
            Screen::AllTools => "All tools".to_string(),
            Screen::Recent => "Recent".to_string(),
            Screen::Starred => "Starred".to_string(),
            Screen::Collection(i) => self
                .collections
                .get(i)
                .cloned()
                .unwrap_or_else(|| "Collection".into()),
            Screen::Workspace => "Home".to_string(),
        };

        let header = Row::new()
            .spacing(10)
            .align_y(Vertical::Center)
            .push(
                text(title_str)
                    .size(31)
                    .font(ui_font(Weight::Semibold))
                    .color(c(p.ink)),
            )
            .push(Space::new().width(Length::Fill))
            .push(
                button(
                    container(
                        Row::new()
                            .spacing(9)
                            .align_y(Vertical::Center)
                            .push(svg_icon("plus", p.ink, 15.0, false))
                            .push(
                                text("Create PDF")
                                    .size(13)
                                    .font(ui_font(Weight::Semibold))
                                    .color(c(p.ink)),
                            ),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Vertical::Center),
                )
                .width(Length::Fixed(121.0))
                .height(Length::Fixed(38.0))
                .padding(Padding {
                    top: 0.0,
                    right: 14.0,
                    bottom: 0.0,
                    left: 14.0,
                })
                .style(move |_, status| outline_btn_style(p, status))
                .on_press(Message::CreateBlankPdf),
            )
            .push(
                button(
                    container(
                        Row::new()
                            .spacing(9)
                            .align_y(Vertical::Center)
                            .push(svg_icon("folder", Rgb(255, 255, 255), 16.0, false))
                            .push(
                                text("Open file")
                                    .size(13)
                                    .font(ui_font(Weight::Semibold))
                                    .color(Color::WHITE),
                            ),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Vertical::Center),
                )
                .width(Length::Fixed(116.0))
                .height(Length::Fixed(38.0))
                .padding(Padding {
                    top: 0.0,
                    right: 17.0,
                    bottom: 0.0,
                    left: 17.0,
                })
                .style(move |_, status| primary_btn_style(p, status))
                .on_press(Message::OpenFileDialog),
            );

        let mut col = Column::new()
            .width(Length::Fill)
            .max_width(layout::CONTENT_MAX_WIDTH)
            .padding(Padding {
                top: 28.0,
                right: if viewport_width <= 1300.0 {
                    (viewport_width * 0.034).min(layout::CONTENT_GUTTER)
                } else if self.screen == Screen::Home {
                    layout::CONTENT_GUTTER + layout::HOME_SCROLLBAR_RESERVATION
                } else {
                    layout::CONTENT_GUTTER
                },
                bottom: 56.0,
                left: if viewport_width <= 1300.0 {
                    (viewport_width * 0.034).min(layout::CONTENT_GUTTER)
                } else {
                    layout::CONTENT_GUTTER
                },
            })
            .push(header);

        if self.screen == Screen::AllTools {
            col = col
                .push(Space::new().height(26))
                .push(
                    text("PDF tools")
                        .size(19)
                        .font(ui_font(Weight::Semibold))
                        .color(c(p.ink)),
                )
                .push(Space::new().height(15))
                .push(self.view_tools_catalog(p));
            return col.into();
        }

        if self.screen == Screen::Home {
            col = col
                .push(Space::new().height(23))
                .push(self.view_quick_actions(p));
        }

        let filtered: Vec<(usize, &LibraryItem)> = self
            .library
            .iter()
            .enumerate()
            .filter(|(_, item)| match self.screen {
                Screen::Starred => item.starred,
                Screen::Collection(i) => self
                    .collections
                    .get(i)
                    .is_some_and(|g| &item.collection == g),
                _ => true,
            })
            .collect();

        if self.screen == Screen::Home && !filtered.is_empty() {
            let compact = viewport_width <= 1300.0;
            col = col
                .push(Space::new().height(if compact { 30.0 } else { 40.0 }))
                .push(
                    Row::new()
                        .align_y(Vertical::Center)
                        .push(
                            text("Continue reading")
                                .size(19)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(Space::new().width(Length::Fill))
                        .push(
                            button(
                                Row::new()
                                    .spacing(4)
                                    .align_y(Vertical::Center)
                                    .push(text("View all").size(13).color(c(p.secondary)))
                                    .push(svg_icon("next", p.secondary, 14.0, false)),
                            )
                            .style(move |_, _| transparent_btn_style(p.secondary))
                            .on_press(Message::Navigate(Screen::Recent)),
                        ),
                )
                .push(Space::new().height(if compact {
                    19.0
                } else {
                    layout::HOME_SHELF_TOP_GAP
                }))
                .push(self.view_shelf(
                    p,
                    &filtered[..filtered.len().min(shelf_cols)],
                    home_cover_height,
                    shelf_gap,
                    shelf_cols,
                ));
        }

        let section_title = if self.screen == Screen::Home {
            "Recent files".to_string()
        } else {
            format!("{} documents", filtered.len())
        };

        let list_toggle = button(svg_icon(
            "item",
            if !self.grid_view {
                p.accent
            } else {
                p.secondary
            },
            16.0,
            false,
        ))
        .width(Length::Fixed(32.0))
        .height(Length::Fixed(30.0))
        .style(move |_, _| toggle_btn_style(p, !self.grid_view))
        .on_press(Message::ToggleGridView(false));

        let grid_toggle = button(svg_icon(
            "grid",
            if self.grid_view {
                p.accent
            } else {
                p.secondary
            },
            16.0,
            false,
        ))
        .width(Length::Fixed(32.0))
        .height(Length::Fixed(30.0))
        .style(move |_, _| toggle_btn_style(p, self.grid_view))
        .on_press(Message::ToggleGridView(true));

        col = col
            .push(Space::new().height(if viewport_width <= 1300.0 { 42.0 } else { 40.0 }))
            .push(
                Row::new()
                    .spacing(6)
                    .align_y(Vertical::Center)
                    .push(
                        text(section_title)
                            .size(19)
                            .font(ui_font(Weight::Semibold))
                            .color(c(p.ink)),
                    )
                    .push(Space::new().width(Length::Fill))
                    .push(list_toggle)
                    .push(grid_toggle),
            );

        col = col.push(Space::new().height(15.0));
        if filtered.is_empty() {
            col = col.push(
                container(
                    Column::new()
                        .spacing(10)
                        .align_x(Horizontal::Center)
                        .push(svg_icon("file", p.secondary, 36.0, false))
                        .push(
                            text("No documents yet")
                                .size(16)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(
                            text("Click Open file to open a PDF on this device, or Create PDF to start a blank document.")
                                .size(13)
                                .color(c(p.secondary)),
                        ),
                )
                .width(Length::Fill)
                .padding([52, 24])
                .align_x(Horizontal::Center)
                .style(move |_| container::Style {
                    background: Some(Background::Color(c(p.raised))),
                    border: Border {
                        color: c(p.line),
                        width: 1.0,
                        radius: Radius::from(12.0),
                    },
                    ..container::Style::default()
                }),
            );
        } else if self.grid_view {
            for chunk in filtered.chunks(shelf_cols) {
                col = col
                    .push(self.view_shelf(p, chunk, home_cover_height, shelf_gap, shelf_cols))
                    .push(Space::new().height(30));
            }
        } else {
            col = col.push(self.view_recent_table(p, &filtered, content_width));
        }

        col.into()
    }

    fn view_quick_actions(&self, p: Palette) -> Element<'_, Message> {
        let content_width = self.viewport_width
            - if self.viewport_width >= 1000.0 {
                (self.viewport_width * 0.17).clamp(layout::SIDEBAR_MIN, layout::SIDEBAR_MAX)
            } else if self.viewport_width >= 760.0 {
                184.0
            } else {
                60.0
            };
        let cols = if content_width >= 1000.0 {
            6
        } else if content_width >= 600.0 {
            3
        } else {
            2
        };
        let mut all = Column::new().spacing(layout::TILE_GAP).width(Length::Fill);
        let actions: Vec<_> = QUICK_ACTIONS.iter().take(6).enumerate().collect();
        for chunk in actions.chunks(cols) {
            let mut r = Row::new().spacing(layout::TILE_GAP).width(Length::Fill);
            for &(idx, act) in chunk {
                let fg = act.foreground;
                let bg = act.background;
                let glyph = container(svg_icon(act.icon, fg, 20.0, false))
                    .width(Length::Fixed(38.0))
                    .height(Length::Fixed(38.0))
                    .align_x(Horizontal::Center)
                    .align_y(Vertical::Center)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(c(bg))),
                        border: Border {
                            radius: Radius::from(11.0),
                            ..Border::default()
                        },
                        ..container::Style::default()
                    });
                let card = button(
                    container(
                        Row::new()
                            .spacing(15)
                            .align_y(Vertical::Center)
                            .push(glyph)
                            .push(
                                text(act.label)
                                    .size(15)
                                    .font(ui_font(Weight::Semibold))
                                    .color(c(p.ink)),
                            ),
                    )
                    .height(Length::Fill)
                    .align_y(Vertical::Center),
                )
                .width(Length::FillPortion(1))
                .height(Length::Fixed(layout::TILE_HEIGHT))
                .padding([0, 14])
                .style(move |_, status| card_btn_style(p, status))
                .on_press(match idx {
                    0 => Message::SetWorkspaceMode(WorkspaceMode::Edit),
                    1 => Message::ExportCurrentPng,
                    2 => Message::MergePdfs,
                    3 => Message::SetWorkspaceMode(WorkspaceMode::Organize),
                    4 => Message::SetWorkspaceMode(WorkspaceMode::FillAndSign),
                    5 => Message::CompressCurrentPdf,
                    _ => Message::Navigate(Screen::AllTools),
                });
                r = r.push(card);
            }
            for _ in chunk.len()..cols {
                r = r.push(Space::new().width(Length::FillPortion(1)));
            }
            all = all.push(r);
        }
        all.into()
    }

    fn view_tools_catalog(&self, p: Palette) -> Element<'_, Message> {
        let sidebar = if self.viewport_width >= 1000.0 {
            (self.viewport_width * 0.17).clamp(layout::SIDEBAR_MIN, layout::SIDEBAR_MAX)
        } else if self.viewport_width >= 760.0 {
            184.0
        } else {
            60.0
        };
        let content_width = self.viewport_width - sidebar - layout::HOME_SCROLLBAR_RESERVATION;
        let cols = if content_width >= 1020.0 {
            4
        } else if content_width >= 740.0 {
            3
        } else if content_width >= 480.0 {
            2
        } else {
            1
        };
        let mut col = Column::new().spacing(13).width(Length::Fill);
        for chunk in QUICK_ACTIONS.chunks(cols) {
            let mut r = Row::new().spacing(13).width(Length::Fill);
            for act in chunk {
                let fg = act.foreground;
                let bg = act.background;
                let card = button(
                    container(
                        Row::new()
                            .spacing(14)
                            .align_y(Vertical::Center)
                            .push(
                                container(svg_icon(act.icon, fg, 22.0, false))
                                    .width(Length::Fixed(43.0))
                                    .height(Length::Fixed(43.0))
                                    .align_x(Horizontal::Center)
                                    .align_y(Vertical::Center)
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(c(bg))),
                                        border: Border {
                                            radius: Radius::from(11.0),
                                            ..Border::default()
                                        },
                                        ..container::Style::default()
                                    }),
                            )
                            .push(
                                Column::new()
                                    .spacing(3)
                                    .push(
                                        text(act.label)
                                            .size(14)
                                            .font(ui_font(Weight::Semibold))
                                            .color(c(p.ink)),
                                    )
                                    .push(text(act.description).size(12).color(c(p.secondary))),
                            ),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Vertical::Center),
                )
                .width(Length::Fill)
                .height(Length::Fixed(82.0))
                .padding([0, 14])
                .style(move |_, status| card_btn_style(p, status))
                .on_press(match act.label {
                    "Edit PDF" => Message::SetWorkspaceMode(WorkspaceMode::Edit),
                    "Convert" => Message::ExportCurrentPng,
                    "Merge PDFs" => Message::MergePdfs,
                    "Organize" => Message::SetWorkspaceMode(WorkspaceMode::Organize),
                    "Fill & Sign" => Message::OpenDialog(DialogKind::Sign),
                    "Compress" => Message::CompressCurrentPdf,
                    "Annotate" => Message::SetWorkspaceMode(WorkspaceMode::Annotate),
                    "Split PDF" => Message::SplitCurrentPdf,
                    "Protect" => Message::OpenDialog(DialogKind::Protect),
                    "Review" => Message::ToggleComments,
                    "Print" => Message::OpenDialog(DialogKind::Print),
                    "Scan & OCR" => Message::OpenDialog(DialogKind::Ocr),
                    _ => Message::OpenDialog(DialogKind::About),
                });
                r = r.push(card);
            }
            for _ in chunk.len()..cols {
                r = r.push(Space::new().width(Length::FillPortion(1)));
            }
            col = col.push(r);
        }
        col.into()
    }

    fn view_shelf<'a>(
        &'a self,
        p: Palette,
        items: &[(usize, &'a LibraryItem)],
        cover_height: f32,
        gap: f32,
        cols: usize,
    ) -> Element<'a, Message> {
        let mut r = Row::new().spacing(gap).width(Length::Fill);
        for &(idx, item) in items {
            let cover_svg = svg(cached_cover_handle(item.fixture_index.unwrap_or(0)))
                .width(Length::Fill)
                .height(Length::Fixed(cover_height))
                .content_fit(iced::ContentFit::Fill);

            let badge = container(
                text(item.page_label.as_str())
                    .size(11)
                    .font(ui_font(Weight::Medium))
                    .color(Color::WHITE),
            )
            .padding([4, 7])
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba8(16, 21, 33, 0.80))),
                border: Border {
                    color: Color::from_rgba8(255, 255, 255, 0.14),
                    width: 1.0,
                    radius: Radius::from(6.0),
                },
                ..container::Style::default()
            });

            let cover = button(
                Stack::new()
                    .push(
                        container(cover_svg)
                            .width(Length::Fill)
                            .height(Length::Fixed(cover_height))
                            .clip(true)
                            .style(move |_| container::Style {
                                background: Some(Background::Color(c(p.raised))),
                                border: Border {
                                    color: Color::from_rgba8(128, 128, 128, 0.14),
                                    width: 1.0,
                                    radius: Radius::from(12.0),
                                },
                                ..container::Style::default()
                            }),
                    )
                    .push(
                        container(badge)
                            .width(Length::Fill)
                            .height(Length::Fixed(cover_height))
                            .padding(10)
                            .align_x(Horizontal::Right)
                            .align_y(Vertical::Bottom),
                    ),
            )
            .padding(0)
            .width(Length::Fill)
            .style(move |_, _| transparent_btn_style(p.ink))
            .on_press(Message::OpenDocument(idx));

            let tile = Column::new()
                .width(Length::FillPortion(1))
                .push(cover)
                .push(Space::new().height(8))
                .push(
                    Row::new()
                        .height(Length::Fixed(24.0))
                        .align_y(Vertical::Center)
                        .push(
                            text(item.title.as_str())
                                .size(14)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(Space::new().width(Length::Fill))
                        .push(svg_icon("more", p.secondary, 16.0, false)),
                )
                .push(Space::new().height(2))
                .push(
                    text(format!("{} · {}", item.last_opened, item.size_label))
                        .size(12)
                        .color(c(p.secondary)),
                );
            r = r.push(tile);
        }
        // Keep 1-3 card rows at the same 4-column width as full shelves so covers never stretch.
        for _ in items.len()..cols {
            r = r.push(Space::new().width(Length::FillPortion(1)));
        }
        r.into()
    }

    fn view_recent_table<'a>(
        &'a self,
        p: Palette,
        items: &[(usize, &'a LibraryItem)],
        content_width: f32,
    ) -> Element<'a, Message> {
        let narrow = content_width < 700.0;
        let mut col = Column::new().width(Length::Fill);
        let name_portion = 43;
        let collection_portion = if narrow { 0 } else { 20 };
        let opened_portion = 20;
        let size_portion = if narrow { 0 } else { 14 };

        let head = container(
            Row::new()
                .spacing(10)
                .padding([0, 10])
                .align_y(Vertical::Center)
                .push(
                    text("Name")
                        .size(12)
                        .font(ui_font(Weight::Medium))
                        .color(c(p.secondary))
                        .width(Length::FillPortion(name_portion)),
                )
                .push(
                    text(if narrow { "" } else { "Collection" })
                        .size(12)
                        .font(ui_font(Weight::Medium))
                        .color(c(p.secondary))
                        .width(Length::FillPortion(collection_portion)),
                )
                .push(
                    text("Last opened")
                        .size(12)
                        .font(ui_font(Weight::Medium))
                        .color(c(p.secondary))
                        .width(Length::FillPortion(opened_portion)),
                )
                .push(
                    text(if narrow { "" } else { "Size" })
                        .size(12)
                        .font(ui_font(Weight::Medium))
                        .color(c(p.secondary))
                        .width(Length::FillPortion(size_portion)),
                )
                .push(Space::new().width(70)),
        )
        .height(Length::Fixed(36.0))
        .width(Length::Fill)
        .align_y(Vertical::Center)
        .style(move |_| container::Style {
            background: Some(Background::Color(c(p.raised))),
            border: Border {
                radius: Radius::from(7.0),
                ..Border::default()
            },
            ..container::Style::default()
        });

        col = col.push(head);

        for &(idx, item) in items {
            let star_color = if item.starred {
                p.star_gold
            } else {
                p.secondary
            };
            let pdf_ico = svg(cached_pdf_badge_handle())
                .width(Length::Fixed(27.0))
                .height(Length::Fixed(31.0));

            let name_btn = button(
                Row::new()
                    .spacing(11)
                    .align_y(Vertical::Center)
                    .push(pdf_ico)
                    .push(
                        text(format!("{}.pdf", item.title))
                            .size(13.5)
                            .font(ui_font(Weight::Medium))
                            .color(c(p.ink)),
                    ),
            )
            .width(Length::FillPortion(name_portion))
            .padding(0)
            .style(move |_, _| transparent_btn_style(p.ink))
            .on_press(Message::OpenDocument(idx));

            let star_btn = button(centered_child(svg_icon(
                "star",
                star_color,
                14.0,
                item.starred,
            )))
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .style(move |_, status| icon_btn_style(p, status))
            .on_press(Message::ToggleStar(idx));

            let more_btn = button(centered_child(svg_icon("more", p.secondary, 16.0, false)))
                .width(Length::Fixed(30.0))
                .height(Length::Fixed(30.0))
                .style(move |_, status| icon_btn_style(p, status))
                .on_press(Message::ShowDocumentInfo(idx));

            let row_el = container(
                Row::new()
                    .spacing(10)
                    .padding([0, 10])
                    .height(Length::Fixed(68.0))
                    .align_y(Vertical::Center)
                    .push(name_btn)
                    .push(
                        text(if narrow { "" } else { item.collection.as_str() })
                            .size(13)
                            .color(c(p.secondary))
                            .width(Length::FillPortion(collection_portion)),
                    )
                    .push(
                        text(item.last_opened.as_str())
                            .size(13)
                            .color(c(p.secondary))
                            .width(Length::FillPortion(opened_portion)),
                    )
                    .push(
                        text(if narrow { "" } else { item.size_label.as_str() })
                            .size(13)
                            .color(c(p.secondary))
                            .width(Length::FillPortion(size_portion)),
                    )
                    .push(star_btn)
                    .push(more_btn),
            )
            .width(Length::Fill);

            col = col.push(row_el).push(h_divider(p));
        }
        col.into()
    }

    fn view_workspace(
        &self,
        p: Palette,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Element<'_, Message> {
        let header = self.view_ws_header(p);
        let nav = (self.workspace_mode != WorkspaceMode::Organize).then(|| self.view_ws_nav(p));
        let modebar = self.view_ws_modebar(p);
        let footer = self.view_ws_footer(p);

        let main_area: Element<'_, Message> = if self.workspace_mode == WorkspaceMode::Organize {
            self.view_organize_grid(p)
        } else {
            let mut m = Row::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .push(self.view_rail(p));
            if viewport_width >= 920.0
                && (self.show_left_panel || self.panel_transition.value() > 0.001)
            {
                m = m.push(self.view_left_panel(p));
            }
            m = m.push(self.view_stage(p, viewport_width, viewport_height));
            if matches!(
                self.workspace_mode,
                WorkspaceMode::Edit | WorkspaceMode::Annotate | WorkspaceMode::FillAndSign
            ) && viewport_width >= 920.0
            {
                m = m.push(self.view_inspector(p));
            }
            if self.show_comments && viewport_width >= 920.0 {
                m = m.push(self.view_comments_panel(p));
            }
            m.into()
        };

        let mut workspace = Column::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(header);
        if let Some(nav) = nav {
            workspace = workspace.push(nav).push(h_divider(p));
        }
        workspace = workspace.push(modebar);
        if self.workspace_mode != WorkspaceMode::Organize {
            workspace = workspace.push(h_divider(p));
        }
        workspace
            .push(main_area)
            .push(h_divider(p))
            .push(footer)
            .into()
    }

    fn view_ws_header(&self, p: Palette) -> Element<'_, Message> {
        let active_doc_idx = self.tabs.get(self.active_tab).and_then(|tab| {
            tab.path.as_ref().and_then(|path| {
                self.library
                    .iter()
                    .position(|item| item.path.as_ref() == Some(path))
            })
        });
        let active_starred = active_doc_idx
            .and_then(|idx| self.library.get(idx))
            .is_some_and(|item| item.starred);
        let mut tabs_row = Row::new().spacing(2).align_y(Vertical::Bottom);
        for (i, tab) in self.tabs.iter().enumerate() {
            let active = i == self.active_tab;
            let tab_el = container(
                Row::new()
                    .height(Length::Fill)
                    .spacing(6)
                    .align_y(Vertical::Center)
                    .padding(pad(0.0, 8.0, 0.0, 12.0))
                    .push(svg_icon(
                        "file",
                        if active { p.accent } else { p.secondary },
                        15.0,
                        false,
                    ))
                    .push(
                        button(
                            text(tab.title.as_str())
                                .size(13)
                                .font(ui_font(if active {
                                    Weight::Medium
                                } else {
                                    Weight::Normal
                                }))
                                .color(c(if active { p.ink } else { p.secondary })),
                        )
                        .padding(0)
                        .style(move |_, _| transparent_btn_style(p.ink))
                        .on_press(Message::SelectTab(i)),
                    )
                    .push(
                        button(svg_icon("close", p.secondary, 13.0, false))
                            .width(Length::Fixed(22.0))
                            .height(Length::Fixed(22.0))
                            .padding(0)
                            .style(move |_, status| icon_btn_style(p, status))
                            .on_press(Message::CloseTab(i)),
                    ),
            )
            .height(Length::Fixed(38.0))
            .style(move |_| container::Style {
                background: if active {
                    Some(Background::Color(c(p.panel)))
                } else {
                    None
                },
                border: Border {
                    radius: Radius {
                        top_left: 9.0,
                        top_right: 9.0,
                        bottom_left: 0.0,
                        bottom_right: 0.0,
                    },
                    ..Border::default()
                },
                ..container::Style::default()
            });
            tabs_row = tabs_row.push(tab_el);
        }

        container(
            Row::new()
                .height(Length::Fixed(layout::HEADER_HEIGHT))
                .padding(pad(
                    6.0,
                    if self.viewport_width < 1050.0 {
                        7.0
                    } else {
                        17.0
                    },
                    0.0,
                    if self.viewport_width < 1050.0 {
                        7.0
                    } else {
                        17.0
                    },
                ))
                .spacing(if self.viewport_width < 1050.0 { 3 } else { 6 })
                .align_y(Vertical::Center)
                .push(
                    button(
                        svg(cached_wordmark_handle(self.is_dark()))
                            .width(Length::Fixed(120.0))
                            .height(Length::Fixed(28.0)),
                    )
                    .padding(0)
                    .style(move |_, _| transparent_btn_style(p.ink))
                    .on_press(Message::Navigate(Screen::Home)),
                )
                .push(v_divider(p, 20.0))
                .push(
                    button(centered_child(svg_icon("home", p.ink, 17.0, false)))
                        .width(Length::Fixed(32.0))
                        .height(Length::Fixed(32.0))
                        .style(move |_, status| icon_btn_style(p, status))
                        .on_press(Message::Navigate(Screen::Home)),
                )
                .push(tabs_row)
                .push(
                    button(centered_child(svg_icon("plus", p.ink, 17.0, false)))
                        .width(Length::Fixed(32.0))
                        .height(Length::Fixed(32.0))
                        .style(move |_, status| icon_btn_style(p, status))
                        .on_press(Message::OpenFileDialog),
                )
                .push(Space::new().width(Length::Fill))
                .push(
                    Row::new()
                        .spacing(4)
                        .align_y(Vertical::Center)
                        .push(
                            button(centered_child(svg_icon(
                                "star",
                                if active_starred { p.star_gold } else { p.ink },
                                17.0,
                                active_starred,
                            )))
                            .width(Length::Fixed(32.0))
                            .height(Length::Fixed(32.0))
                            .style(move |_, status| icon_btn_style(p, status))
                            .on_press(active_doc_idx.map_or(Message::Noop, Message::ToggleStar)),
                        )
                        .push(
                            button(centered_child(svg_icon(
                                if self.is_dark() { "sun" } else { "moon" },
                                p.ink,
                                17.0,
                                false,
                            )))
                            .width(Length::Fixed(32.0))
                            .height(Length::Fixed(32.0))
                            .style(move |_, status| icon_btn_style(p, status))
                            .on_press(Message::ToggleTheme),
                        )
                        .push(
                            button(centered_child(svg_icon("more", p.ink, 17.0, false)))
                                .width(Length::Fixed(32.0))
                                .height(Length::Fixed(32.0))
                                .style(move |_, status| icon_btn_style(p, status))
                                .on_press(active_doc_idx.map_or(
                                    Message::OpenDialog(DialogKind::DocumentInfo),
                                    Message::ShowDocumentInfo,
                                )),
                        ),
                ),
        )
        .width(Length::Fill)
        .style(move |_| panel_style(p.background))
        .into()
    }

    fn view_ws_nav(&self, p: Palette) -> Element<'_, Message> {
        let tab = self.tabs.get(self.active_tab);
        let page_num = tab.map_or(1, |t| t.page_index + 1);
        let page_total = tab.map_or(1, |t| t.page_count);
        let zoom_pct = tab.map_or(100, |t| t.zoom_pct);

        let left = Row::new()
            .spacing(5)
            .align_y(Vertical::Center)
            .push(
                button(
                    Row::new()
                        .spacing(7)
                        .align_y(Vertical::Center)
                        .push(svg_icon("grid", p.ink, 16.0, false))
                        .push(
                            text("All tools")
                                .size(13)
                                .font(ui_font(Weight::Medium))
                                .color(c(p.ink)),
                        ),
                )
                .style(move |_, status| icon_btn_style(p, status))
                .on_press(Message::Navigate(Screen::AllTools)),
            )
            .push(v_divider(p, 20.0))
            .push(
                button(svg_icon("save", p.ink, 17.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::SaveDocument),
            )
            .push(Space::new().width(8))
            .push(
                button(svg_icon("print", p.ink, 17.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::OpenDialog(DialogKind::Print)),
            )
            .push(v_divider(p, 20.0))
            .push(
                button(svg_icon("undo", p.secondary, 17.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(if self.workspace_mode == WorkspaceMode::Annotate {
                        Message::UndoAnnotation
                    } else {
                        Message::UndoEdit
                    }),
            )
            .push(Space::new().width(8))
            .push(
                button(svg_icon("redo", p.secondary, 17.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(if self.workspace_mode == WorkspaceMode::Annotate {
                        Message::RedoAnnotation
                    } else {
                        Message::RedoEdit
                    }),
            );

        let page_box = container(text(format!("{page_num}")).size(13).color(c(p.ink)))
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(28.0))
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center)
            .style(move |_| container::Style {
                background: Some(Background::Color(c(p.raised))),
                border: Border {
                    color: c(p.line),
                    width: 1.0,
                    radius: Radius::from(6.0),
                },
                ..container::Style::default()
            });

        let zoom_pill = container(
            Row::new()
                .spacing(4)
                .align_y(Vertical::Center)
                .push(text(format!("{zoom_pct}%")).size(13).color(c(p.ink)))
                .push(svg_icon("down", p.secondary, 13.0, false)),
        )
        .height(Length::Fixed(29.0))
        .align_y(Vertical::Center)
        .padding([0, 10])
        .style(move |_| container::Style {
            background: Some(Background::Color(c(p.raised))),
            border: Border {
                color: c(p.line),
                width: 1.0,
                radius: Radius::from(6.0),
            },
            ..container::Style::default()
        });

        let center = Row::new()
            .spacing(6)
            .align_y(Vertical::Center)
            .push(
                button(svg_icon("prev", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::PrevPage),
            )
            .push(page_box)
            .push(
                text(format!("/ {page_total}"))
                    .size(13)
                    .color(c(p.secondary)),
            )
            .push(
                button(svg_icon("next", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::NextPage),
            )
            .push(v_divider(p, 20.0))
            .push(
                button(svg_icon("minus", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::ZoomOut),
            )
            .push(zoom_pill)
            .push(
                button(svg_icon("plus", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::ZoomIn),
            )
            .push(
                button(svg_icon("fit", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::FitPage),
            );

        let right = Row::new()
            .spacing(6)
            .align_y(Vertical::Center)
            .push(svg_icon("expand", p.ink, 16.0, false))
            .push(Space::new().width(4))
            .push(
                button(svg_icon("search", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::OpenDialog(DialogKind::FindInDoc)),
            )
            .push(v_divider(p, 20.0))
            .push(
                button(
                    container(
                        Row::new()
                            .spacing(6)
                            .align_y(Vertical::Center)
                            .push(svg_icon(
                                "comment",
                                if self.show_comments { p.accent } else { p.ink },
                                16.0,
                                false,
                            ))
                            .push(
                                text(if self.viewport_width < 780.0 {
                                    ""
                                } else {
                                    "Comments"
                                })
                                .size(13)
                                .font(ui_font(Weight::Medium))
                                .color(c(if self.show_comments { p.accent } else { p.ink })),
                            ),
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Vertical::Center),
                )
                .style(move |_, _| toggle_btn_style(p, self.show_comments))
                .on_press(Message::ToggleComments),
            )
            .push(
                button(
                    container(
                        Row::new()
                            .spacing(6)
                            .align_y(Vertical::Center)
                            .push(svg_icon("download", Rgb(255, 255, 255), 16.0, false))
                            .push(
                                text(if self.viewport_width < 780.0 {
                                    ""
                                } else {
                                    "Export"
                                })
                                .size(13)
                                .font(ui_font(Weight::Semibold))
                                .color(Color::WHITE),
                            ),
                    )
                    .height(Length::Fill)
                    .align_x(Horizontal::Center)
                    .align_y(Vertical::Center),
                )
                .height(Length::Fixed(32.0))
                .padding([0, 14])
                .style(move |_, status| primary_btn_style(p, status))
                .on_press(Message::ExportCurrentPng),
            );

        container(
            Row::new()
                .height(Length::Fixed(layout::NAV_HEIGHT))
                .padding([0, 15])
                .align_y(Vertical::Center)
                .push(left)
                .push(Space::new().width(Length::Fill))
                .push(center)
                .push(Space::new().width(Length::Fill))
                .push(right),
        )
        .width(Length::Fill)
        .style(move |_| panel_style(p.panel))
        .into()
    }

    fn view_ws_modebar(&self, p: Palette) -> Element<'_, Message> {
        let modes = [
            ("Read", WorkspaceMode::Read),
            ("Edit", WorkspaceMode::Edit),
            ("Annotate", WorkspaceMode::Annotate),
            ("Organize", WorkspaceMode::Organize),
            ("Fill & Sign", WorkspaceMode::FillAndSign),
        ];
        let mut r = Row::new()
            .height(Length::Fixed(layout::MODEBAR_HEIGHT))
            .padding([0, 15])
            .spacing(4)
            .align_y(Vertical::Center);
        for (label, m) in modes {
            let active = self.workspace_mode == m;
            r = r.push(
                button(
                    container(
                        text(label)
                            .size(13)
                            .font(ui_font(if active {
                                Weight::Semibold
                            } else {
                                Weight::Medium
                            }))
                            .color(c(if active { p.accent } else { p.ink })),
                    )
                    .height(Length::Fill)
                    .align_x(Horizontal::Center)
                    .align_y(Vertical::Center),
                )
                .width(Length::Shrink)
                .height(Length::Fixed(30.0))
                .padding([0, 12])
                .style(move |_, _| toggle_btn_style(p, active))
                .on_press(if m == WorkspaceMode::FillAndSign {
                    Message::OpenDialog(DialogKind::Sign)
                } else {
                    Message::SetWorkspaceMode(m)
                }),
            );
        }
        r = r.push(Space::new().width(Length::Fill));
        if self.fixture_mode {
            r = r.push(text("Sample document").size(12).color(c(p.secondary)));
        }
        container(r)
            .width(Length::Fill)
            .style(move |_| panel_style(p.panel))
            .into()
    }

    fn view_rail(&self, p: Palette) -> Element<'_, Message> {
        let rail_button = |icon: &'static str, active: bool, message| {
            button(centered_child(svg_icon(
                icon,
                if active { p.accent } else { p.ink },
                19.0,
                false,
            )))
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(35.0))
            .style(move |_, _| toggle_btn_style(p, active))
            .on_press(message)
        };
        container(
            Column::new()
                .width(Length::Fixed(layout::RAIL_WIDTH))
                .height(Length::Fill)
                .padding(pad(13.0, 0.0, 9.0, 0.0))
                .spacing(8)
                .align_x(Horizontal::Center)
                .push(rail_button(
                    "pages",
                    self.show_left_panel && self.workspace_panel == WorkspacePanel::Pages,
                    Message::ShowWorkspacePanel(WorkspacePanel::Pages),
                ))
                .push(rail_button(
                    "book",
                    self.show_left_panel && self.workspace_panel == WorkspacePanel::Bookmarks,
                    Message::ShowWorkspacePanel(WorkspacePanel::Bookmarks),
                ))
                .push(rail_button(
                    "outline",
                    self.show_left_panel && self.workspace_panel == WorkspacePanel::Annotations,
                    Message::ShowWorkspacePanel(WorkspacePanel::Annotations),
                ))
                .push(rail_button(
                    "search",
                    false,
                    Message::OpenDialog(DialogKind::FindInDoc),
                ))
                .push(Space::new().height(Length::Fill))
                .push(rail_button(
                    "settings",
                    false,
                    Message::OpenDialog(DialogKind::Settings),
                )),
        )
        .height(Length::Fill)
        .style(move |_| panel_style(p.panel))
        .into()
    }

    fn view_left_panel(&self, p: Palette) -> Element<'_, Message> {
        let cur = self.tabs.get(self.active_tab).map_or(0, |t| t.page_index);
        let total = self.tabs.get(self.active_tab).map_or(1, |t| t.page_count);
        let mut thumbs = Column::new().spacing(16).align_x(Horizontal::Center);
        let visible_pages = if self.fixture_mode {
            total.min(5)
        } else {
            total
        };
        for i in 0..visible_pages {
            let active = i == cur;
            let thumb_handle = self
                .tabs
                .get(self.active_tab)
                .and_then(|t| t.page_thumbnails.get(&i));
            let mini = container(if self.fixture_mode {
                Element::from(
                    container(
                        svg(cached_fixture_page_handle(i))
                            .width(Length::Fixed(110.0))
                            .height(Length::Fixed(137.5))
                            .content_fit(iced::ContentFit::Contain),
                    )
                    .width(Length::Fixed(110.0))
                    .height(Length::Fixed(137.5))
                    .clip(true),
                )
            } else if let Some(handle) = thumb_handle {
                Element::from(
                    container(
                        image(handle.clone())
                            .width(Length::Fixed(106.0))
                            .height(Length::Fixed(134.0))
                            .content_fit(iced::ContentFit::Contain),
                    )
                    .width(Length::Fixed(110.0))
                    .height(Length::Fixed(138.0))
                    .padding(2)
                    .align_x(Horizontal::Center)
                    .align_y(Vertical::Center)
                    .clip(true),
                )
            } else {
                Element::from(
                    container(text(format!("{}", i + 1)).size(16).color(c(p.secondary)))
                        .width(Length::Fixed(110.0))
                        .height(Length::Fixed(138.0))
                        .align_x(Horizontal::Center)
                        .align_y(Vertical::Center),
                )
            })
            .style(move |_| container::Style {
                background: Some(Background::Color(Color::WHITE)),
                border: Border {
                    color: if active { c(p.accent) } else { c(p.line) },
                    width: if active { 2.0 } else { 1.0 },
                    radius: Radius::from(4.0),
                },
                ..container::Style::default()
            });
            thumbs = thumbs.push(
                button(
                    Column::new()
                        .spacing(6)
                        .align_x(Horizontal::Center)
                        .push(mini)
                        .push(
                            text(format!("{}", i + 1))
                                .size(12)
                                .font(ui_font(if active {
                                    Weight::Semibold
                                } else {
                                    Weight::Normal
                                }))
                                .color(c(if active { p.accent } else { p.secondary })),
                        ),
                )
                .padding(0)
                .style(move |_, _| transparent_btn_style(p.ink))
                .on_press(Message::JumpToPage(i)),
            );
        }

        let heading = match self.workspace_panel {
            WorkspacePanel::Pages => "Pages",
            WorkspacePanel::Bookmarks => "Bookmarks",
            WorkspacePanel::Annotations => "Annotations",
        };
        let panel_body: Element<'_, Message> = match self.workspace_panel {
            WorkspacePanel::Pages => scrollable(
                container(thumbs)
                    .width(Length::Fill)
                    .padding(pad(6.0, 13.0, 20.0, 13.0)),
            )
            .into(),
            WorkspacePanel::Bookmarks => container(
                text("No bookmarks in this document")
                    .size(13)
                    .color(c(p.secondary)),
            )
            .width(Length::Fill)
            .padding(14)
            .into(),
            WorkspacePanel::Annotations if self.comments.is_empty() => {
                container(text("No annotations yet").size(13).color(c(p.secondary)))
                    .width(Length::Fill)
                    .padding(14)
                    .into()
            }
            WorkspacePanel::Annotations => container(
                text(format!("{} annotations", self.comments.len()))
                    .size(13)
                    .color(c(p.secondary)),
            )
            .width(Length::Fill)
            .padding(14)
            .into(),
        };
        container(
            Column::new()
                .width(Length::Fixed(layout::LEFT_PANEL_WIDTH))
                .height(Length::Fill)
                .push(
                    Row::new()
                        .height(Length::Fixed(51.0))
                        .padding(pad(0.0, 12.0, 0.0, 17.0))
                        .align_y(Vertical::Center)
                        .push(
                            text(heading)
                                .size(14)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(Space::new().width(Length::Fill))
                        .push(svg_icon("collapse", p.secondary, 16.0, false)),
                )
                .push(panel_body),
        )
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color::from_rgba(
                p.panel.0 as f32 / 255.0,
                p.panel.1 as f32 / 255.0,
                p.panel.2 as f32 / 255.0,
                self.panel_transition.value().clamp(0.0, 1.0),
            ))),
            ..container::Style::default()
        })
        .into()
    }

    fn view_stage(
        &self,
        p: Palette,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Element<'_, Message> {
        let max_insp = (viewport_width * 0.48).clamp(260.0, 560.0);
        let eff_insp_w = self.inspector_width.clamp(240.0, max_insp);
        let panels = if viewport_width < 920.0 {
            60.0
        } else {
            60.0 + if self.show_left_panel { 230.0 } else { 0.0 }
                + if matches!(
                    self.workspace_mode,
                    WorkspaceMode::Edit | WorkspaceMode::Annotate | WorkspaceMode::FillAndSign
                ) {
                    eff_insp_w + 6.0
                } else {
                    0.0
                }
                + if self.show_comments { 280.0 } else { 0.0 }
        };
        let page_width = (viewport_width - panels - 96.0).clamp(240.0, 820.0)
            * self
                .tabs
                .get(self.active_tab)
                .map_or(1.0, |tab| tab.zoom_pct as f32 / 100.0);
        let paper_content: Element<'_, Message> = if let Some(tab) = self.tabs.get(self.active_tab)
        {
            if let Some(handle) = &tab.rendered_page {
                let page_height = page_width * tab.rendered_aspect.clamp(0.4, 2.5);
                let page: Element<'_, Message> = image(handle.clone())
                    .width(Length::Fixed(page_width))
                    .height(Length::Fixed(page_height))
                    .content_fit(iced::ContentFit::Fill)
                    .into();
                if !self.fixture_mode
                    && matches!(
                        self.workspace_mode,
                        WorkspaceMode::Edit | WorkspaceMode::Annotate
                    )
                {
                    let tool = match self.active_tool {
                        1 => canvas_overlay::Tool::Pen,
                        2 => canvas_overlay::Tool::Highlight,
                        3 => canvas_overlay::Tool::Rectangle,
                        4 => canvas_overlay::Tool::Circle,
                        5 => canvas_overlay::Tool::Line,
                        6 => canvas_overlay::Tool::Arrow,
                        7 => canvas_overlay::Tool::TextBox,
                        8 => canvas_overlay::Tool::Note,
                        9 => canvas_overlay::Tool::Eraser,
                        _ => canvas_overlay::Tool::Select,
                    };
                    let (marks, selected, editing) = self
                        .tabs
                        .get(self.active_tab)
                        .map(|t| {
                            (
                                t.page_marks
                                    .get(&t.page_index)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[]),
                                t.selected_mark,
                                t.editing_mark,
                            )
                        })
                        .unwrap_or((&[], None, None));
                    Stack::new()
                        .push(page)
                        .push(
                            iced::widget::canvas(canvas_overlay::CanvasOverlay {
                                tool,
                                marks,
                                selected,
                                editing,
                                edit_mode: self.workspace_mode == WorkspaceMode::Edit,
                                text_lines: &self.page_text_lines,
                                inline_edit: self.inline_edit.as_ref(),
                                inline_keyboard_active: !self.selected_line_focused,
                                on_action: Message::CanvasAction,
                            })
                            .width(Length::Fixed(page_width))
                            .height(Length::Fixed(page_height)),
                        )
                        .into()
                } else {
                    page
                }
            } else if tab.fixture_cover.is_some() {
                let h = if viewport_height <= 800.0 {
                    (8.0 * tab.zoom_pct as f32).min(viewport_height - 224.0)
                } else {
                    8.0 * tab.zoom_pct as f32
                };
                let w = h * 0.8;
                container(
                    svg(cached_fixture_page_handle(tab.page_index))
                        .width(Length::Fixed(w))
                        .height(Length::Fixed(h))
                        .content_fit(iced::ContentFit::Contain),
                )
                .width(Length::Fixed(w))
                .height(Length::Fixed(h))
                .style(|_| container::Style {
                    background: Some(Background::Color(c(Rgb(253, 252, 249)))),
                    ..container::Style::default()
                })
                .into()
            } else {
                container(text("No document opened").size(16).color(c(p.secondary)))
                    .width(Length::Fixed(page_width))
                    .height(Length::Fixed(800.0))
                    .align_x(Horizontal::Center)
                    .align_y(Vertical::Center)
                    .into()
            }
        } else {
            container(text("No document opened").size(16).color(c(p.secondary)))
                .width(Length::Fixed(page_width))
                .height(Length::Fixed(800.0))
                .align_x(Horizontal::Center)
                .align_y(Vertical::Center)
                .into()
        };

        let paper = container(paper_content).style(|_| container::Style {
            background: Some(Background::Color(Color::WHITE)),
            border: Border {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.16),
                width: 1.0,
                radius: Radius::from(2.0),
            },
            shadow: Shadow::default(),
            ..container::Style::default()
        });

        let tools = [
            ("pointer", "Select"),
            ("pen", "Pen"),
            ("high", "Highlighter"),
            ("box", "Rectangle"),
            ("scan", "Circle / Ellipse"),
            ("minus", "Line"),
            ("send", "Arrow"),
            ("type", "Text"),
            ("comment", "Sticky Note"),
            ("erase", "Eraser"),
        ];
        let mut dock_col = Column::new().spacing(3).align_x(Horizontal::Center);
        for (i, (ic_name, tool_name)) in tools.iter().enumerate() {
            if i == 2 {
                dock_col = dock_col.push(
                    container(Space::new().height(1))
                        .width(Length::Fixed(24.0))
                        .style(move |_| panel_style(p.line)),
                );
            }
            let active = i == self.active_tool;
            let tool_button = button(
                container(svg_icon(
                    ic_name,
                    if active { Rgb(255, 255, 255) } else { p.ink },
                    17.0,
                    false,
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Horizontal::Center)
                .align_y(Vertical::Center),
            )
            .width(Length::Fixed(33.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .style(move |_, status| {
                if active {
                    primary_btn_style(p, status)
                } else {
                    icon_btn_style(p, status)
                }
            })
            .on_press(Message::SelectTool(i));
            dock_col = dock_col.push(tooltip(
                tool_button,
                container(text(*tool_name).size(12).color(c(p.ink)))
                    .padding([4, 8])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(c(p.panel))),
                        border: Border {
                            color: c(p.line),
                            width: 1.0,
                            radius: Radius::from(5.0),
                        },
                        ..container::Style::default()
                    }),
                tooltip::Position::Right,
            ));
        }
        dock_col = dock_col
            .push(
                container(Space::new().height(1))
                    .width(Length::Fixed(24.0))
                    .style(move |_| panel_style(p.line)),
            )
            .push(Space::new().height(4))
            .push(
                container(Space::new().width(16).height(16)).style(|_| container::Style {
                    background: Some(Background::Color(c(Rgb(227, 24, 55)))),
                    border: Border {
                        color: Color::from_rgba(1.0, 1.0, 1.0, 0.4),
                        width: 2.0,
                        radius: Radius::from(8.0),
                    },
                    ..container::Style::default()
                }),
            )
            .push(Space::new().height(4));

        let dock = container(dock_col)
            .padding(6)
            .style(move |_| container::Style {
                background: Some(Background::Color(c(p.panel))),
                border: Border {
                    color: c(p.line),
                    width: 1.0,
                    radius: Radius::from(13.0),
                },
                shadow: Shadow::default(),
                ..container::Style::default()
            });

        Stack::new()
            .push(
                scrollable(
                    container(paper)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Horizontal::Center)
                        .align_y(Vertical::Center)
                        .padding(Padding {
                            top: 24.0,
                            right: 24.0,
                            bottom: 24.0,
                            left: 24.0,
                        })
                        .style(move |_| panel_style(p.stage)),
                )
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .push(
                container(dock)
                    .height(Length::Fill)
                    .padding(pad(0.0, 0.0, 0.0, 15.0))
                    .align_y(Vertical::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_comments_panel(&self, p: Palette) -> Element<'_, Message> {
        let mut threads = Column::new().spacing(12).padding([0, 14]);
        for cm in &self.comments {
            threads = threads.push(
                container(
                    Column::new()
                        .spacing(10)
                        .push(
                            Row::new()
                                .spacing(8)
                                .align_y(Vertical::Center)
                                .push(
                                    container(
                                        text(cm.initials.as_str())
                                            .size(11)
                                            .font(ui_font(Weight::Semibold))
                                            .color(c(Rgb(87, 51, 28))),
                                    )
                                    .width(Length::Fixed(30.0))
                                    .height(Length::Fixed(30.0))
                                    .align_x(Horizontal::Center)
                                    .align_y(Vertical::Center)
                                    .style(|_| {
                                        container::Style {
                                            background: Some(Background::Color(c(Rgb(
                                                246, 196, 172,
                                            )))),
                                            border: Border {
                                                radius: Radius::from(15.0),
                                                ..Border::default()
                                            },
                                            ..container::Style::default()
                                        }
                                    }),
                                )
                                .push(
                                    Column::new()
                                        .push(
                                            text(cm.author.as_str())
                                                .size(13)
                                                .font(ui_font(Weight::Semibold))
                                                .color(c(p.ink)),
                                        )
                                        .push(
                                            text(cm.time.as_str()).size(11).color(c(p.secondary)),
                                        ),
                                )
                                .push(Space::new().width(Length::Fill))
                                .push(svg_icon("check", p.secondary, 15.0, false)),
                        )
                        .push(text(cm.text.as_str()).size(13).color(c(p.ink)))
                        .push(
                            Row::new()
                                .align_y(Vertical::Center)
                                .push(svg_icon("file", p.secondary, 13.0, false))
                                .push(Space::new().width(4))
                                .push(
                                    text(format!("Page {}", cm.page_num))
                                        .size(11)
                                        .color(c(p.secondary)),
                                )
                                .push(Space::new().width(Length::Fill))
                                .push(text("Reply").size(12).color(c(p.secondary))),
                        ),
                )
                .width(Length::Fill)
                .padding(14)
                .style(move |_| container::Style {
                    background: Some(Background::Color(c(p.panel))),
                    border: Border {
                        color: c(p.line),
                        width: 1.0,
                        radius: Radius::from(10.0),
                    },
                    ..container::Style::default()
                }),
            );
        }

        container(
            Column::new()
                .width(Length::Fixed(layout::RIGHT_PANEL_MAX))
                .height(Length::Fill)
                .push(
                    Row::new()
                        .height(Length::Fixed(51.0))
                        .padding(pad(0.0, 12.0, 0.0, 17.0))
                        .spacing(8)
                        .align_y(Vertical::Center)
                        .push(
                            text("Comments")
                                .size(14)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(
                            container(
                                text(format!("{}", self.comments.len()))
                                    .size(11)
                                    .color(c(p.secondary)),
                            )
                            .padding([2, 6])
                            .style(move |_| container::Style {
                                background: Some(Background::Color(c(p.hover))),
                                border: Border {
                                    radius: Radius::from(5.0),
                                    ..Border::default()
                                },
                                ..container::Style::default()
                            }),
                        )
                        .push(Space::new().width(Length::Fill))
                        .push(
                            button(svg_icon("close", p.secondary, 15.0, false))
                                .style(move |_, status| icon_btn_style(p, status))
                                .on_press(Message::ToggleComments),
                        ),
                )
                .push(
                    Row::new()
                        .padding(pad(0.0, 14.0, 12.0, 14.0))
                        .spacing(6)
                        .push(
                            container(text("All").size(12).color(c(p.ink)))
                                .padding([4, 8])
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(c(p.hover))),
                                    border: Border {
                                        radius: Radius::from(6.0),
                                        ..Border::default()
                                    },
                                    ..container::Style::default()
                                }),
                        )
                        .push(text("This page").size(12).color(c(p.secondary)))
                        .push(text("Resolved").size(12).color(c(p.secondary))),
                )
                .push(threads)
                .push(Space::new().height(Length::Fill))
                .push(
                    container(
                        Column::new()
                            .spacing(10)
                            .push(
                                text_input("Add a commentâ€¦", &self.comment_draft)
                                    .on_input(Message::CommentDraftChanged)
                                    .on_submit(Message::PostComment)
                                    .padding(6),
                            )
                            .push(
                                Row::new()
                                    .align_y(Vertical::Center)
                                    .push(
                                        text(format!(
                                            "Page {}",
                                            self.tabs
                                                .get(self.active_tab)
                                                .map_or(1, |t| t.page_index + 1)
                                        ))
                                        .size(11)
                                        .color(c(p.secondary)),
                                    )
                                    .push(Space::new().width(Length::Fill))
                                    .push(
                                        button(
                                            container(svg_icon(
                                                "send",
                                                Rgb(255, 255, 255),
                                                14.0,
                                                false,
                                            ))
                                            .width(Length::Fixed(30.0))
                                            .height(Length::Fixed(28.0))
                                            .align_x(Horizontal::Center)
                                            .align_y(Vertical::Center),
                                        )
                                        .padding(0)
                                        .style(move |_, status| primary_btn_style(p, status))
                                        .on_press(Message::PostComment),
                                    ),
                            ),
                    )
                    .padding(10)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(c(p.raised))),
                        border: Border {
                            color: c(p.line),
                            width: 1.0,
                            radius: Radius::from(10.0),
                        },
                        ..container::Style::default()
                    }),
                )
                .padding(pad(0.0, 0.0, 14.0, 0.0)),
        )
        .height(Length::Fill)
        .style(move |_| panel_style(p.panel))
        .into()
    }

    fn view_inspector(&self, p: Palette) -> Element<'_, Message> {
        let title = match self.workspace_mode {
            WorkspaceMode::Edit => "Edit text",
            WorkspaceMode::Annotate => "Annotate",
            WorkspaceMode::FillAndSign => "Fill & Sign",
            _ => "Inspector",
        };
        if self.workspace_mode == WorkspaceMode::Edit {
            let color_swatches: [[u8; 3]; 6] = [
                [20, 22, 26],
                [100, 104, 116],
                [220, 25, 56],
                [37, 99, 235],
                [22, 163, 74],
                [124, 58, 237],
            ];
            let font_row = Row::new()
                .spacing(6)
                .push(
                    button(centered_child(text("Sans").size(12)))
                        .width(Length::Fill)
                        .height(Length::Fixed(30.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_font_family == 0))
                        .on_press(Message::EditSetFontFamily(0)),
                )
                .push(
                    button(centered_child(text("Serif").size(12)))
                        .width(Length::Fill)
                        .height(Length::Fixed(30.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_font_family == 1))
                        .on_press(Message::EditSetFontFamily(1)),
                )
                .push(
                    button(centered_child(text("Mono").size(12)))
                        .width(Length::Fill)
                        .height(Length::Fixed(30.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_font_family == 2))
                        .on_press(Message::EditSetFontFamily(2)),
                );

            let size_style_row = Row::new()
                .spacing(6)
                .align_y(Vertical::Center)
                .push(
                    button(centered_child(text("−").size(14)))
                        .width(Length::Fixed(30.0))
                        .height(Length::Fixed(30.0))
                        .style(move |_, status| outline_btn_style(p, status))
                        .on_press(Message::EditFontSizeDec),
                )
                .push(
                    container(
                        text(format!("{} pt", self.edit_font_size))
                            .size(12)
                            .color(c(p.ink)),
                    )
                    .width(Length::Fixed(48.0))
                    .align_x(Horizontal::Center),
                )
                .push(
                    button(centered_child(text("+").size(14)))
                        .width(Length::Fixed(30.0))
                        .height(Length::Fixed(30.0))
                        .style(move |_, status| outline_btn_style(p, status))
                        .on_press(Message::EditFontSizeInc),
                )
                .push(Space::new().width(Length::Fill))
                .push(
                    button(centered_child(
                        text("B").size(12).font(ui_font(Weight::Bold)),
                    ))
                    .width(Length::Fixed(30.0))
                    .height(Length::Fixed(30.0))
                    .style(move |_, _| toggle_btn_style(p, self.edit_bold))
                    .on_press(Message::EditToggleBold),
                )
                .push(
                    button(centered_child(text("I").size(12)))
                        .width(Length::Fixed(30.0))
                        .height(Length::Fixed(30.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_italic))
                        .on_press(Message::EditToggleItalic),
                )
                .push(
                    button(centered_child(text("U").size(12)))
                        .width(Length::Fixed(30.0))
                        .height(Length::Fixed(30.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_underline))
                        .on_press(Message::EditToggleUnderline),
                );

            let align_row = Row::new()
                .spacing(6)
                .push(
                    button(centered_child(text("Left").size(11.5)))
                        .width(Length::Fill)
                        .height(Length::Fixed(28.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_align == 0))
                        .on_press(Message::EditSetAlign(0)),
                )
                .push(
                    button(centered_child(text("Center").size(11.5)))
                        .width(Length::Fill)
                        .height(Length::Fixed(28.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_align == 1))
                        .on_press(Message::EditSetAlign(1)),
                )
                .push(
                    button(centered_child(text("Right").size(11.5)))
                        .width(Length::Fill)
                        .height(Length::Fixed(28.0))
                        .style(move |_, _| toggle_btn_style(p, self.edit_align == 2))
                        .on_press(Message::EditSetAlign(2)),
                );

            let mut swatch_row = Row::new().spacing(8).align_y(Vertical::Center);
            for (idx, rgb) in color_swatches.into_iter().enumerate() {
                let selected = self.edit_color_idx == idx;
                swatch_row = swatch_row.push(
                    button(Space::new().width(22).height(22))
                        .padding(0)
                        .width(Length::Fixed(26.0))
                        .height(Length::Fixed(26.0))
                        .style(move |_, _| button::Style {
                            background: Some(Background::Color(Color::from_rgb8(
                                rgb[0], rgb[1], rgb[2],
                            ))),
                            border: Border {
                                color: if selected { c(p.accent) } else { c(p.line) },
                                width: if selected { 2.5 } else { 1.0 },
                                radius: Radius::from(13.0),
                            },
                            ..button::Style::default()
                        })
                        .on_press(Message::EditSetColor(idx)),
                );
            }

            let inline_controls: Element<'_, Message> = if self.inline_edit.is_some() {
                Row::new()
                    .spacing(6)
                    .push(
                        button(centered_child(
                            text("Apply on-page edit")
                                .size(12.5)
                                .font(ui_font(Weight::Semibold))
                                .color(Color::WHITE),
                        ))
                        .width(Length::Fill)
                        .height(Length::Fixed(32.0))
                        .style(move |_, status| primary_btn_style(p, status))
                        .on_press(Message::CommitInlineEdit),
                    )
                    .push(
                        button(centered_child(text("Cancel").size(12).color(c(p.ink))))
                            .width(Length::Fixed(72.0))
                            .height(Length::Fixed(32.0))
                            .style(move |_, status| outline_btn_style(p, status))
                            .on_press(Message::CancelInlineEdit),
                    )
                    .into()
            } else {
                Space::new().height(0).into()
            };

            let filter_lower = self.font_filter.trim().to_ascii_lowercase();
            let mut pc_font_list = Column::new().spacing(2);
            pc_font_list = pc_font_list.push(
                button(
                    text("PDF Default (Sans / Serif / Mono)")
                        .size(11.5)
                        .color(c(if self.selected_pc_font.is_none() {
                            p.accent
                        } else {
                            p.ink
                        })),
                )
                .width(Length::Fill)
                .padding([4, 6])
                .style(move |_, _| toggle_btn_style(p, self.selected_pc_font.is_none()))
                .on_press(Message::EditSelectPcFont(None)),
            );
            for family in self
                .installed_fonts
                .iter()
                .filter(|f| {
                    filter_lower.is_empty() || f.to_ascii_lowercase().contains(&filter_lower)
                })
                .take(80)
            {
                let active = self.selected_pc_font.as_deref() == Some(family.as_str());
                pc_font_list = pc_font_list.push(
                    button(text(family.as_str()).size(11.5).color(c(if active {
                        p.accent
                    } else {
                        p.ink
                    })))
                    .width(Length::Fill)
                    .padding([4, 6])
                    .style(move |_, _| toggle_btn_style(p, active))
                    .on_press(Message::EditSelectPcFont(Some(family.clone()))),
                );
            }

            let editor_col = Column::new()
                .spacing(6)
                .push(
                    text("Click any outlined line on the page to edit it in place.")
                        .size(11.0)
                        .color(c(p.secondary)),
                )
                .push(inline_controls)
                .push(text("Font family").size(11.5).color(c(p.secondary)))
                .push(font_row)
                .push(
                    text(match self.selected_pc_font.as_deref() {
                        Some(name) => format!("PC font: {name}"),
                        None => format!("Installed PC fonts ({})", self.installed_fonts.len()),
                    })
                    .size(11.5)
                    .color(c(p.secondary)),
                )
                .push(
                    text_input("Search installed PC fonts…", &self.font_filter)
                        .on_input(Message::EditFontFilterChanged)
                        .padding([5, 8])
                        .size(11.5),
                )
                .push(
                    container(scrollable(pc_font_list).height(Length::Fixed(110.0)))
                        .width(Length::Fill)
                        .padding(4)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(c(p.raised))),
                            border: Border {
                                color: c(p.line),
                                width: 1.0,
                                radius: Radius::from(8.0),
                            },
                            ..container::Style::default()
                        }),
                )
                .push(
                    text("Size & style (Bold / Italic / Underline)")
                        .size(11.5)
                        .color(c(p.secondary)),
                )
                .push(size_style_row)
                .push(text("Alignment").size(11.5).color(c(p.secondary)))
                .push(align_row)
                .push(text("Text color").size(11.5).color(c(p.secondary)))
                .push(swatch_row)
                .push(h_divider(p))
                .push(
                    text("Find & replace")
                        .size(12)
                        .font(ui_font(Weight::Semibold))
                        .color(c(p.ink)),
                )
                .push(
                    text_input("Find text on page…", &self.edit_find)
                        .on_input(Message::EditFindChanged)
                        .padding([6, 8])
                        .size(12),
                )
                .push(
                    text_input("Replace with…", &self.edit_replace)
                        .on_input(Message::EditReplaceChanged)
                        .padding([6, 8])
                        .size(12),
                )
                .push(
                    button(centered_child(
                        text("Replace text").size(12.5).color(c(p.ink)),
                    ))
                    .width(Length::Fill)
                    .height(Length::Fixed(32.0))
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::ReplacePageTextEdit),
                )
                .push(h_divider(p))
                .push(
                    Row::new()
                        .align_y(Vertical::Center)
                        .push(
                            text("Selected text")
                                .size(12)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(Space::new().width(Length::Fill))
                        .push(
                            button(text("Reload lines").size(11.5).color(c(p.accent)))
                                .padding([2, 6])
                                .style(move |_, _| transparent_btn_style(p.accent))
                                .on_press(Message::LoadPageTextToEditor),
                        ),
                )
                .push(if let Some(inline) = &self.inline_edit {
                    let max_insp = (self.viewport_width * 0.48).clamp(260.0, 560.0);
                    let eff_insp_w = self.inspector_width.clamp(240.0, max_insp);
                    let wrap_w = (eff_insp_w - 44.0).max(120.0);
                    let line_count = canvas_overlay::wrap_text_lines(&inline.text, wrap_w, 12.5)
                        .len()
                        .max(1);
                    let editor_h = (line_count as f32 * 19.0 + 18.0).clamp(38.0, 240.0);
                    Element::from(
                        Column::new()
                            .spacing(6)
                            .push(
                                text_editor(&self.selected_line_content)
                                    .placeholder("Edit selected text…")
                                    .on_action(Message::SelectedLineEditorAction)
                                    .height(Length::Fixed(editor_h))
                                    .size(12.5),
                            )
                            .push(
                                Row::new()
                                    .spacing(6)
                                    .push(
                                        button(centered_child(
                                            text("Apply change")
                                                .size(12.5)
                                                .font(ui_font(Weight::Semibold))
                                                .color(Color::WHITE),
                                        ))
                                        .width(Length::Fill)
                                        .height(Length::Fixed(32.0))
                                        .style(move |_, status| primary_btn_style(p, status))
                                        .on_press(Message::CommitInlineEdit),
                                    )
                                    .push(
                                        button(centered_child(
                                            text("Cancel").size(12).color(c(p.ink)),
                                        ))
                                        .width(Length::Fixed(72.0))
                                        .height(Length::Fixed(32.0))
                                        .style(move |_, status| outline_btn_style(p, status))
                                        .on_press(Message::CancelInlineEdit),
                                    ),
                            ),
                    )
                } else {
                    Element::from(
                        container(
                            text("Click any outlined line on the page to edit it in place. Only that line changes — the rest of the page stays untouched.")
                                .size(11.5)
                                .color(c(p.secondary)),
                        )
                        .width(Length::Fill)
                        .padding(10)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(c(p.raised))),
                            border: Border {
                                color: c(p.line),
                                width: 1.0,
                                radius: Radius::from(8.0),
                            },
                            ..container::Style::default()
                        }),
                    )
                })
                .push(
                    button(centered_child(
                        text("Insert as text box").size(12.5).color(c(p.ink)),
                    ))
                    .width(Length::Fill)
                    .height(Length::Fixed(32.0))
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::InsertTextBox),
                )
                .push(
                    Row::new()
                        .spacing(8)
                        .push(
                            button(centered_child(text("Undo").size(12).color(c(p.ink))))
                                .width(Length::Fill)
                                .height(Length::Fixed(30.0))
                                .style(move |_, status| outline_btn_style(p, status))
                                .on_press(Message::UndoEdit),
                        )
                        .push(
                            button(centered_child(text("Redo").size(12).color(c(p.ink))))
                                .width(Length::Fill)
                                .height(Length::Fixed(30.0))
                                .style(move |_, status| outline_btn_style(p, status))
                                .on_press(Message::RedoEdit),
                        ),
                );

            let max_insp = (self.viewport_width * 0.48).clamp(260.0, 560.0);
            let eff_insp_w = self.inspector_width.clamp(240.0, max_insp);
            let splitter = iced::widget::canvas(InspectorSplitter {
                line_color: c(p.line),
                accent_color: c(p.accent),
            })
            .width(Length::Fixed(6.0))
            .height(Length::Fill);

            let panel_body = container(
                Column::new()
                    .width(Length::Fixed(eff_insp_w))
                    .height(Length::Fill)
                    .padding(10)
                    .spacing(6)
                    .push(
                        Row::new()
                            .align_y(Vertical::Center)
                            .push(
                                text(title)
                                    .size(17)
                                    .font(ui_font(Weight::Semibold))
                                    .color(c(p.ink)),
                            )
                            .push(Space::new().width(Length::Fill))
                            .push(
                                button(svg_icon("close", p.secondary, 16.0, false))
                                    .style(move |_, status| icon_btn_style(p, status))
                                    .on_press(Message::SetWorkspaceMode(WorkspaceMode::Read)),
                            ),
                    )
                    .push(
                        scrollable(container(editor_col).padding(Padding {
                            top: 0.0,
                            right: 10.0,
                            bottom: 0.0,
                            left: 0.0,
                        }))
                        .height(Length::Fill),
                    ),
            )
            .height(Length::Fill)
            .style(move |_| panel_style(p.panel));

            return Row::new()
                .push(splitter)
                .push(panel_body)
                .height(Length::Fill)
                .into();
        }
        let body = match self.workspace_mode {
            WorkspaceMode::Edit => {
                "Click text on the page to change it. The original layout stays fixed."
            }
            WorkspaceMode::Annotate => "Choose a tool, then mark the page.",
            WorkspaceMode::FillAndSign => {
                "Place a visual signature or fill in details. No certificate is created."
            }
            _ => "",
        };
        let form_actions: Element<'_, Message> =
            if self.workspace_mode == WorkspaceMode::FillAndSign {
                Row::new()
                    .spacing(8)
                    .push(
                        button(text("Validate required fields").size(12).color(c(p.ink)))
                            .padding([7, 9])
                            .style(move |_, status| outline_btn_style(p, status))
                            .on_press(Message::ValidateRequiredFields),
                    )
                    .push(
                        button(text("Reset fields").size(12).color(c(p.ink)))
                            .padding([7, 9])
                            .style(move |_, status| outline_btn_style(p, status))
                            .on_press(Message::ResetFormFields),
                    )
                    .into()
            } else {
                Space::new().into()
            };
        container(
            Column::new()
                .width(Length::Fixed(layout::INSPECTOR_WIDTH))
                .height(Length::Fill)
                .padding(16)
                .spacing(12)
                .push(
                    Row::new()
                        .align_y(Vertical::Center)
                        .push(
                            text(title)
                                .size(19)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(Space::new().width(Length::Fill))
                        .push(
                            button(svg_icon("close", p.secondary, 16.0, false))
                                .style(move |_, status| icon_btn_style(p, status))
                                .on_press(Message::SetWorkspaceMode(WorkspaceMode::Read)),
                        ),
                )
                .push(text(body).size(13).color(c(p.secondary)))
                .push(if self.workspace_mode == WorkspaceMode::Edit {
                    button(text("Insert text box").size(13).color(c(p.ink)))
                        .padding([8, 12])
                        .style(move |_, status| outline_btn_style(p, status))
                        .on_press(Message::InsertTextBox)
                } else {
                    button(text("Add page numbers").size(13).color(c(p.ink)))
                        .padding([8, 12])
                        .style(move |_, status| outline_btn_style(p, status))
                        .on_press(Message::AddPageNumbers)
                })
                .push(form_actions),
        )
        .height(Length::Fill)
        .style(move |_| panel_style(p.panel))
        .into()
    }

    fn view_organize_grid(&self, p: Palette) -> Element<'_, Message> {
        let total = self
            .tabs
            .get(self.active_tab)
            .map_or(1, |t| t.page_count.max(1));
        let fixture_labels = [
            "1 · Cover",
            "2 · Overview",
            "3 · The Identity",
            "4 · Clear space",
            "5 · Color system",
            "6 · Typography",
            "7 · Applications",
            "8 · Delivery",
        ];
        let mut pages = Column::new().spacing(24).padding([28, 28]);
        for chunk_start in (0..total).step_by(8) {
            let mut row = Row::new().spacing(24).align_y(Vertical::Top);
            for i in chunk_start..(chunk_start + 8).min(total) {
                let active = i == 0;
                let label = if self.fixture_mode {
                    fixture_labels.get(i).copied().unwrap_or("").to_string()
                } else {
                    (i + 1).to_string()
                };
                let preview: Element<'_, Message> = if self.fixture_mode {
                    svg(cached_fixture_page_handle(i))
                        .width(Length::Fill)
                        .height(Length::Fixed(194.0))
                        .content_fit(iced::ContentFit::Contain)
                        .into()
                } else {
                    container(text(label.clone()).size(13).color(c(p.secondary)))
                        .width(Length::Fill)
                        .height(Length::Fixed(194.0))
                        .align_x(Horizontal::Center)
                        .align_y(Vertical::Center)
                        .into()
                };
                let badge: Element<'_, Message> = if active {
                    container(svg_icon("check", Rgb(255, 255, 255), 12.0, false))
                        .width(Length::Fixed(22.0))
                        .height(Length::Fixed(22.0))
                        .align_x(Horizontal::Center)
                        .align_y(Vertical::Center)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(c(p.accent))),
                            border: Border {
                                radius: Radius::from(11.0),
                                ..Border::default()
                            },
                            ..container::Style::default()
                        })
                        .into()
                } else {
                    Space::new().into()
                };
                row = row.push(
                    container(
                        Stack::new()
                            .push(
                                container(
                                    Column::new()
                                        .spacing(10)
                                        .align_x(Horizontal::Center)
                                        .push(preview)
                                        .push(text(label).size(12).color(c(p.ink))),
                                )
                                .width(Length::Fill)
                                .padding(14),
                            )
                            .push(
                                container(badge)
                                    .width(Length::Fill)
                                    .padding([7, 7])
                                    .align_x(Horizontal::Right),
                            ),
                    )
                    .width(Length::Fixed(184.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(c(p.panel))),
                        border: Border {
                            color: if active { c(p.accent) } else { c(p.line) },
                            width: if active { 2.0 } else { 1.0 },
                            radius: Radius::from(8.0),
                        },
                        ..container::Style::default()
                    }),
                );
            }
            pages = pages.push(row);
        }
        let mut actions = Row::new().spacing(8).align_y(Vertical::Center);
        actions = actions
            .push(
                text(format!(
                    "{} selected",
                    if self.select_all_pages {
                        self.tabs
                            .get(self.active_tab)
                            .map_or(1, |tab| tab.page_count)
                    } else {
                        1
                    }
                ))
                .size(13)
                .font(ui_font(Weight::Semibold))
                .color(c(p.ink)),
            )
            .push(
                button(svg_icon("prev", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::MovePageLeft),
            )
            .push(
                button(svg_icon("next", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::MovePageRight),
            )
            .push(
                button(svg_icon("trash", p.ink, 16.0, false))
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(Message::DeleteCurrentPage),
            )
            .push(
                button(text("Duplicate").size(13).color(c(p.ink)))
                    .padding([5, 10])
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::DuplicateCurrentPage),
            )
            .push(
                button(text("Rotate").size(13).color(c(p.ink)))
                    .padding([5, 10])
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::RotateCurrentPage),
            )
            .push(
                button(text("Watermark").size(13).color(c(p.ink)))
                    .padding([5, 10])
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::AddWatermark),
            )
            .push(
                button(text("Page Numbers").size(13).color(c(p.ink)))
                    .padding([5, 10])
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::AddPageNumbers),
            )
            .push(
                button(text("Select all").size(13).color(c(p.ink)))
                    .padding([5, 10])
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::ToggleSelectAllPages),
            )
            .push(
                button(text("Undo").size(13).color(c(p.ink)))
                    .padding([5, 10])
                    .style(move |_, status| outline_btn_style(p, status))
                    .on_press(Message::UndoEdit),
            );
        container(
            Column::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .push(
                    container(
                        actions
                            .padding([0, 18])
                            .push(Space::new().width(Length::Fill))
                            .push(
                                button(
                                    text("Done")
                                        .size(13)
                                        .font(ui_font(Weight::Semibold))
                                        .color(Color::WHITE),
                                )
                                .padding([6, 16])
                                .style(move |_, status| primary_btn_style(p, status))
                                .on_press(Message::SetWorkspaceMode(WorkspaceMode::Read)),
                            ),
                    )
                    .height(Length::Fixed(56.0))
                    .width(Length::Fill)
                    .style(move |_| panel_style(p.panel)),
                )
                .push(scrollable(pages)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| panel_style(p.stage))
        .into()
    }

    fn view_ws_footer(&self, p: Palette) -> Element<'_, Message> {
        let tab = self.tabs.get(self.active_tab);
        let title = tab.map_or("Document", |t| t.title.as_str());
        let section = tab.map_or("", |t| t.section.as_str());
        let pg = tab.map_or(1, |t| t.page_index + 1);
        let total = tab.map_or(1, |t| t.page_count);
        container(
            Row::new()
                .height(Length::Fixed(layout::FOOTER_HEIGHT))
                .padding([0, 15])
                .spacing(10)
                .align_y(Vertical::Center)
                .push(svg_icon("file", p.secondary, 13.0, false))
                .push(
                    text(format!("{title}  ·  {section}"))
                        .size(11.5)
                        .color(c(p.secondary)),
                )
                .push(Space::new().width(Length::Fill))
                .push(
                    text(format!("Page {pg} of {total}"))
                        .size(11.5)
                        .color(c(p.secondary)),
                )
                .push(v_divider(p, 16.0))
                .push(svg_icon("fit", p.secondary, 13.0, false))
                .push(text("Fit page").size(11.5).color(c(p.secondary)))
                .push(Space::new().width(4))
                .push(svg_icon("width", p.secondary, 13.0, false))
                .push(text("Fit width").size(11.5).color(c(p.secondary))),
        )
        .width(Length::Fill)
        .style(move |_| panel_style(p.panel))
        .into()
    }

    fn view_dialog(
        &self,
        p: Palette,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Element<'_, Message> {
        let opacity = self.dialog_transition.value().clamp(0.0, 1.0);
        let dialog = self.dialog_visual;
        let title = match dialog {
            DialogKind::About => "RustBat · Infinity",
            DialogKind::Settings => "Settings",
            DialogKind::CommandPalette => "Search",
            DialogKind::FindInDoc => "Find in document",
            DialogKind::Recovery => "Recovery",
            DialogKind::Batch => "Batch operation",
            DialogKind::Print => "Print",
            DialogKind::Ocr => "Scan & OCR",
            DialogKind::Sign => "Fill & Sign",
            DialogKind::Protect => "Protect document",
            DialogKind::DocumentInfo => "Document information",
            DialogKind::UnsavedChanges => "Unsaved changes",
            DialogKind::None => "",
        };
        let inner: Element<'_, Message> = match dialog {
            DialogKind::About => Column::new()
                .spacing(12)
                .push(
                    container(
                        svg(cached_wordmark_handle(false))
                            .width(Length::Fixed((viewport_width - 100.0).clamp(180.0, 438.0)))
                            .height(Length::Fixed((viewport_width - 100.0).clamp(180.0, 438.0) * 0.233)),
                    )
                    .width(Length::Fill)
                    .padding([45, 26])
                    .align_x(Horizontal::Center)
                    .style(|_| container::Style {
                        background: Some(Background::Color(Color::WHITE)),
                        border: Border { radius: Radius::from(12.0), ..Border::default() },
                        ..container::Style::default()
                    }),
                )
                .push(text("Three curved pages frame a bat in the space between them. Both the symbol and wordmark are editable vectors.").size(13).color(c(p.secondary)))
                .push(text("Version v1.0.0-rc.2 · Apache-2.0 License").size(12).color(c(p.secondary)))
                .push(
                    Row::new()
                        .spacing(8)
                        .push(
                            button(centered_child(text("Save symbol").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE)))
                                .height(Length::Fixed(32.0))
                                .padding([0, 14])
                                .style(move |_, status| primary_btn_style(p, status))
                                .on_press(Message::SaveSymbolSvg),
                        )
                        .push(
                            button(centered_child(text("Save wordmark").size(13).font(ui_font(Weight::Semibold)).color(c(p.ink))))
                                .height(Length::Fixed(32.0))
                                .padding([0, 14])
                                .style(move |_, status| outline_btn_style(p, status))
                                .on_press(Message::SaveWordmarkSvg),
                        ),
                )
                .into(),
            DialogKind::Settings => {
                let row_btn = |icon: &'static str, label: &'static str, hint: &'static str, msg: Message| {
                    button(
                        container(Row::new()
                            .spacing(10)
                            .align_y(Vertical::Center)
                            .push(svg_icon(icon, p.ink, 17.0, false))
                            .push(text(label).size(14).color(c(p.ink)))
                            .push(Space::new().width(Length::Fill))
                            .push(text(hint).size(12).color(c(p.secondary))))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .align_y(Vertical::Center),
                    )
                    .width(Length::Fill)
                    .height(Length::Fixed(36.0))
                    .padding([0, 10])
                    .style(move |_, status| icon_btn_style(p, status))
                    .on_press(msg)
                };
                Column::new()
                    .spacing(8)
                    .push(row_btn(if self.is_dark() { "sun" } else { "moon" }, "Switch appearance", match self.theme { ThemeMode::Light => "Light", ThemeMode::Dark => "Dark", ThemeMode::Oled => "OLED" }, Message::ToggleTheme))
                    .push(row_btn("settings", "Reduce motion", if self.reduce_motion { "On" } else { "Off" }, Message::ToggleReduceMotion))
                    .push(row_btn("save", "Save editable workspace", "", Message::SaveDocumentAs))
                    .push(row_btn("star", "Logo and brand", "", Message::OpenDialog(DialogKind::About)))
                    .push(row_btn("help", "Prototype guide", "", Message::OpenDialog(DialogKind::About)))
                    .into()
            }
            DialogKind::CommandPalette => {
                let mut cmds: Vec<CommandItem> = QUICK_ACTIONS
                    .iter()
                    .map(|a| CommandItem {
                        id: a.label.to_string(),
                        title: a.label.to_string(),
                        category: "Tool".into(),
                        shortcut: None,
                    })
                    .collect();
                for item in &self.library {
                    cmds.push(CommandItem {
                        id: item.title.clone(),
                        title: item.title.clone(),
                        category: "Document".into(),
                        shortcut: None,
                    });
                }
                let ranked = rank_commands(&self.search_query, &cmds);
                let mut list = Column::new().spacing(4);
                for (cmd, _score) in ranked.into_iter().take(8) {
                    list = list.push(
                        button(
                            Row::new()
                                .push(text(cmd.title.clone()).size(13).color(c(p.ink)))
                                .push(Space::new().width(Length::Fill))
                                .push(text(cmd.category.clone()).size(11).color(c(p.secondary))),
                        )
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(move |_, status| icon_btn_style(p, status))
                        .on_press(Message::CloseDialog),
                    );
                }
                Column::new()
                    .spacing(12)
                    .push(
                        text_input("Find a document or toolâ€¦", &self.search_query)
                            .on_input(Message::SearchQueryChanged)
                            .padding(10),
                    )
                    .push(list)
                    .into()
            }
            DialogKind::FindInDoc => {
                let mut hits = Column::new().spacing(4);
                for (page_idx, snippet) in self.search_results.iter().take(10) {
                    let target = *page_idx;
                    hits = hits.push(
                        button(
                            Row::new()
                                .spacing(8)
                                .push(text(format!("P{}", target + 1)).size(12).color(c(p.accent)))
                                .push(text(snippet.clone()).size(12).color(c(p.ink))),
                        )
                        .width(Length::Fill)
                        .padding([6, 8])
                        .style(move |_, status| icon_btn_style(p, status))
                        .on_press(Message::JumpToPage(target)),
                    );
                }
                let mut content = Column::new()
                    .spacing(10)
                    .push(
                        text_input("Search document textâ€¦", &self.search_query)
                            .on_input(Message::SearchQueryChanged)
                            .padding(10),
                    )
                    .push(
                        Row::new()
                            .spacing(6)
                            .push(button(text("Aa").size(12)).padding([4, 8]).style(move |_, _| toggle_btn_style(p, self.search_case_sensitive)).on_press(Message::ToggleSearchCase))
                            .push(button(text("Word").size(12)).padding([4, 8]).style(move |_, _| toggle_btn_style(p, self.search_whole_word)).on_press(Message::ToggleSearchWholeWord))
                            .push(button(text("Regex").size(12)).padding([4, 8]).style(move |_, _| toggle_btn_style(p, self.search_regex)).on_press(Message::ToggleSearchRegex))
                            .push(Space::new().width(Length::Fill))
                            .push(text(format!("{} matches", self.search_results.len())).size(12).color(c(p.secondary))),
                    )
                    .push(hits);
                if let Some(error) = &self.search_error {
                    content = content.push(text(error).size(12).color(c(p.accent)));
                }
                content.into()
            }
            DialogKind::Recovery => {
                let mut snapshots = Column::new().spacing(8);
                for id in &self.recovery_snapshot_ids {
                    let restore_id = id.clone();
                    let discard_id = id.clone();
                    snapshots = snapshots.push(Row::new().spacing(8).align_y(Vertical::Center)
                        .push(text(id).size(12).color(c(p.ink)).width(Length::Fill))
                        .push(button(text("Restore").size(12).color(Color::WHITE)).padding([6, 9]).style(move |_, status| primary_btn_style(p, status)).on_press(Message::RestoreRecoverySnapshot(restore_id)))
                        .push(button(text("Discard").size(12).color(c(p.ink))).padding([6, 9]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::DiscardRecoverySnapshot(discard_id))));
                }
                if self.recovery_snapshot_ids.is_empty() {
                    snapshots = snapshots.push(text("No recovery snapshots are available.").size(13).color(c(p.secondary)));
                }
                snapshots.into()
            },
            DialogKind::Batch => Column::new()
                .spacing(10)
                .push(text("Apply an operation to the selected documents.").size(13).color(c(p.secondary)))
                .push(
                    button(text("Run batch operation").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE))
                        .padding([8, 12])
                        .style(move |_, status| primary_btn_style(p, status))
                        .on_press(Message::RunBatchOperation),
                )
                .into(),
            DialogKind::Print => Column::new()
                .spacing(10)
                .push(text("Prepare the open document for printing.").size(13).color(c(p.secondary)))
                .push(
                    button(text(format!("Printer: {}", self.available_printers.get(self.selected_printer_idx).map_or("No printer selected", String::as_str))).size(13).color(c(p.ink)))
                        .width(Length::Fill)
                        .padding([8, 12])
                        .style(move |_, status| outline_btn_style(p, status))
                        .on_press(Message::CyclePrinter),
                )
                .push(
                    Row::new()
                        .spacing(8)
                        .align_y(Vertical::Center)
                        .push(text("Copies").size(13).color(c(p.ink)))
                        .push(Space::new().width(Length::Fill))
                        .push(button(text("−").size(15)).padding([3, 10]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::PrintCopiesDec))
                        .push(text(self.print_copies.to_string()).size(13).color(c(p.ink)))
                        .push(button(text("+").size(15)).padding([3, 10]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::PrintCopiesInc)),
                )
                .push(
                    Row::new()
                        .spacing(6)
                        .push(button(text("Landscape").size(12)).padding([6, 9]).style(move |_, _| toggle_btn_style(p, self.print_landscape)).on_press(Message::TogglePrintLandscape))
                        .push(button(text("Grayscale").size(12)).padding([6, 9]).style(move |_, _| toggle_btn_style(p, self.print_grayscale)).on_press(Message::TogglePrintGrayscale))
                        .push(button(text("Current page").size(12)).padding([6, 9]).style(move |_, _| toggle_btn_style(p, self.print_current_page_only)).on_press(Message::TogglePrintCurrentPage)),
                )
                .push(
                    Row::new()
                        .spacing(6)
                        .push(
                            button(
                                text(format!(
                                    "Paper: {}",
                                    match self.print_paper_size_idx {
                                        1 => "Legal",
                                        2 => "A4",
                                        3 => "A3",
                                        _ => "Letter",
                                    }
                                ))
                                .size(12)
                                .color(c(p.ink)),
                            )
                            .padding([6, 9])
                            .style(move |_, status| outline_btn_style(p, status))
                            .on_press(Message::CyclePrintPaperSize),
                        )
                        .push(
                            button(
                                text(format!(
                                    "Duplex: {}",
                                    match self.print_duplex_mode_idx {
                                        1 => "Long edge",
                                        2 => "Short edge",
                                        _ => "Simplex",
                                    }
                                ))
                                .size(12)
                                .color(c(p.ink)),
                            )
                            .padding([6, 9])
                            .style(move |_, status| outline_btn_style(p, status))
                            .on_press(Message::CyclePrintDuplexMode),
                        ),
                )
                .push(
                    text_input("Pages (e.g. All or 1-3,5)", &self.print_page_range)
                        .on_input(Message::PrintPageRangeChanged)
                        .padding([6, 9])
                        .size(12),
                )
                .push(
                    button(text("Print document").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE))
                        .padding([8, 12])
                        .style(move |_, status| primary_btn_style(p, status))
                        .on_press(Message::ExecuteNativePrint),
                )
                .into(),
            DialogKind::Ocr => Column::new()
                .spacing(10)
                .push(text("Choose local OCR models to recognize text on the current page.").size(13).color(c(p.secondary)))
                .push(button(text(format!("Detection model: {}", self.ocr_detection_model.as_ref().and_then(|path| path.file_name()).and_then(|name| name.to_str()).unwrap_or("Not selected"))).size(12).color(c(p.ink))).width(Length::Fill).padding([8, 10]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::PickOcrDetectionModel))
                .push(button(text(format!("Recognition model: {}", self.ocr_recognition_model.as_ref().and_then(|path| path.file_name()).and_then(|name| name.to_str()).unwrap_or("Not selected"))).size(12).color(c(p.ink))).width(Length::Fill).padding([8, 10]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::PickOcrRecognitionModel))
                .push(text(&self.ocr_status).size(12).color(c(p.secondary)))
                .push(button(text("Run OCR on current page").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE)).padding([8, 12]).style(move |_, status| primary_btn_style(p, status)).on_press(Message::RunOcrCurrentPage))
                .into(),
            DialogKind::Sign => Column::new()
                .spacing(10)
                .push(text(format!("Windows certificates available: {}", self.windows_cert_count)).size(13).color(c(p.secondary)))
                .push(text("Windows certificate store details").size(12).font(ui_font(Weight::Semibold)).color(c(p.ink)))
                .push(text(if self.windows_cert_details.is_empty() { "No certificate details available.".to_string() } else { self.windows_cert_details.iter().take(8).map(|cert| format!("{} — issuer: {}; private key: {}; {}", cert.subject, cert.issuer, if cert.has_private_key { "available" } else { "not available" }, if cert.expired { "Expired" } else { "Current validity period" })).collect::<Vec<_>>().join("\n") }).size(11).color(c(p.secondary)))
                .push(text(&self.signature_status).size(12).color(c(p.ink)))
                .push(button(text("Sign PDF with key and certificate").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE)).padding([8, 12]).style(move |_, status| primary_btn_style(p, status)).on_press(Message::SignPdfWithKeyAndCert))
                .push(button(text("Verify active PDF signature").size(13).color(c(p.ink))).padding([8, 12]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::VerifyActivePdfSignature))
                .into(),
            DialogKind::Protect => {
                let status = if let Some(report) = &self.security_summary {
                    Column::new()
                        .spacing(6)
                        .push(text(format!("Encryption: {}", if report.encrypted { "Encrypted" } else { "Not encrypted" })).size(13).color(c(p.ink)))
                        .push(text(format!("XMP metadata stream: {}", if report.has_metadata_stream { "Present" } else { "Not detected" })).size(13).color(c(p.ink)))
                        .push(text(format!("JavaScript actions: {}", if report.has_javascript { "Present" } else { "Not detected" })).size(13).color(c(p.ink)))
                        .push(text(format!("Launch actions: {}", if report.has_launch_action { "Present" } else { "Not detected" })).size(13).color(c(p.ink)))
                        .push(text(format!("Embedded files: {}", if report.has_embedded_files { "Present" } else { "Not detected" })).size(13).color(c(p.ink)))
                } else {
                    Column::new().push(text("Open a PDF to inspect its security status.").size(13).color(c(p.secondary)))
                };
                Column::new()
                    .spacing(10)
                    .push(text("Security inspection for the active PDF").size(13).color(c(p.secondary)))
                    .push(status)
                    .push(text_input("User password", &self.user_password).secure(true).on_input(Message::ProtectUserPasswordChanged).padding([7, 10]).size(12))
                    .push(text_input("Owner password", &self.owner_password).secure(true).on_input(Message::ProtectOwnerPasswordChanged).padding([7, 10]).size(12))
                    .push(Row::new().spacing(8)
                        .push(button(text("Encrypt PDF").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE)).padding([8, 12]).style(move |_, status| primary_btn_style(p, status)).on_press(Message::EncryptActivePdf))
                        .push(button(text("Remove encryption").size(13).color(c(p.ink))).padding([8, 12]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::DecryptActivePdf)))
                    .push(Row::new().spacing(8)
                        .push(button(text("Sanitize document").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE)).padding([8, 12]).style(move |_, status| primary_btn_style(p, status)).on_press(Message::SanitizeDocument))
                        .push(button(text("Scrub metadata").size(13).color(c(p.ink))).padding([8, 12]).style(move |_, status| outline_btn_style(p, status)).on_press(Message::ScrubMetadata)))
                    .into()
            }
            DialogKind::DocumentInfo => {
                let info = self.document_info_index.and_then(|idx| self.library.get(idx));
                Column::new().spacing(8)
                    .push(text(format!("Title: {}", info.map_or("Unavailable", |item| item.title.as_str()))).size(13).color(c(p.ink)))
                    .push(text(format!("Collection: {}", info.map_or("Unavailable", |item| item.collection.as_str()))).size(13).color(c(p.ink)))
                    .push(text(format!("Size: {}", info.map_or("Unavailable", |item| item.size_label.as_str()))).size(13).color(c(p.ink)))
                    .push(text(format!("Pages: {}", info.map_or("Unavailable", |item| item.page_label.as_str()))).size(13).color(c(p.ink)))
                    .push(text(format!("Path: {}", info.and_then(|item| item.path.as_ref()).map_or("Fixture document (no local file path)", |path| path.to_str().unwrap_or("Path cannot be displayed")))).size(12).color(c(p.secondary)))
                    .into()
            }
            DialogKind::UnsavedChanges => Column::new()
                .spacing(12)
                .push(text("You have unsaved changes. Would you like to save them before closing?").size(13).color(c(p.secondary)))
                .push(
                    Row::new()
                        .spacing(8)
                        .push(
                            button(centered_child(text("Save now").size(13).font(ui_font(Weight::Semibold)).color(Color::WHITE)))
                                .height(Length::Fixed(34.0))
                                .padding([0, 14])
                                .style(move |_, status| primary_btn_style(p, status))
                                .on_press(Message::SaveAndClosePending),
                        )
                        .push(
                            button(centered_child(text("Discard").size(13).font(ui_font(Weight::Semibold)).color(c(p.ink))))
                                .height(Length::Fixed(34.0))
                                .padding([0, 14])
                                .style(move |_, status| outline_btn_style(p, status))
                                .on_press(Message::DiscardAndClosePending),
                        )
                        .push(
                            button(centered_child(text("Cancel").size(13).color(c(p.ink))))
                                .height(Length::Fixed(34.0))
                                .padding([0, 14])
                                .style(move |_, status| outline_btn_style(p, status))
                                .on_press(Message::CancelPendingClose),
                        ),
                )
                .into(),
            DialogKind::None => Space::new().into(),
        };

        let body: Element<'_, Message> = if dialog == DialogKind::UnsavedChanges {
            inner
        } else {
            scrollable(inner).height(Length::Shrink).into()
        };
        let card_max_w = if dialog == DialogKind::UnsavedChanges {
            420.0
        } else {
            520.0
        };
        let card = container(
            Column::new()
                .spacing(14)
                .push(
                    Row::new()
                        .align_y(Vertical::Center)
                        .push(
                            text(title)
                                .size(18)
                                .font(ui_font(Weight::Semibold))
                                .color(c(p.ink)),
                        )
                        .push(Space::new().width(Length::Fill))
                        .push(
                            button(svg_icon("close", p.secondary, 16.0, false))
                                .style(move |_, status| icon_btn_style(p, status))
                                .on_press(Message::CloseDialog),
                        ),
                )
                .push(body),
        )
        .width(Length::Fixed(
            (viewport_width - 40.0).clamp(280.0, card_max_w),
        ))
        .max_height((viewport_height - 80.0).max(240.0))
        .padding(20)
        .style(move |_| container::Style {
            background: Some(Background::Color(c(p.panel))),
            border: Border {
                color: c(p.line),
                width: 1.0,
                radius: Radius::from(16.0),
            },
            shadow: Shadow::default(),
            ..container::Style::default()
        });

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center)
            .style(move |_| container::Style {
                background: Some(Background::Color(Color::from_rgba(
                    0.0,
                    0.0,
                    0.0,
                    (8.0 / 15.0) * opacity,
                ))),
                ..container::Style::default()
            })
            .into()
    }
}

type IconKey = (&'static str, u8, u8, u8, bool);

fn cached_icon_handle(name: &'static str, color: Rgb, filled: bool) -> svg::Handle {
    static CACHE: OnceLock<Mutex<HashMap<IconKey, svg::Handle>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (name, color.0, color.1, color.2, filled);
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = map.get(&key) {
        return handle.clone();
    }
    let handle = svg::Handle::from_memory(icon_svg(name, color, filled));
    if map.len() < 256 {
        map.insert(key, handle.clone());
    }
    handle
}

fn cached_pdf_badge_handle() -> svg::Handle {
    static HANDLE: OnceLock<svg::Handle> = OnceLock::new();
    HANDLE
        .get_or_init(|| svg::Handle::from_memory(pdf_badge_svg()))
        .clone()
}

fn cached_wordmark_handle(dark: bool) -> svg::Handle {
    static LIGHT_HANDLE: OnceLock<svg::Handle> = OnceLock::new();
    static DARK_HANDLE: OnceLock<svg::Handle> = OnceLock::new();
    let slot = if dark { &DARK_HANDLE } else { &LIGHT_HANDLE };
    slot.get_or_init(|| svg::Handle::from_memory(wordmark_svg(dark)))
        .clone()
}

fn cached_cover_handle(index: usize) -> svg::Handle {
    static CACHE: OnceLock<Mutex<HashMap<usize, svg::Handle>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = map.get(&index) {
        return handle.clone();
    }
    let handle = svg::Handle::from_memory(fixture_cover_svg(index));
    if map.len() < 64 {
        map.insert(index, handle.clone());
    }
    handle
}

fn cached_fixture_page_handle(index: usize) -> svg::Handle {
    static CACHE: OnceLock<Mutex<HashMap<usize, svg::Handle>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = map.get(&index) {
        return handle.clone();
    }
    let handle = svg::Handle::from_memory(fixture_page_svg(index));
    if map.len() < 64 {
        map.insert(index, handle.clone());
    }
    handle
}

fn render_page_thumbnail(bytes: &Arc<Vec<u8>>, page_index: usize) -> Option<image::Handle> {
    let cancel = AtomicBool::new(false);
    PdfRenderer::render_page(Arc::clone(bytes), page_index, 0.28, &cancel)
        .ok()
        .map(|page| image::Handle::from_rgba(page.width, page.height, page.rgba))
}

fn svg_icon<'a>(name: &'static str, color: Rgb, size: f32, filled: bool) -> Element<'a, Message> {
    svg(cached_icon_handle(name, color, filled))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

fn centered_child<'a>(child: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(child)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Center)
        .align_y(Vertical::Center)
        .into()
}

fn h_divider<'a>(p: Palette) -> Element<'a, Message> {
    container(Space::new().height(1))
        .width(Length::Fill)
        .style(move |_| panel_style(p.line))
        .into()
}

fn v_divider<'a>(p: Palette, h: f32) -> Element<'a, Message> {
    container(Space::new().width(1).height(h))
        .style(move |_| panel_style(p.line))
        .into()
}

struct InspectorSplitter {
    line_color: Color,
    accent_color: Color,
}

#[derive(Default)]
struct SplitterState {
    dragging: bool,
    last_x: f32,
}

impl iced::widget::canvas::Program<Message> for InspectorSplitter {
    type State = SplitterState;

    fn update(
        &self,
        state: &mut SplitterState,
        event: &iced::widget::canvas::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<Message>> {
        use iced::mouse;
        use iced::widget::canvas::{Action, Event};
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    state.dragging = true;
                    state.last_x = pos.x + bounds.x;
                    return Some(Action::capture());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.dragging {
                    state.dragging = false;
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.dragging => {
                let dx = position.x - state.last_x;
                state.last_x = position.x;
                if dx.abs() > 0.0 {
                    Some(Action::publish(Message::ResizeInspector(dx)))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &SplitterState,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::Frame;
        let mut frame = Frame::new(renderer, bounds.size());
        let hovered = cursor.is_over(bounds);
        frame.fill_rectangle(
            iced::Point::new(2.5, 0.0),
            iced::Size::new(1.0, bounds.height),
            if state.dragging || hovered {
                self.accent_color
            } else {
                self.line_color
            },
        );
        let grip_y = (bounds.height - 36.0).max(0.0) / 2.0;
        frame.fill_rectangle(
            iced::Point::new(1.5, grip_y),
            iced::Size::new(3.0, 36.0),
            if state.dragging || hovered {
                self.accent_color
            } else {
                self.line_color
            },
        );
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &SplitterState,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        if state.dragging || cursor.is_over(bounds) {
            iced::mouse::Interaction::ResizingHorizontally
        } else {
            iced::mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod motion_tests {
    use super::{DialogKind, Message, RustBatUi};

    #[test]
    fn cached_svg_handles_reuse_stable_ids() {
        let a = super::cached_icon_handle("star", super::Rgb(255, 0, 0), false);
        let b = super::cached_icon_handle("star", super::Rgb(255, 0, 0), false);
        assert_eq!(a.id(), b.id());
        assert_eq!(
            super::cached_pdf_badge_handle().id(),
            super::cached_pdf_badge_handle().id()
        );
        assert_eq!(
            super::cached_wordmark_handle(true).id(),
            super::cached_wordmark_handle(true).id()
        );
        assert_eq!(
            super::cached_cover_handle(0).id(),
            super::cached_cover_handle(0).id()
        );
    }

    #[test]
    fn canvas_marks_survive_toast_and_tool_switch_and_erase() {
        let mut ui = RustBatUi::new_with_parity_fixture();
        ui.fixture_mode = false;
        ui.screen = super::Screen::Workspace;
        ui.update(Message::SelectTool(8));
        ui.update(Message::CanvasAction(
            super::canvas_overlay::CanvasAction::ActivateOrCreateNote(iced::Point::new(
                100.0, 100.0,
            )),
        ));
        ui.update(Message::CanvasAction(
            super::canvas_overlay::CanvasAction::UpdateEditingText(
                super::canvas_overlay::CanvasTextEdit::Char('H'),
            ),
        ));
        ui.update(Message::CanvasAction(
            super::canvas_overlay::CanvasAction::UpdateEditingText(
                super::canvas_overlay::CanvasTextEdit::Char('i'),
            ),
        ));
        // Clear status toast (simulating 3.5s auto-dismiss) and switch to Eraser.
        ui.status_message = None;
        ui.update(Message::SelectTool(9));
        let page = ui.tabs[ui.active_tab].page_index;
        let marks = ui.tabs[ui.active_tab].page_marks.get(&page).unwrap();
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].text, "Hi");
        // Erase anywhere inside the note.
        ui.update(Message::CanvasAction(
            super::canvas_overlay::CanvasAction::EraseAt(iced::Point::new(140.0, 140.0)),
        ));
        assert!(
            ui.tabs[ui.active_tab]
                .page_marks
                .get(&page)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn reduced_motion_completes_transitions_immediately() {
        let mut ui = RustBatUi::new_production();
        ui.reduce_motion = true;
        ui.update(Message::OpenDialog(DialogKind::About));
        assert_eq!(ui.dialog_transition.value(), 1.0);
        assert!(!ui.has_active_animation());
        ui.update(Message::CloseDialog);
        assert_eq!(ui.dialog_transition.value(), 0.0);
        assert!(!ui.has_active_animation());
    }
}
