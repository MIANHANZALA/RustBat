//! Shared design tokens, themes, approved branding SVGs, icons, and motion primitives.

/// A color token stored as an RGB triplet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Convert to a normalized color tuple for UI toolkits.
    #[must_use]
    pub const fn normalized(self) -> (f32, f32, f32) {
        (
            self.0 as f32 / 255.0,
            self.1 as f32 / 255.0,
            self.2 as f32 / 255.0,
        )
    }

    /// Format as lowercase `#rrggbb`.
    #[must_use]
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

/// Core colors sampled from the approved HTML's final (overriding) style block.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub background: Rgb,
    pub stage: Rgb,
    pub panel: Rgb,
    pub raised: Rgb,
    pub line: Rgb,
    pub ink: Rgb,
    pub secondary: Rgb,
    pub accent: Rgb,
    pub tint: Rgb,
    pub hover: Rgb,
    pub primary: Rgb,
    pub primary_hover: Rgb,
    pub star_gold: Rgb,
    pub star_gold_fill: Rgb,
}

pub const LIGHT: Palette = Palette {
    background: Rgb(241, 242, 245),
    stage: Rgb(230, 232, 237),
    panel: Rgb(255, 255, 255),
    raised: Rgb(246, 247, 250),
    line: Rgb(227, 229, 235),
    ink: Rgb(25, 29, 39),
    secondary: Rgb(98, 105, 121),
    accent: Rgb(220, 25, 56),
    tint: Rgb(255, 235, 239),
    hover: Rgb(238, 240, 244),
    primary: Rgb(223, 24, 56),
    primary_hover: Rgb(197, 18, 46),
    star_gold: Rgb(244, 162, 28),
    star_gold_fill: Rgb(255, 186, 55),
};

pub const DARK: Palette = Palette {
    background: Rgb(25, 26, 32),
    stage: Rgb(20, 21, 25),
    panel: Rgb(29, 31, 38),
    raised: Rgb(36, 38, 46),
    line: Rgb(53, 56, 65),
    ink: Rgb(248, 248, 255),
    secondary: Rgb(178, 181, 193),
    accent: Rgb(255, 100, 120),
    tint: Rgb(71, 34, 47),
    hover: Rgb(50, 52, 59),
    primary: Rgb(223, 24, 56),
    primary_hover: Rgb(197, 18, 46),
    star_gold: Rgb(244, 162, 28),
    star_gold_fill: Rgb(255, 186, 55),
};

/// True-black palette for OLED displays, with restrained borders and the requested crimson accent.
pub const OLED: Palette = Palette {
    background: Rgb(0, 0, 0),
    stage: Rgb(0, 0, 0),
    panel: Rgb(0, 0, 0),
    raised: Rgb(14, 14, 16),
    line: Rgb(38, 38, 42),
    ink: Rgb(248, 248, 255),
    secondary: Rgb(178, 181, 193),
    accent: Rgb(255, 100, 120),
    tint: Rgb(44, 20, 26),
    hover: Rgb(28, 28, 32),
    primary: Rgb(255, 100, 120),
    primary_hover: Rgb(230, 76, 98),
    star_gold: Rgb(244, 162, 28),
    star_gold_fill: Rgb(255, 186, 55),
};

/// Spacing and control sizing shared by density-aware native components.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DensityTokens {
    pub control_height: f32,
    pub row_height: f32,
    pub panel_padding: f32,
    pub item_gap: f32,
}

pub const COMFORTABLE: DensityTokens = DensityTokens {
    control_height: 40.0,
    row_height: 44.0,
    panel_padding: 20.0,
    item_gap: 12.0,
};

pub const COMPACT: DensityTokens = DensityTokens {
    control_height: 32.0,
    row_height: 36.0,
    panel_padding: 14.0,
    item_gap: 8.0,
};

