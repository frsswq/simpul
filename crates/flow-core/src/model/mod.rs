mod invariants;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::style::{
    CODE_FONT_SIZE, FONT, LANE_FONT, LANE_FONT_SIZE, LINE_FONT_SIZE, STEP_FONT_SIZE, TITLE_FONT,
    TITLE_FONT_SIZE,
};
pub use crate::style::{
    DEFAULT_LOGO_SCALE_PCT, FONT_PRESETS, FONT_SIZE_PRESETS, LOGO_SCALE_STEP_PCT, LayoutSpacing,
    MAX_FONT_SIZE, MAX_HORIZONTAL_SPACING, MAX_LOGO_SCALE_PCT, MAX_MARGIN_SPACING,
    MAX_VERTICAL_SPACING, MIN_FONT_SIZE, MIN_HORIZONTAL_SPACING, MIN_LOGO_SCALE_PCT,
    MIN_MARGIN_SPACING, MIN_VERTICAL_SPACING, TextStyle,
};

/// Side of a step where a line end attaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Top, Self::Bottom];

    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    pub const fn is_horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub const fn direction(self) -> Point {
        match self {
            Self::Left => Point { x: -1.0, y: 0.0 },
            Self::Right => Point { x: 1.0, y: 0.0 },
            Self::Top => Point { x: 0.0, y: -1.0 },
            Self::Bottom => Point { x: 0.0, y: 1.0 },
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    pub fn parse_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

/// Shape kind of a flowchart step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepKind {
    Process,
    Decision,
    Subprocess,
    Start,
    End,
}

impl StepKind {
    /// All serialized variants in enum order.
    pub const ALL: [Self; 5] = [
        Self::Process,
        Self::Decision,
        Self::Subprocess,
        Self::Start,
        Self::End,
    ];

    /// Distinct shapes in Visio's `Basic Flowchart Shapes` stencil (`BASFLO_U.VSSX`).
    pub const STENCIL: [Self; 4] = [Self::Process, Self::Decision, Self::Subprocess, Self::Start];

    /// Four shapes shown in Visio's `AutoConnect` hover mini toolbar.
    pub const QUICK_MENU: [(Self, &'static str); 4] = [
        (Self::Process, "Process"),
        (Self::Decision, "Decision"),
        (Self::Subprocess, "Subprocess"),
        (Self::End, "Start/End"),
    ];

    /// True when both variants represent the same Visio stencil shape (`Start` and `End` share `Start/End`).
    pub const fn is_same_shape(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Process, Self::Process)
                | (Self::Decision, Self::Decision)
                | (Self::Subprocess, Self::Subprocess)
                | (Self::Start | Self::End, Self::Start | Self::End)
        )
    }

    pub const fn default_size(self) -> (f64, f64) {
        match self {
            Self::Process | Self::Decision | Self::Subprocess => (120.0, 80.0),
            Self::Start | Self::End => (80.0, 30.0),
        }
    }

    pub const fn default_text(self) -> &'static str {
        match self {
            Self::Process => "Process",
            Self::Decision => "Decision?",
            Self::Subprocess => "Subprocess",
            Self::Start => "Start",
            Self::End => "End",
        }
    }

    /// True when this shape kind may carry an attached document callout.
    ///
    /// Start and End terminal shapes do not carry document callouts.
    pub const fn allows_document(self) -> bool {
        !matches!(self, Self::Start | Self::End)
    }

    /// Non-terminal steps (`Process`, `Decision`, `Subprocess`) may span several rows or lanes;
    /// terminal `Start` and `End` steps stay one row.
    pub const fn allows_span(self) -> bool {
        matches!(self, Self::Process | Self::Decision | Self::Subprocess)
    }

    /// Official Microsoft Visio `Basic Flowchart Shapes` master name.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Process => "Process",
            Self::Decision => "Decision",
            Self::Subprocess => "Subprocess",
            Self::Start | Self::End => "Start/End",
        }
    }
}

/// Visual style of a step's attached document callout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocumentStyle {
    #[default]
    Single,
    Multiple,
}

impl DocumentStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Multiple => "multiple",
        }
    }

    pub fn parse_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "single" => Some(Self::Single),
            "multiple" => Some(Self::Multiple),
            _ => None,
        }
    }

    pub const fn is_single(self) -> bool {
        matches!(self, Self::Single)
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // Required by serde `skip_serializing_if` signature.
fn is_single_doc_style(style: &DocumentStyle) -> bool {
    style.is_single()
}

/// Discrete address on the strict swimlane-column grid.
///
/// Columns (`col`) are global across all swimlanes so vertical handoffs align straight.
/// Tracks (`track`) are vertical sub-rows inside a lane (0 by default; 1, 2... for branches).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GridSlot {
    pub lane: String,
    #[serde(default)]
    pub track: u16,
    pub col: u16,
}

