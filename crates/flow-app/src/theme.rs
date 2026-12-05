//! Shared Microsoft Visio Fluent design tokens and reusable UI primitives for `flow-app`.
//!
//! Keep all chrome colors, layout dimensions, and shared headings here so ribbon, panes,
//! rulers, and canvas painting stay visually cohesive without duplicated hex literals.

use gpui::{FontWeight, IntoElement, ParentElement as _, Styled as _, div, px, rgb};

// --- Semantic Color Tokens ---

/// Visio Fluent primary action and active-indicator blue.
pub const ACCENT: u32 = 0x2B579A;
pub const ACCENT_HOVER: u32 = 0x234882;
pub const ACCENT_BORDER: u32 = 0x9BC3E8;
pub const ACCENT_SOFT: u32 = 0xDEECF9;

/// brand brand mark navy (`logo.svg`).
pub const BRAND_NAVY: u32 = 0x1D3863;

/// Chrome and pane surfaces.
pub const CHROME_BG: u32 = 0xF3F2F1;
pub const PANE_BG: u32 = 0xFAFAFA;
pub const CARD_BG: u32 = 0xFFFFFF;
pub const PASTEBOARD_BG: u32 = 0xE6E6E6;
pub const RULER_BG: u32 = 0xFAFAFA;

/// Borders and dividers.
pub const BORDER_SUBTLE: u32 = 0xE1DFDD;
pub const BORDER_STRONG: u32 = 0xD2D0CE;
pub const PAGE_BORDER: u32 = 0xC8C6C4;

/// Text hierarchy.
pub const TEXT_PRIMARY: u32 = 0x201F1E;
pub const TEXT_MUTED: u32 = 0x605E5C;
pub const TEXT_DISABLED: u32 = 0xA19F9D;

/// Interactive hover and status accents.
pub const HOVER_BG: u32 = 0xEDEBE9;
pub const DANGER: u32 = 0xC42B1C;
pub const SLIDER_TRACK: u32 = 0xB3B0AD;

/// Page gridlines and ruler ticks.
pub const GRID_MAJOR: u32 = 0xE8E8E8;
pub const GRID_MINOR: u32 = 0xF3F3F3;
pub const RULER_TICK: u32 = 0x8A8886;

// --- Layout Dimensions ---

pub const QAT_HEIGHT: f32 = 34.0;
pub const TAB_BAR_HEIGHT: f32 = 28.0;
pub const RIBBON_CARD_HEIGHT: f32 = 74.0;
pub const SHAPES_PANE_WIDTH: f32 = 212.0;
pub const SHAPES_RAIL_WIDTH: f32 = 34.0;
pub const PROPERTIES_PANE_WIDTH: f32 = 272.0;
pub const PANE_HEADER_HEIGHT: f32 = 36.0;
pub const PAGE_TAB_HEIGHT: f32 = 26.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const RULER_THICKNESS: f32 = 20.0;

// --- Shared UI Primitives ---

pub fn section_heading(title: &str) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT_PRIMARY))
        .child(title.to_owned())
}

pub fn field_label(label: &str) -> impl IntoElement {
    div()
        .text_size(px(11.0))
        .text_color(rgb(TEXT_MUTED))
        .child(label.to_owned())
}

pub fn ribbon_divider() -> impl IntoElement {
    div()
        .w(px(1.0))
        .my(px(4.0))
        .bg(rgb(BORDER_SUBTLE))
        .flex_shrink_0()
}