pub mod layout {
    pub const SIDEBAR_MAX: f32 = 264.0;
    pub const SIDEBAR_MIN: f32 = 210.0;
    pub const HEADER_HEIGHT: f32 = 48.0;
    pub const NAV_HEIGHT: f32 = 52.0;
    pub const MODEBAR_HEIGHT: f32 = 43.0;
    pub const RAIL_WIDTH: f32 = 51.0;
    pub const LEFT_PANEL_WIDTH: f32 = 182.0;
    pub const RIGHT_PANEL_MIN: f32 = 272.0;
    pub const RIGHT_PANEL_MAX: f32 = 332.0;
    pub const INSPECTOR_WIDTH: f32 = 256.0;
    pub const FOOTER_HEIGHT: f32 = 29.0;
    pub const SEARCH_HEIGHT: f32 = 76.0;
    pub const CONTENT_GUTTER: f32 = 58.0;
    /// Native home scroll viewport reservation measured against the HTML right gutter (16 px at 150% DPI).
    pub const HOME_SCROLLBAR_RESERVATION: f32 = 10.666_667;
    pub const CONTENT_MAX_WIDTH: f32 = 1640.0;
    pub const TILE_HEIGHT: f32 = 72.0;
    pub const TILE_GAP: f32 = 12.0;
    pub const SHELF_GAP: f32 = 26.0;
    pub const HOME_COVER_ASPECT_RATIO: f32 = 1.66;
    /// CSS `.section` bottom margin after the 26px h2 line box, adjusted for Iced's line box.
    pub const HOME_SHELF_TOP_GAP: f32 = 12.33;
}

pub mod motion {
    use std::time::Duration;

    pub const TICK: Duration = Duration::from_nanos(4_166_667); // 240 Hz
    pub const BUTTON_HOVER: Duration = Duration::from_millis(170);
    pub const BUTTON_ACTIVE: Duration = Duration::from_millis(160);
    pub const TAB_IN: Duration = Duration::from_millis(180);
    pub const PANEL_SLIDE: Duration = Duration::from_millis(220);
    pub const THEME_SWITCH: Duration = Duration::from_millis(210);
    pub const CARD_ARRIVE: Duration = Duration::from_millis(420);
    pub const CARD_STAGGER: Duration = Duration::from_millis(42);
    pub const LOGO_WING: Duration = Duration::from_millis(500);
    pub const COVER_HOVER_SCALE: f32 = 1.045;

    /// Smooth cubic ease-out curve matching CSS `cubic-bezier(0.2, 0.8, 0.2, 1)`.
    #[must_use]
    pub fn ease_out_cubic(t: f32) -> f32 {
        let clamped = t.clamp(0.0, 1.0);
        1.0 - (1.0 - clamped).powi(3)
    }

    /// Lightweight elapsed-time transition tracker. Never triggers redraws once complete.
    #[derive(Debug, Clone, Copy)]
    pub struct Transition {
        pub from: f32,
        pub to: f32,
        pub elapsed: Duration,
        pub duration: Duration,
    }

    impl Transition {
        #[must_use]
        pub const fn idle(value: f32) -> Self {
            Self {
                from: value,
                to: value,
                elapsed: Duration::ZERO,
                duration: Duration::ZERO,
            }
        }

        #[must_use]
        pub fn start(current: f32, target: f32, duration: Duration, reduce_motion: bool) -> Self {
            if reduce_motion || duration.is_zero() || (current - target).abs() < f32::EPSILON {
                return Self::idle(target);
            }
            Self {
                from: current,
                to: target,
                elapsed: Duration::ZERO,
                duration,
            }
        }

        pub fn advance(&mut self, dt: Duration) -> bool {
            if !self.is_active() {
                return false;
            }
            self.elapsed = self.elapsed.saturating_add(dt).min(self.duration);
            self.is_active()
        }

        #[must_use]
        pub fn is_active(&self) -> bool {
            !self.duration.is_zero() && self.elapsed < self.duration
        }