impl GridSlot {
    pub fn new(lane: impl Into<String>, track: u16, col: u16) -> Self {
        Self {
            lane: lane.into(),
            track,
            col,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    pub fn center(self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn contains(self, point: Point) -> bool {
        point.x >= self.x
            && point.x <= self.x + self.width
            && point.y >= self.y
            && point.y <= self.y + self.height
    }

    pub fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub style: TextStyle,
}

impl Lane {
    pub fn effective_font(&self) -> &str {
        self.style.font.as_deref().unwrap_or(LANE_FONT)
    }

    pub fn effective_font_size(&self) -> f64 {
        self.style.size.map_or(LANE_FONT_SIZE, f64::from)
    }

    pub fn effective_bold(&self) -> bool {
        self.style.bold.unwrap_or(true)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    /// The step number shown in the top-left corner box (Process, Decision, Subprocess), e.g. "9a".
    pub number: String,
    pub kind: StepKind,
    pub text: String,
    /// Owning (top) swimlane ID.
    pub lane: String,
    /// Optional bottom swimlane ID when this step spans multiple contiguous swimlanes downward.
    ///
    /// Only permitted on `Process`, `Decision`, and `Subprocess`, and must reference a lane
    /// strictly below `lane` in `Flow::lanes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_lane: Option<String>,
    /// Sub-row index inside the owning swimlane (0 by default).
    #[serde(default)]
    pub track: u16,
    /// Optional bottom sub-row index inside the bottom spanned swimlane (`end_lane.unwrap_or(&lane)`).
    ///
    /// Canonical form:
    /// - Same-lane (`end_lane == None`): `Some(et)` with `et > track` spans `track..=et`; `None` is single-row.
    /// - Cross-lane (`end_lane == Some(_)`): `None` spans down to row `0` of `end_lane`; `Some(et)` with
    ///   `et > 0` spans down to row `et` of `end_lane`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_track: Option<u16>,
    /// Global column index shared across all swimlanes (0-based).
    pub col: u16,
    /// Optional document produced by the step, rendered at its bottom-right corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// Single or stacked multi-document visual icon for the attached document callout.
    #[serde(default, skip_serializing_if = "is_single_doc_style")]
    pub document_style: DocumentStyle,
    /// Optional per-step font family, size, and weight overrides.
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub style: TextStyle,
}

impl Step {
    pub fn slot(&self) -> GridSlot {
        GridSlot {
            lane: self.lane.clone(),
            track: self.track,
            col: self.col,
        }
    }

    pub const fn is_multi_lane(&self) -> bool {
        self.end_lane.is_some()
    }

    /// True when this step spans more than one grid row (either within its own lane or across lanes).
    pub const fn is_multi_row(&self) -> bool {
        self.end_lane.is_some() || self.end_track.is_some()
    }

    /// Bottom swimlane ID spanned by this step (`end_lane` if cross-lane, otherwise `lane`).
    pub fn effective_end_lane(&self) -> &str {
        self.end_lane.as_deref().unwrap_or(&self.lane)
    }

    /// Bottom sub-row index inside [`Self::effective_end_lane`].
    pub const fn effective_end_track(&self) -> u16 {
        match (&self.end_lane, self.end_track) {
            (_, Some(et)) => et,
            (Some(_), None) => 0,
            (None, None) => self.track,
        }
    }

    /// Canonicalize an `end_track` value for a given `(has_end_lane, track)` pair.
    pub const fn normalize_end_track(
        has_end_lane: bool,
        track: u16,
        end_track: Option<u16>,
    ) -> Option<u16> {
        match (has_end_lane, end_track) {
            (true, Some(0) | None) => None,
            (true, Some(et)) => Some(et),
            (false, Some(et)) if et > track => Some(et),
            (false, _) => None,
        }
    }

    /// Inclusive `(start_idx, end_idx)` indices into `lanes` spanned by this step.
    pub fn spanned_lane_range(&self, lanes: &[Lane]) -> Option<(usize, usize)> {
        let start = lanes.iter().position(|l| l.id == self.lane)?;
        let end = match self.end_lane.as_deref() {
            Some(end_id) => lanes.iter().position(|l| l.id == end_id)?,
            None => start,
        };
        (end >= start).then_some((start, end))
    }

    /// Inclusive `((start_lane_idx, start_track), (end_lane_idx, end_track))` vertical interval.
    pub fn spanned_row_range(&self, lanes: &[Lane]) -> Option<((usize, u16), (usize, u16))> {
        let (start_idx, end_idx) = self.spanned_lane_range(lanes)?;
        let end_t = self.effective_end_track();
        if end_idx == start_idx && end_t < self.track {
            return None;
        }
        Some(((start_idx, self.track), (end_idx, end_t)))
    }

    /// True if `self` spans `lane_id` (either as its owning lane or within its multi-lane range).
    pub fn occupies_lane(&self, lanes: &[Lane], lane_id: &str) -> bool {
        let Some(target_idx) = lanes.iter().position(|l| l.id == lane_id) else {
            return false;
        };
        self.spanned_lane_range(lanes)
            .is_some_and(|(s, e)| target_idx >= s && target_idx <= e)
    }

    pub fn effective_font(&self) -> &str {
        self.style.font.as_deref().unwrap_or(FONT)
    }

    pub fn effective_font_size(&self) -> f64 {
        self.style.size.map_or(STEP_FONT_SIZE, f64::from)
    }

    pub fn effective_bold(&self) -> bool {
        self.style.bold.unwrap_or(false)
    }
}

/// Minimum fractional connector anchor position along a side (permille, 5%).
pub(crate) const MIN_ANCHOR_PERMILLE: u16 = 50;
/// Default midpoint connector anchor position along a side (permille, 50%).
pub(crate) const DEFAULT_ANCHOR_PERMILLE: u16 = 500;
/// Maximum fractional connector anchor position along a side (permille, 95%).
pub(crate) const MAX_ANCHOR_PERMILLE: u16 = 950;

/// One end of a connector line glued to a step, with an optional manual side and anchor override.
///
/// When `side` is `None`, layout and routing pick the cleanest side automatically.
/// When `anchor` is `None`, layout attaches at the midpoint (or aligns automatically along tall
/// multi-lane shapes' `Left`/`Right` edges to match the connected step).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    pub step: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<u16>,
}

impl End {
    pub fn auto(step: impl Into<String>) -> Self {
        Self {
            step: step.into(),
            side: None,
            anchor: None,
        }
    }

    pub fn with_side(step: impl Into<String>, side: Side) -> Self {
        Self {
            step: step.into(),
            side: Some(side),
            anchor: None,
        }
    }

    pub fn with_side_and_anchor(step: impl Into<String>, side: Side, anchor: Option<u16>) -> Self {
        Self {
            step: step.into(),
            side: Some(side),
            anchor: anchor.map(|a| a.clamp(MIN_ANCHOR_PERMILLE, MAX_ANCHOR_PERMILLE)),
        }
    }
}

/// Maximum number of manual orthogonal waypoints permitted on a single connector.
pub(crate) const MAX_LINE_WAYPOINTS: usize = 32;

/// Discrete integer world-pixel waypoint for user-adjusted orthogonal connector bends.
///
/// Integer coordinates are always finite, implement `Eq + Hash`, and round-trip losslessly
/// across `.drawio` and `.vsdx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Waypoint {
    pub x: i32,
    pub y: i32,
}

impl Waypoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn from_point(pt: Point) -> Self {
        let rx = if pt.x.is_finite() { pt.x.round() } else { 0.0 };
        let ry = if pt.y.is_finite() { pt.y.round() } else { 0.0 };
        Self {
            x: rx.clamp(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32,
            y: ry.clamp(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32,
        }
    }

    pub const fn to_point(self) -> Point {
        Point::new(self.x as f64, self.y as f64)
    }

    /// Encode a slice of waypoints as `"x1,y1<sep>x2,y2..."`, returning `None` when empty.
    pub fn encode_list(via: &[Self], sep: char) -> Option<String> {
        if via.is_empty() {
            return None;
        }
        let mut out = String::new();
        for (idx, wp) in via.iter().take(MAX_LINE_WAYPOINTS).enumerate() {
            if idx > 0 {
                out.push(sep);
            }
            let _ = write!(out, "{},{}", wp.x, wp.y);
        }
        Some(out)
    }

    /// Decode a waypoint list encoded with [`Self::encode_list`], ignoring malformed entries.
    pub fn decode_list(raw: &str, sep: char) -> Vec<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for part in trimmed.split(sep) {
            if out.len() >= MAX_LINE_WAYPOINTS {
                break;
            }
            if let Some(wp) = Self::decode_one(part) {
                out.push(wp);
            }
        }
        out
    }

    /// Encode a single offset/waypoint as `"x,y"`.
    pub fn encode_one(self) -> String {
        format!("{},{}", self.x, self.y)
    }

    /// Decode a single `"x,y"` pair, ignoring malformed entries.
    pub fn decode_one(raw: &str) -> Option<Self> {
        let (xs, ys) = raw.trim().split_once(',')?;
        let x = xs.trim().parse::<i32>().ok()?;
        let y = ys.trim().parse::<i32>().ok()?;
        Some(Self { x, y })
    }
}

/// Maximum absolute pixel offset for a manually dragged connector label (`-400..=400` px).
pub const MAX_LABEL_OFFSET_PX: i32 = 400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub id: String,
    pub from: End,
    pub to: End,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional user-dragged pixel offset `(dx, dy)` relative to the default beside-the-line
    /// connector label position (`None` = automatic beside-the-line placement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_offset: Option<Waypoint>,
    /// Optional user-adjusted orthogonal interior waypoints (empty = automatic routing).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<Waypoint>,
    /// Optional per-connector label font family, size, and weight overrides.
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub style: TextStyle,
}

impl Line {
    pub fn effective_font(&self) -> &str {
        self.style.font.as_deref().unwrap_or(FONT)
    }

