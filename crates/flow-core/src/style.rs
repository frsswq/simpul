//! Visual style constants, per-item typography overrides, and diagram spacing shared by the
//! editor, draw.io export, and Visio export.
//!
//! Units are 96 px/in pixels (so 12 px equals 9 pt in Visio).

use std::collections::{BTreeMap, HashMap, HashSet};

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
/// Bounds for independent leftmost/rightmost diagram margin overrides (CSS px).
pub const MIN_MARGIN_SPACING: u16 = 16;
pub const MAX_MARGIN_SPACING: u16 = 240;

/// Bounds and defaults for logo scale percentage (`40%` to `160%`, default `100%`).
pub const MIN_LOGO_SCALE_PCT: u16 = 40;
pub const MAX_LOGO_SCALE_PCT: u16 = 160;
pub const DEFAULT_LOGO_SCALE_PCT: u16 = 100;
pub const LOGO_SCALE_STEP_PCT: u16 = 10;

/// Optional diagram-level and per-column/per-row horizontal and vertical margin/spacing overrides.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct LayoutSpacing {
    /// Global horizontal gap between columns in CSS px (also scales left/right swimlane margin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizontal: Option<u16>,
    /// Global vertical gap between stacked rows in CSS px (also scales top/bottom swimlane margin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<u16>,
    /// Optional override for the leftmost margin between the swimlane header and column 0 (CSS px).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_margin: Option<u16>,
    /// Optional override for the rightmost margin past the rightmost shape/connector (CSS px).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_margin: Option<u16>,
    /// Optional per-column horizontal gap overrides (key = column index, gap after that column).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub col_gaps: BTreeMap<u16, u16>,
    /// Optional per-lane / per-row vertical spacing overrides (`lane_id -> track -> gap px`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub row_gaps: BTreeMap<String, BTreeMap<u16, u16>>,
}

impl LayoutSpacing {
    pub fn is_default(&self) -> bool {
        self.horizontal.is_none()
            && self.vertical.is_none()
            && self.left_margin.is_none()
            && self.right_margin.is_none()
            && self.col_gaps.is_empty()
            && self.row_gaps.is_empty()
    }

    pub const fn effective_horizontal(&self) -> u16 {
        match self.horizontal {
            Some(v) => v,
            None => DEFAULT_HORIZONTAL_SPACING,
        }
    }

    pub const fn effective_vertical(&self) -> u16 {
        match self.vertical {
            Some(v) => v,
            None => DEFAULT_VERTICAL_SPACING,
        }
    }

    /// Derived default leftmost margin for a given global horizontal spacing (`48 px` at `80 px`).
    pub fn default_left_margin_for(horizontal: u16) -> u16 {
        (f64::from(horizontal) * 0.6).round().clamp(24.0, 96.0) as u16
    }

    /// Derived default rightmost margin for a given global horizontal spacing (`60 px` at `80 px`).
    pub fn default_right_margin_for(horizontal: u16) -> u16 {
        (f64::from(horizontal) * 0.75).round().clamp(28.0, 120.0) as u16
    }

    pub fn effective_left_margin_px(&self) -> u16 {
        self.left_margin
            .unwrap_or_else(|| Self::default_left_margin_for(self.effective_horizontal()))
    }

    pub fn effective_right_margin_px(&self) -> u16 {
        self.right_margin
            .unwrap_or_else(|| Self::default_right_margin_for(self.effective_horizontal()))
    }

    pub const fn has_left_margin_override(&self) -> bool {
        self.left_margin.is_some()
    }

    pub const fn has_right_margin_override(&self) -> bool {
        self.right_margin.is_some()
    }

    pub const fn has_outer_margin_override(&self) -> bool {
        self.left_margin.is_some() || self.right_margin.is_some()
    }

    pub fn effective_col_gap_px(&self, col: u16) -> u16 {
        self.col_gaps
            .get(&col)
            .copied()
            .unwrap_or_else(|| self.effective_horizontal())
    }

    pub fn has_col_gap_override(&self, col: u16) -> bool {
        self.col_gaps.contains_key(&col)
    }

    pub fn effective_row_gap_px(&self, lane_id: &str, track: u16) -> u16 {
        self.row_gaps
            .get(lane_id)
            .and_then(|tracks| tracks.get(&track).copied())
            .unwrap_or_else(|| self.effective_vertical())
    }

    pub fn has_row_gap_override(&self, lane_id: &str, track: u16) -> bool {
        self.row_gaps
            .get(lane_id)
            .is_some_and(|tracks| tracks.contains_key(&track))
    }