        #[must_use]
        pub fn value(&self) -> f32 {
            if !self.is_active() {
                return self.to;
            }
            let p = self.elapsed.as_secs_f32() / self.duration.as_secs_f32().max(f32::EPSILON);
            self.from + (self.to - self.from) * ease_out_cubic(p)
        }
    }
}

/// Colors used by the HTML reference's quick action cards.
#[derive(Debug, Clone, Copy)]
pub struct ActionToken {
    pub icon: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub foreground: Rgb,
    pub background: Rgb,
}

pub const QUICK_ACTIONS: [ActionToken; 12] = [
    ActionToken {
        icon: "edit",
        label: "Edit PDF",
        description: "Edit page text",
        foreground: Rgb(216, 41, 66),
        background: Rgb(255, 233, 238),
    },
    ActionToken {
        icon: "convert",
        label: "Convert",
        description: "Change file format",
        foreground: Rgb(18, 106, 204),
        background: Rgb(228, 241, 255),
    },
    ActionToken {
        icon: "merge",
        label: "Merge PDFs",
        description: "Combine files",
        foreground: Rgb(118, 65, 210),
        background: Rgb(238, 230, 255),
    },
    ActionToken {
        icon: "grid",
        label: "Organize",
        description: "Reorder pages",
        foreground: Rgb(218, 97, 10),
        background: Rgb(255, 240, 219),
    },
    ActionToken {
        icon: "sign",
        label: "Fill & Sign",
        description: "Place a signature",
        foreground: Rgb(18, 122, 100),
        background: Rgb(220, 247, 237),
    },
    ActionToken {
        icon: "compress",
        label: "Compress",
        description: "Reduce file size",
        foreground: Rgb(60, 87, 210),
        background: Rgb(233, 238, 255),
    },
    ActionToken {
        icon: "high",
        label: "Annotate",
        description: "Highlight and draw",
        foreground: Rgb(178, 105, 2),
        background: Rgb(255, 242, 209),
    },
    ActionToken {
        icon: "split",
        label: "Split PDF",
        description: "Choose a range",
        foreground: Rgb(176, 42, 136),
        background: Rgb(252, 229, 244),
    },
    ActionToken {
        icon: "scan",
        label: "Scan & OCR",
        description: "Recognize text",
        foreground: Rgb(0, 125, 151),
        background: Rgb(215, 246, 254),
    },
    ActionToken {
        icon: "lock",
        label: "Protect",
        description: "Set permissions",
        foreground: Rgb(80, 88, 108),
        background: Rgb(228, 231, 240),
    },
    ActionToken {
        icon: "comment",
        label: "Review",
        description: "Read comments",
        foreground: Rgb(210, 51, 82),
        background: Rgb(255, 233, 239),
    },
    ActionToken {
        icon: "print",
        label: "Print",
        description: "Print a page",
        foreground: Rgb(66, 76, 117),
        background: Rgb(231, 237, 255),
    },
];

pub const COLLECTION_COLORS: [Rgb; 4] = [
    Rgb(153, 97, 230),
    Rgb(53, 136, 238),
    Rgb(238, 153, 55),
    Rgb(36, 189, 145),
];

/// Exact approved `RustBat` Infinity SVG mark (`#df0018`).
pub const INFINITY_MARK_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="1163 140 550 550" role="img" aria-label="RustBat Infinity">
  <g fill="#df0018">
    <path d="M1265 374C1297 313 1322 269 1352 226C1375 193 1401 175 1441 175C1488 175 1516 202 1537 239C1577 314 1563 393 1516 456Q1510 416 1490 380L1464 427Q1435 419 1405 427L1380 380C1352 430 1341 485 1352 538C1363 590 1393 625 1438 648H1266C1207 648 1173 608 1173 554C1173 510 1208 448 1252 409C1308 358 1370 351 1446 374C1380 341 1316 332 1265 374Z"/>
    <path d="M1585 326L1668 453C1691 489 1702 520 1702 554C1702 610 1658 650 1593 655C1499 663 1390 598 1360 481Q1407 509 1439 548C1456 517 1500 498 1529 465C1565 425 1582 383 1585 326Z"/>
  </g>