    pub fn effective_font_size(&self) -> f64 {
        self.style.size.map_or(LINE_FONT_SIZE, f64::from)
    }

    pub fn effective_bold(&self) -> bool {
        self.style.bold.unwrap_or(false)
    }
}

mod arc_str_serde {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        value: &Arc<str>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(value)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Arc<str>, D::Error> {
        String::deserialize(deserializer).map(Arc::<str>::from)
    }
}

/// Optional custom logo placed in the top-left header box (`None` leaves the logo box blank).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FlowLogo {
    /// Custom logo normalized to PNG (`width x height` pixels), stored as standard base64
    /// behind an `Arc<str>` so cloning `Flow` into undo history shares the payload in O(1).
    Png {
        width: u32,
        height: u32,
        #[serde(with = "arc_str_serde")]
        data_base64: Arc<str>,
    },
}

/// The strict swimlane-column grid flowchart document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub template: String,
    /// Values of template fields, such as title, code, and version.
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    /// Optional custom logo placed in the top-left header box (`None` leaves the box blank).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<FlowLogo>,
    /// Optional brand logo scale percentage (`MIN_LOGO_SCALE_PCT..=MAX_LOGO_SCALE_PCT`, default `100`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_scale_pct: Option<u16>,
    /// Optional header title typography override (defaults to Georgia 18 px bold).
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub title_style: TextStyle,
    /// Optional header code typography override (defaults to Georgia 17 px bold).
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub code_style: TextStyle,
    /// Optional explicit manual page-break column indices (`None` or `Some(vec![])` = page
    /// splitting OFF / single canvas; `Some(cols)` = strictly increasing column indices `> 0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_breaks: Option<Vec<u16>>,
    /// Optional diagram-level and per-column/per-row horizontal and vertical margin/spacing overrides.
    #[serde(default, skip_serializing_if = "LayoutSpacing::is_default")]
    pub spacing: LayoutSpacing,
    pub lanes: Vec<Lane>,
    pub steps: Vec<Step>,
    pub lines: Vec<Line>,
}

impl Flow {
    pub const fn effective_logo_scale_pct(&self) -> u16 {
        match self.logo_scale_pct {
            Some(pct) => pct,
            None => DEFAULT_LOGO_SCALE_PCT,
        }
    }

    pub fn effective_logo_scale(&self) -> f64 {
        f64::from(self.effective_logo_scale_pct()) / 100.0
    }

    pub fn effective_title_font(&self) -> &str {
        self.title_style.font.as_deref().unwrap_or(TITLE_FONT)
    }

    pub fn effective_title_font_size(&self) -> f64 {
        self.title_style.size.map_or(TITLE_FONT_SIZE, f64::from)
    }

    pub fn effective_title_bold(&self) -> bool {
        self.title_style.bold.unwrap_or(true)
    }

    pub fn effective_code_font(&self) -> &str {
        self.code_style.font.as_deref().unwrap_or(TITLE_FONT)
    }

    pub fn effective_code_font_size(&self) -> f64 {
        self.code_style.size.map_or(CODE_FONT_SIZE, f64::from)
    }

    pub fn effective_code_bold(&self) -> bool {
        self.code_style.bold.unwrap_or(true)
    }
}