    /// Clamp spacing values into valid bounds and normalize template/global defaults back to absent.
    pub fn sanitized(self) -> Self {
        let horizontal = self
            .horizontal
            .map(|v| v.clamp(MIN_HORIZONTAL_SPACING, MAX_HORIZONTAL_SPACING))
            .filter(|&v| v != DEFAULT_HORIZONTAL_SPACING);
        let vertical = self
            .vertical
            .map(|v| v.clamp(MIN_VERTICAL_SPACING, MAX_VERTICAL_SPACING))
            .filter(|&v| v != DEFAULT_VERTICAL_SPACING);
        let base_h = horizontal.unwrap_or(DEFAULT_HORIZONTAL_SPACING);
        let base_v = vertical.unwrap_or(DEFAULT_VERTICAL_SPACING);
        let default_left = Self::default_left_margin_for(base_h);
        let default_right = Self::default_right_margin_for(base_h);
        let left_margin = self
            .left_margin
            .map(|v| v.clamp(MIN_MARGIN_SPACING, MAX_MARGIN_SPACING))
            .filter(|&v| v != default_left);
        let right_margin = self
            .right_margin
            .map(|v| v.clamp(MIN_MARGIN_SPACING, MAX_MARGIN_SPACING))
            .filter(|&v| v != default_right);

        let col_gaps: BTreeMap<u16, u16> = self
            .col_gaps
            .into_iter()
            .filter_map(|(col, v)| {
                let clamped = v.clamp(MIN_HORIZONTAL_SPACING, MAX_HORIZONTAL_SPACING);
                (clamped != base_h).then_some((col, clamped))
            })
            .collect();

        let mut row_gaps: BTreeMap<String, BTreeMap<u16, u16>> = BTreeMap::new();
        for (lane_id, tracks) in self.row_gaps {
            if lane_id.trim().is_empty() {
                continue;
            }
            let cleaned: BTreeMap<u16, u16> = tracks
                .into_iter()
                .filter_map(|(track, v)| {
                    let clamped = v.clamp(MIN_VERTICAL_SPACING, MAX_VERTICAL_SPACING);
                    (clamped != base_v).then_some((track, clamped))
                })
                .collect();
            if !cleaned.is_empty() {
                row_gaps.insert(lane_id, cleaned);
            }
        }

        Self {
            horizontal,
            vertical,
            left_margin,
            right_margin,
            col_gaps,
            row_gaps,
        }
    }