</svg>"##;

/// Exact approved `RustBat` Infinity + geometric bold wordmark SVG.
#[must_use]
pub fn wordmark_svg(dark: bool) -> Vec<u8> {
    let fill = if dark { "#f6f7fc" } else { "#15161c" };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 449 104" width="449" height="104"><g transform="scale(0.18909) translate(-1163 -140)" fill="#df0018"><path d="M1265 374C1297 313 1322 269 1352 226C1375 193 1401 175 1441 175C1488 175 1516 202 1537 239C1577 314 1563 393 1516 456Q1510 416 1490 380L1464 427Q1435 419 1405 427L1380 380C1352 430 1341 485 1352 538C1363 590 1393 625 1438 648H1266C1207 648 1173 608 1173 554C1173 510 1208 448 1252 409C1308 358 1370 351 1446 374C1380 341 1316 332 1265 374Z"/><path d="M1585 326L1668 453C1691 489 1702 520 1702 554C1702 610 1658 650 1593 655C1499 663 1390 598 1360 481Q1407 509 1439 548C1456 517 1500 498 1529 465C1565 425 1582 383 1585 326Z"/></g><g fill="{fill}" fill-rule="evenodd" transform="translate(114 22) scale(.94 .94)"><path d="M0 64V0H29C61 0 62 34 43 41L59 64H39L26 44H17V64ZM17 14V30H28C41 30 41 14 28 14Z"/><path d="M61 16H77V43Q77 52 85 52T93 43V16H109V44Q109 65 85 65T61 44Z"/><path d="M115 58 122 47Q130 53 139 53Q146 53 146 50C146 44 117 47 117 31Q117 15 138 15Q150 15 160 21L153 32Q145 27 137 27Q132 27 132 30C132 35 161 32 161 49Q161 65 140 65Q125 65 115 58Z"/><path d="M169 5H185V16H197V29H185V45Q185 54 197 50V63Q169 71 169 47V29H163V16H169Z"/><path d="M204 0H235C258 0 262 24 248 30C268 36 262 64 237 64H204ZM221 13V25H233C243 25 243 13 233 13ZM221 38V51H235C246 51 246 38 235 38Z"/><path d="M267 20Q311 4 311 37V64H295V59C283 72 259 63 264 46Q267 32 295 36Q295 23 271 32ZM295 44Q278 41 279 50Q280 55 287 54Q295 53 295 44Z"/><path d="M321 5H337V16H349V29H337V45Q337 54 349 50V63Q321 71 321 47V29H315V16H321Z"/></g></svg>"##
    )
    .into_bytes()
}

