//! Visual style constants, per-item typography overrides, and diagram spacing shared by the
//! editor, draw.io export, and Visio export.
//!
//! Units are 96 px/in pixels (so 12 px equals 9 pt in Visio).

use serde::{Deserialize, Serialize};

pub const FONT: &str = "Arial Narrow";
pub const LANE_FONT: &str = "Calibri";
pub const TITLE_FONT: &str = "Georgia";

pub const INK: &str = "#000000";
pub const PAPER: &str = "#FFFFFF";
/// Borders of the title bar and lanes.
pub const FRAME_LINE: &str = "#D9D9D9";
/// Dashed divider at the top of each lane body.
pub const LANE_DIVIDER: &str = "#808080";

pub const STROKE: f64 = 2.0;
pub const FRAME_STROKE: f64 = 2.0;
pub const STEP_FONT_SIZE: f64 = 12.0;
pub const NUMBER_FONT_SIZE: f64 = 8.0;
pub const DOCUMENT_FONT_SIZE: f64 = 9.0;
pub const LINE_FONT_SIZE: f64 = 12.0;
pub const LANE_FONT_SIZE: f64 = 11.0;
pub const TITLE_FONT_SIZE: f64 = 18.0;
pub const CODE_FONT_SIZE: f64 = 17.0;
pub const TEXT_SPACING: f64 = 4.0;
pub const ARROW_SIZE: f64 = 10.0;
pub const JUMP_SIZE: f64 = 8.0;

pub const MIN_STEP_WIDTH: f64 = 40.0;
pub const MIN_STEP_HEIGHT: f64 = 24.0;
pub const MIN_LANE_HEIGHT: f64 = 80.0;
pub const SUBPROCESS_BAR: f64 = 0.14;
pub const SNAP_GRID: f64 = 10.0;
pub const PX_PER_INCH: f64 = 96.0;

/// Minimum and maximum font sizes in CSS pixels (`96 px/in`, so `12 px == 9 pt` in Visio).
pub const MIN_FONT_SIZE: u16 = 6;
pub const MAX_FONT_SIZE: u16 = 72;

/// Curated cross-platform / Visio-compatible font family presets available in the ribbon.
pub const FONT_PRESETS: [&str; 7] = [
    "Arial Narrow",
    "Arial",
    "Calibri",
    "Segoe UI",
    "Inter",
    "Georgia",
    "Times New Roman",
];

/// Curated Figma/Visio-style font size presets in CSS pixels (`96 px/in`).
pub const FONT_SIZE_PRESETS: [u16; 13] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36];

/// Bounds and defaults for diagram-level horizontal and vertical margin/gap spacing (CSS px).
pub const MIN_HORIZONTAL_SPACING: u16 = 32;
pub const MAX_HORIZONTAL_SPACING: u16 = 200;
pub const DEFAULT_HORIZONTAL_SPACING: u16 = 80;
pub const MIN_VERTICAL_SPACING: u16 = 24;
pub const MAX_VERTICAL_SPACING: u16 = 160;
pub const DEFAULT_VERTICAL_SPACING: u16 = 56;

/// Named spacing presets `(label, horizontal_px, vertical_px)`.
pub const SPACING_PRESETS: [(&str, u16, u16); 3] = [
    ("Compact", 48, 32),
    (
        "Default",
        DEFAULT_HORIZONTAL_SPACING,
        DEFAULT_VERTICAL_SPACING,
    ),
    ("Spacious", 112, 80),
];

/// Optional diagram-level horizontal and vertical margin/spacing overrides (`None` = default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct LayoutSpacing {
    /// Horizontal gap between columns in CSS px (also scales left/right swimlane margin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizontal: Option<u16>,
    /// Vertical gap between stacked rows in CSS px (also scales top/bottom swimlane margin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<u16>,
}

impl LayoutSpacing {
    #[allow(clippy::trivially_copy_pass_by_ref)] // Required by serde `skip_serializing_if` signature.
    pub const fn is_default(&self) -> bool {
        self.horizontal.is_none() && self.vertical.is_none()
    }

    pub const fn effective_horizontal(self) -> u16 {
        match self.horizontal {
            Some(v) => v,
            None => DEFAULT_HORIZONTAL_SPACING,
        }
    }

    pub const fn effective_vertical(self) -> u16 {
        match self.vertical {
            Some(v) => v,
            None => DEFAULT_VERTICAL_SPACING,
        }
    }