    pub fn check_valid(&self) -> Result<(), String> {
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
        if let Some(left) = self.left_margin
            && !(MIN_MARGIN_SPACING..=MAX_MARGIN_SPACING).contains(&left)
        {
            return Err(format!(
                "ValidLayoutSpacing violated: left margin {left} outside {MIN_MARGIN_SPACING}..={MAX_MARGIN_SPACING}"
            ));
        }
        if let Some(right) = self.right_margin
            && !(MIN_MARGIN_SPACING..=MAX_MARGIN_SPACING).contains(&right)
        {
            return Err(format!(
                "ValidLayoutSpacing violated: right margin {right} outside {MIN_MARGIN_SPACING}..={MAX_MARGIN_SPACING}"
            ));
        }
        for (&col, &gap) in &self.col_gaps {
            if !(MIN_HORIZONTAL_SPACING..=MAX_HORIZONTAL_SPACING).contains(&gap) {
                return Err(format!(
                    "ValidLayoutSpacing violated: column {col} gap {gap} outside {MIN_HORIZONTAL_SPACING}..={MAX_HORIZONTAL_SPACING}"
                ));
            }
        }
        for (lane_id, tracks) in &self.row_gaps {
            for (&track, &gap) in tracks {
                if !(MIN_VERTICAL_SPACING..=MAX_VERTICAL_SPACING).contains(&gap) {
                    return Err(format!(
                        "ValidLayoutSpacing violated: lane \"{lane_id}\" track {track} gap {gap} outside {MIN_VERTICAL_SPACING}..={MAX_VERTICAL_SPACING}"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Shift per-column gap overrides right when inserting a column at `at_col`.
    pub fn shift_col_gaps_insert(&mut self, at_col: u16) {
        if self.col_gaps.is_empty() {
            return;
        }
        let prev = std::mem::take(&mut self.col_gaps);
        for (col, gap) in prev {
            let next_col = if col >= at_col {
                col.saturating_add(1)
            } else {
                col
            };
            self.col_gaps.insert(next_col, gap);
        }
    }

    /// Shift per-column gap overrides left when deleting column `del_col`.
    pub fn shift_col_gaps_delete(&mut self, del_col: u16) {
        if self.col_gaps.is_empty() {
            return;
        }
        let prev = std::mem::take(&mut self.col_gaps);
        for (col, gap) in prev {
            if col == del_col {
                continue;
            }
            let next_col = if col > del_col { col - 1 } else { col };
            self.col_gaps.insert(next_col, gap);
        }
    }

    /// Remove row-gap overrides referencing deleted swimlanes.
    pub fn prune_lanes(&mut self, valid_lanes: &HashSet<&str>) {
        self.row_gaps
            .retain(|lane_id, _| valid_lanes.contains(lane_id.as_str()));
    }

    /// Shift per-row gap overrides down inside `lane_id` when inserting a new track at `at_track`.
    pub fn shift_row_gaps_insert(&mut self, lane_id: &str, at_track: u16) {
        let Some(tracks) = self.row_gaps.get_mut(lane_id) else {
            return;
        };
        let prev = std::mem::take(tracks);
        for (track, gap) in prev {
            let next_track = if track >= at_track {
                track.saturating_add(1)
            } else {
                track
            };
            tracks.insert(next_track, gap);
        }
    }

    /// Remap per-row gap overrides after compacting track indices per swimlane.
    ///
    /// Empty lanes keep only track `0` (their lane bottom-padding override); occupied lanes
    /// remap each override via `remaps[lane_id]` and drop overrides for removed tracks.
    pub fn remap_row_gaps(&mut self, remaps: &HashMap<String, HashMap<u16, u16>>) {
        if self.row_gaps.is_empty() {
            return;
        }
        let prev = std::mem::take(&mut self.row_gaps);
        for (lane_id, tracks) in prev {
            let mut next_tracks = BTreeMap::new();
            if let Some(map) = remaps.get(&lane_id) {
                for (old_t, gap) in tracks {
                    if let Some(&new_t) = map.get(&old_t) {
                        next_tracks.insert(new_t, gap);
                    }
                }
            } else if let Some(&gap) = tracks.get(&0) {
                next_tracks.insert(0, gap);
            }
            if !next_tracks.is_empty() {
                self.row_gaps.insert(lane_id, next_tracks);
            }
        }
    }

    /// Prune `row_gaps` so every entry references a lane in `valid_lanes` and a valid track index
    /// (`<= max_track` for that lane, or `0` for an empty lane).
    pub fn prune_row_gaps(&mut self, valid_lanes: &HashSet<&str>, max_tracks: &HashMap<&str, u16>) {
        if self.row_gaps.is_empty() {
            return;
        }
        let prev = std::mem::take(&mut self.row_gaps);
        for (lane_id, tracks) in prev {
            if !valid_lanes.contains(lane_id.as_str()) {
                continue;
            }
            let max_t = max_tracks.get(lane_id.as_str()).copied().unwrap_or(0);
            let cleaned: BTreeMap<u16, u16> = tracks
                .into_iter()
                .filter(|&(track, _)| track <= max_t)
                .collect();
            if !cleaned.is_empty() {
                self.row_gaps.insert(lane_id, cleaned);
            }
        }
    }

    /// Horizontal corridor gap between adjacent columns (global fallback).
    pub fn col_gap(&self, has_doc: bool) -> f64 {
        let base = f64::from(self.effective_horizontal());
        if has_doc { base + 16.0 } else { base }
    }

    /// Horizontal corridor gap after column `col` (honors per-column override if present).
    pub fn col_gap_for(&self, col: u16, has_doc: bool) -> f64 {
        let base = f64::from(self.effective_col_gap_px(col));
        if has_doc { base + 16.0 } else { base }
    }

    /// Left inset from swimlane header to column 0 (`48 px` at default `80 px` horizontal spacing).
    pub fn pad_left(&self) -> f64 {
        f64::from(self.effective_left_margin_px())
    }

    /// Right margin past the rightmost shape/connector (`60 px` at default `80 px` horizontal spacing).
    pub fn margin_right(&self) -> f64 {
        f64::from(self.effective_right_margin_px())
    }

    /// Vertical corridor gap between stacked tracks inside a swimlane (global fallback).
    pub fn track_gap(&self, has_doc: bool) -> f64 {
        let base = f64::from(self.effective_vertical());
        if has_doc { base + 12.0 } else { base }
    }

    /// Vertical corridor gap below `track` in `lane_id` (between `track` and `track + 1`).
    pub fn track_gap_for(&self, lane_id: &str, track: u16, has_doc: bool) -> f64 {
        let base = f64::from(self.effective_row_gap_px(lane_id, track));
        if has_doc { base + 12.0 } else { base }
    }

    /// Top padding inside each swimlane above track 0 (`36 px` at default `56 px` vertical spacing).
    pub fn lane_pad_top(&self) -> f64 {
        (f64::from(self.effective_vertical()) * 36.0 / 56.0)
            .round()
            .clamp(16.0, 120.0)
    }

    /// Bottom padding inside `lane_id` below its lowest track `last_track`.
    pub fn lane_pad_bottom_for(&self, lane_id: &str, last_track: u16, has_doc: bool) -> f64 {
        let base = (f64::from(self.effective_row_gap_px(lane_id, last_track)) * 36.0 / 56.0)
            .round()
            .clamp(16.0, 140.0);
        if has_doc { base + 16.0 } else { base }
    }

    /// Bottom padding inside each swimlane below its lowest track (global fallback).
    pub fn lane_pad_bottom(&self, has_doc: bool) -> f64 {
        let base = self.lane_pad_top();
        if has_doc { base + 16.0 } else { base }
    }

    /// Compact string encoding for per-column gaps (`"0=96,2=120"`) used in `.vsdx`/`.drawio`.
    pub fn encode_col_gaps(&self) -> Option<String> {
        if self.col_gaps.is_empty() {
            return None;
        }
        Some(
            self.col_gaps
                .iter()
                .map(|(c, v)| format!("{c}={v}"))
                .collect::<Vec<_>>()
                .join(","),
        )
    }

    /// Decode per-column gaps encoded by [`Self::encode_col_gaps`].
    pub fn decode_col_gaps(raw: &str) -> BTreeMap<u16, u16> {
        let mut out = BTreeMap::new();
        for token in raw.split(',') {
            let Some((c_s, v_s)) = token.trim().split_once('=') else {
                continue;
            };
            if let (Ok(col), Ok(val)) = (c_s.trim().parse::<u16>(), v_s.trim().parse::<u16>()) {
                out.insert(
                    col,
                    val.clamp(MIN_HORIZONTAL_SPACING, MAX_HORIZONTAL_SPACING),
                );
            }
        }
        out
    }

    /// Compact string encoding for per-row gaps (`"l1:0=72;l2:1=40"`) used in `.vsdx`/`.drawio`.
    pub fn encode_row_gaps(&self) -> Option<String> {
        let mut parts = Vec::new();
        for (lane_id, tracks) in &self.row_gaps {
            for (track, val) in tracks {
                parts.push(format!("{lane_id}:{track}={val}"));
            }
        }
        (!parts.is_empty()).then(|| parts.join(";"))
    }

    /// Decode per-row gaps encoded by [`Self::encode_row_gaps`].
    pub fn decode_row_gaps(raw: &str) -> BTreeMap<String, BTreeMap<u16, u16>> {
        let mut out: BTreeMap<String, BTreeMap<u16, u16>> = BTreeMap::new();
        for token in raw.split(';') {
            let Some((lhs, v_s)) = token.trim().split_once('=') else {
                continue;
            };
            let Some((lane_id, t_s)) = lhs.rsplit_once(':') else {
                continue;
            };
            let lane_id = lane_id.trim();
            if lane_id.is_empty() {
                continue;
            }
            if let (Ok(track), Ok(val)) = (t_s.trim().parse::<u16>(), v_s.trim().parse::<u16>()) {
                out.entry(lane_id.to_owned())
                    .or_default()
                    .insert(track, val.clamp(MIN_VERTICAL_SPACING, MAX_VERTICAL_SPACING));
            }
        }
        out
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

    /// Normalize blank or control-character-only fonts to `None` and clamp sizes into
    /// `MIN_FONT_SIZE..=MAX_FONT_SIZE`.
    pub fn sanitized(self) -> Self {
        Self {
            font: self
                .font
                .map(|f| {
                    f.chars()
                        .filter(|c| !c.is_control())
                        .collect::<String>()
                        .trim()
                        .to_owned()
                })
                .filter(|f| !f.is_empty()),
            size: self.size.map(|s| s.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)),
            bold: self.bold,
        }
    }

    pub fn check_valid(&self, owner: &str) -> Result<(), String> {
        if let Some(ref font) = self.font
            && (font.trim().is_empty() || font.chars().any(char::is_control))
        {
            return Err(format!(
                "ValidTextStyle violated: {owner} has empty or control-character font family"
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