/// Exact SVG icon path data extracted from `RustBat-Studio-06.html`.
#[must_use]
pub fn icon_path(name: &str) -> &'static str {
    match name {
        "home" => "M3 10 12 3 21 10V21H15V14H9V21H3Z",
        "plus" => "M5 12H19M12 5V19",
        "minus" => "M5 12H19",
        "close" => "M6 6 18 18M6 18 18 6",
        "search" => "M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0M16 16 21 21",
        "sun" => {
            "M16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0M12 2V4M12 20V22M2 12H4M20 12H22M5 5 6 6M18 18 19 19M5 19 6 18M18 6 19 5"
        }
        "moon" => "M21 14A9 9 0 0 1 10 3 9.2 9.2 0 1 0 21 14Z",
        "more" => "M4 12h1M11.5 12h1M19 12h1",
        "grid" => "M3 3H10V10H3ZM14 3H21V10H14ZM3 14H10V21H3ZM14 14H21V21H14Z",
        "save" => "M4 3H17L21 7V21H3V3ZM7 3V9H16V3M7 21V14H17V21",
        "print" => "M6 8V3H18V8M6 17H3V8H21V17H18M6 13H18V21H6ZM17 11H18",
        "undo" => "M9 5 3 11 9 17M3 11H15Q21 11 21 18",
        "redo" => "M15 5 21 11 15 17M21 11H9Q3 11 3 18",
        "prev" => "M15 6 9 12 15 18",
        "next" => "M9 6 15 12 9 18",
        "down" => "M6 9 12 15 18 9",
        "fit" => "M3 8V3H8M16 3H21V8M21 16V21H16M8 21H3V16M8 7H16V17H8Z",
        "width" => "M3 4V20M21 4V20M9 9 6 12 9 15M6 12H18M15 9 18 12 15 15",
        "expand" => "M3 9V3H9M15 3H21V9M21 15V21H15M9 21H3V15",
        "comment" => {
            "M5 4H19Q21 4 21 6V15Q21 17 19 17H10L4 21V17Q3 17 3 15V6Q3 4 5 4ZM8 9H16M8 12H13"
        }
        "download" => "M12 3V15M7 10 12 15 17 10M4 16V21H20V16",
        "collapse" => "M3 4H21V20H3ZM10 4V20M16 9 13 12 16 15",
        "pages" => "M7 3H20V17H7ZM4 7V21H16",
        "file" => "M5 2H14L20 8V22H5ZM14 2V8H20M9 13H16M9 17H14",
        "book" => "M6 3H18V21L12 17 6 21Z",
        "outline" => "M4 6H5M4 12H5M4 18H5M9 6H21M9 12H21M9 18H21",
        "settings" => {
            "M3 6H7M11 6H21M3 12H14M18 12H21M3 18H6M10 18H21M7 4H11V8H7ZM14 10H18V14H14ZM6 16H10V20H6Z"
        }
        "pointer" => "M4 3 21 11 13 13 11 21Z",
        "hand" => {
            "M6 12V6Q8 3 10 6V12 4Q12 1 14 4V12 6Q16 3 18 6V13 9Q21 7 21 11V15Q20 22 13 22Q9 22 6 18L2 12Q2 9 6 12Z"
        }
        "pen" => "M4 16 17 3 21 7 8 20 3 21ZM14 6 18 10",
        "high" => "M14 3 21 10 13 18 6 11ZM7 12 4 16 8 20 12 17M3 21H11",
        "type" => "M4 8V4H20V8M12 4V20M8 20H16",
        "box" => "M4 4H20V20H4Z",
        "erase" => "M3 14 14 3 21 10 10 21H9ZM7 10 14 17M10 21H21",
        "send" => "M4 12 12 4 20 12M12 4V21",
        "check" => "M4 12 10 18 20 6",
        "star" => "M12 3 15 9 22 10 17 15 18 22 12 18 6 22 7 15 2 10 9 9Z",
        "trash" => "M4 6H20M9 6V3H15V6M6 6 7 21H17L18 6M10 10V17M14 10V17",
        "clock" => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 7V12L16 14",
        "merge" => "M4 20V17Q4 12 12 12T20 7V4M15 7 20 3 23 8M4 4V7Q4 12 12 12T20 17V20",
        "split" => "M4 20V17Q4 12 12 12T20 7V4M15 7 20 3 23 8M12 12Q20 12 20 20M16 17 20 21 23 16",
        "convert" => "M3 8H20L15 3M21 16H4L9 21",
        "compress" => {
            "M3 3 10 10M4 10H10V4M21 3 14 10V4M14 10H20M3 21 10 14V20M10 14H4M21 21 14 14H20M14 14V20"
        }
        "sign" => "M2 17C17 1 12 1 9 5S1 23 9 17 11 19 14 16 16 14 17 16H22M3 21H21",
        "edit" => "M14 4H4V21H20V12M9 12 18 3 21 6 12 15 8 16Z",
        "rotate" => "M5 11a8 8 0 1 1 2 7M5 4V11H12",
        "lock" => "M5 10H19V21H5ZM8 10V7A4 4 0 0 1 16 7V10M12 14V17",
        "scan" => "M3 8V3H8M16 3H21V8M3 16V21H8M16 21H21V16M7 9H17M7 12H17M7 15H14",
        "help" => "M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M9 9A3 3 0 1 1 14 11L12 13V14M12 17H12.2",
        "folder" => "M2 6Q2 4 4 4H9L12 7H20Q22 7 22 9V18Q22 20 20 20H4Q2 20 2 18Z",
        "item" => "M4 7H20M4 12H20M4 17H20",
        _ => "M5 2H14L20 8V22H5ZM14 2V8H20",
    }
}