    /// Clamp spacing values into valid bounds and normalize template defaults back to `None`.
    pub fn sanitized(self) -> Self {
        let horizontal = self
            .horizontal
            .map(|v| v.clamp(MIN_HORIZONTAL_SPACING, MAX_HORIZONTAL_SPACING))
            .filter(|&v| v != DEFAULT_HORIZONTAL_SPACING);
        let vertical = self
            .vertical
            .map(|v| v.clamp(MIN_VERTICAL_SPACING, MAX_VERTICAL_SPACING))
            .filter(|&v| v != DEFAULT_VERTICAL_SPACING);
        Self {
            horizontal,
            vertical,
        }
    }

    pub fn check_valid(self) -> Result<(), String> {
        if let Some(h) = self.horizontal
            && !(MIN_HORIZONTAL_SPACING..=MAX_HORIZONTAL_SPACING).contains(&h)
        {
            return Err(format!(
                "ValidLayoutSpacing violated: horizontal spacing {h} outside {MIN_HORIZONTAL_SPACING}..={MAX_HORIZONTAL_SPACING}"
            ));
        }
        if let Some(v) = self.vertical
            && !(MIN_VERTICAL_SPACING..=MAX_VERTICAL_SPACING).contains(&v)
        {
            return Err(format!(
                "ValidLayoutSpacing violated: vertical spacing {v} outside {MIN_VERTICAL_SPACING}..={MAX_VERTICAL_SPACING}"
            ));
        }
        Ok(())
    }

    /// Horizontal corridor gap between adjacent columns (with extra room for document callouts).
    pub fn col_gap(self, has_doc: bool) -> f64 {
        let base = f64::from(self.effective_horizontal());
        if has_doc { base + 16.0 } else { base }
    }

    /// Left inset from swimlane header to column 0 (`48 px` at default `80 px` horizontal spacing).
    pub fn pad_left(self) -> f64 {
        (f64::from(self.effective_horizontal()) * 0.6)
            .round()
            .clamp(24.0, 96.0)
    }

    /// Right margin past the rightmost shape/connector (`60 px` at default `80 px` horizontal spacing).
    pub fn margin_right(self) -> f64 {
        (f64::from(self.effective_horizontal()) * 0.75)
            .round()
            .clamp(28.0, 120.0)
    }

    /// Vertical corridor gap between stacked tracks inside a swimlane.
    pub fn track_gap(self, has_doc: bool) -> f64 {
        let base = f64::from(self.effective_vertical());
        if has_doc { base + 12.0 } else { base }
    }

    /// Top padding inside each swimlane above track 0 (`36 px` at default `56 px` vertical spacing).
    pub fn lane_pad_top(self) -> f64 {
        (f64::from(self.effective_vertical()) * 36.0 / 56.0)
            .round()
            .clamp(16.0, 120.0)
    }

    /// Bottom padding inside each swimlane below its lowest track.
    pub fn lane_pad_bottom(self, has_doc: bool) -> f64 {
        let base = self.lane_pad_top();
        if has_doc { base + 16.0 } else { base }
    }
}

/// Optional per-element typography override (`None` fields inherit template defaults).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct TextStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Font size in CSS pixels (`96 px/in`), valid in `MIN_FONT_SIZE..=MAX_FONT_SIZE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
}

impl TextStyle {
    pub const fn is_default(&self) -> bool {
        self.font.is_none() && self.size.is_none() && self.bold.is_none()
    }

    /// Normalize blank fonts to `None` and clamp sizes into `MIN_FONT_SIZE..=MAX_FONT_SIZE`.
    pub fn sanitized(self) -> Self {
        Self {
            font: self
                .font
                .map(|f| f.trim().to_owned())
                .filter(|f| !f.is_empty()),
            size: self.size.map(|s| s.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)),
            bold: self.bold,
        }
    }

    pub fn check_valid(&self, owner: &str) -> Result<(), String> {
        if let Some(ref font) = self.font
            && font.trim().is_empty()
        {
            return Err(format!(
                "ValidTextStyle violated: {owner} has empty font family"
            ));
        }
        if let Some(size) = self.size
            && !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&size)
        {
            return Err(format!(
                "ValidTextStyle violated: {owner} font size {size} outside {MIN_FONT_SIZE}..={MAX_FONT_SIZE}"
            ));
        }
        Ok(())
    }
}
