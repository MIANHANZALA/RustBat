//! Shared Iced widget styles consuming `rustbat-design` semantic tokens.

use iced::border::Radius;
use iced::font::Weight;
use iced::widget::button;
use iced::widget::container;
use iced::{Background, Border, Color, Font, Padding, Shadow, Vector};
use rustbat_design::{Palette, Rgb};

#[must_use]
pub const fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Padding {
    Padding {
        top,
        right,
        bottom,
        left,
    }
}

#[must_use]
pub fn c(rgb: Rgb) -> Color {
    let (r, g, b) = rgb.normalized();
    Color::from_rgb(r, g, b)
}

#[must_use]
pub fn ui_font(weight: Weight) -> Font {
    Font {
        weight,
        ..Font::with_name("Segoe UI")
    }
}

#[must_use]
pub fn panel_style(bg: Rgb) -> container::Style {
    container::Style {
        background: Some(Background::Color(c(bg))),
        ..container::Style::default()
    }
}

#[must_use]
pub fn transparent_btn_style(text_col: Rgb) -> button::Style {
    button::Style {
        background: None,
        text_color: c(text_col),
        border: Border::default(),
        ..button::Style::default()
    }
}

#[must_use]
pub fn icon_btn_style(p: Palette, status: button::Status) -> button::Style {
    button::Style {
        background: if matches!(status, button::Status::Hovered) {
            Some(Background::Color(c(p.hover)))
        } else {
            None
        },
        text_color: c(p.ink),
        border: Border {
            radius: Radius::from(8.0),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

#[must_use]
pub fn toggle_btn_style(p: Palette, active: bool) -> button::Style {
    button::Style {
        background: if active {
            Some(Background::Color(c(p.tint)))
        } else {
            None
        },
        text_color: c(if active { p.accent } else { p.secondary }),
        border: Border {
            radius: Radius::from(8.0),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

#[must_use]
pub fn outline_btn_style(p: Palette, status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(c(
            if matches!(status, button::Status::Hovered) {
                p.hover
            } else {
                p.panel
            },
        ))),
        text_color: c(p.ink),
        border: Border {
            color: c(p.line),
            width: 1.0,
            radius: Radius::from(8.0),
        },
        ..button::Style::default()
    }
}

#[must_use]
pub fn primary_btn_style(p: Palette, status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(c(
            if matches!(status, button::Status::Hovered) {
                p.primary_hover
            } else {
                p.primary
            },
        ))),
        text_color: Color::WHITE,
        border: Border {
            radius: Radius::from(8.0),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

#[must_use]
pub fn card_btn_style(p: Palette, status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(c(
            if matches!(status, button::Status::Hovered) {
                p.raised
            } else {
                p.panel
            },
        ))),
        text_color: c(p.ink),
        border: Border {
            color: c(p.line),
            width: 1.0,
            radius: Radius::from(13.0),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.06, 0.09, 0.19, 0.03),
            offset: Vector::new(0.0, 1.0),
            blur_radius: 3.0,
        },
        ..button::Style::default()
    }
}