/// Build an SVG byte buffer for an approved UI icon.
#[must_use]
pub fn icon_svg(name: &str, color: Rgb, filled: bool) -> Vec<u8> {
    let sw = if name == "more" { "3" } else { "1.7" };
    let hex = color.hex();
    let fill = if filled { hex.as_str() } else { "none" };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="{fill}" stroke="{hex}" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round"><path d="{}"/></svg>"#,
        icon_path(name)
    )
    .into_bytes()
}

/// Build the red PDF document badge SVG used in Recent Files rows.
#[must_use]
pub fn pdf_badge_svg() -> Vec<u8> {
    r##"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="34" viewBox="0 0 30 34">
      <path d="M6 2H17L24 9V32H6Z" fill="none" stroke="#ea3149" stroke-width="1.5" stroke-linejoin="round"/>
      <path d="M17 2V9H24" fill="none" stroke="#ea3149" stroke-width="1.5" stroke-linejoin="round"/>
      <rect x="2" y="14" width="21" height="11" rx="2" fill="#e21c38"/>
      <text x="12.5" y="22.3" text-anchor="middle" font-family="Segoe UI,Arial,sans-serif" font-size="8" font-weight="700" fill="#ffffff">PDF</text>
    </svg>"##
        .as_bytes()
        .to_vec()
}

/// Exact extracted fixture cover artwork SVGs from `RustBat-Studio-06.html` (dev `--parity-fixture` only).
#[must_use]
pub fn fixture_cover_svg(index: usize) -> Vec<u8> {
    let bytes: &[u8] = match index {
        0 => include_bytes!("../../../assets/parity-fixtures/cover_0.svg"),
        1 => include_bytes!("../../../assets/parity-fixtures/cover_1.svg"),
        2 => include_bytes!("../../../assets/parity-fixtures/cover_2.svg"),
        3 => include_bytes!("../../../assets/parity-fixtures/cover_3.svg"),
        4 => include_bytes!("../../../assets/parity-fixtures/cover_4.svg"),
        5 => include_bytes!("../../../assets/parity-fixtures/cover_5.svg"),
        6 => include_bytes!("../../../assets/parity-fixtures/cover_6.svg"),
        _ => include_bytes!("../../../assets/parity-fixtures/cover_7.svg"),
    };
    bytes.to_vec()
}

/// Exact extracted fixture workspace page SVGs from `RustBat-Studio-06.html` (dev `--parity-fixture` only).
#[must_use]
pub fn fixture_page_svg(page_index: usize) -> Vec<u8> {
    let bytes: &[u8] = match page_index {
        0 => include_bytes!("../../../assets/parity-fixtures/page_0_0.svg"),
        1 => include_bytes!("../../../assets/parity-fixtures/page_0_1.svg"),
        2 => include_bytes!("../../../assets/parity-fixtures/page_0_2.svg"),
        3 => include_bytes!("../../../assets/parity-fixtures/page_0_3.svg"),
        4 => include_bytes!("../../../assets/parity-fixtures/page_0_4.svg"),
        5 => include_bytes!("../../../assets/parity-fixtures/page_0_5.svg"),
        6 => include_bytes!("../../../assets/parity-fixtures/page_0_6.svg"),
        _ => include_bytes!("../../../assets/parity-fixtures/page_0_7.svg"),
    };
    bytes.to_vec()
}
