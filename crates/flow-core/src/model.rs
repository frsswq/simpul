use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::style::{
    CODE_FONT_SIZE, FONT, LANE_FONT, LANE_FONT_SIZE, LINE_FONT_SIZE, STEP_FONT_SIZE, TITLE_FONT,
    TITLE_FONT_SIZE,
};
pub use crate::style::{
    DEFAULT_HORIZONTAL_SPACING, DEFAULT_LOGO_SCALE_PCT, DEFAULT_VERTICAL_SPACING, FONT_PRESETS,
    FONT_SIZE_PRESETS, LOGO_SCALE_STEP_PCT, LayoutSpacing, MAX_FONT_SIZE, MAX_HORIZONTAL_SPACING,
    MAX_LOGO_SCALE_PCT, MAX_VERTICAL_SPACING, MIN_FONT_SIZE, MIN_HORIZONTAL_SPACING,
    MIN_LOGO_SCALE_PCT, MIN_VERTICAL_SPACING, TextStyle,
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
    /// Owning swimlane ID.
    pub lane: String,
    /// Sub-row index inside the owning swimlane (0 by default).
    #[serde(default)]
    pub track: u16,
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

/// One end of a connector line glued to a step, with an optional manual side override.
///
/// When `side` is `None`, layout and routing pick the cleanest side automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    pub step: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
}

impl End {
    pub fn auto(step: impl Into<String>) -> Self {
        Self {
            step: step.into(),
            side: None,
        }
    }

    pub fn with_side(step: impl Into<String>, side: Side) -> Self {
        Self {
            step: step.into(),
            side: Some(side),
        }
    }
}

/// Maximum number of manual orthogonal waypoints permitted on a single connector.
pub const MAX_LINE_WAYPOINTS: usize = 32;

/// Discrete integer world-pixel waypoint for user-adjusted orthogonal connector bends.
///
/// Integer coordinates are always finite, implement `Eq + Hash`, and round-trip losslessly
/// across `.json`, `.drawio`, and `.vsdx`.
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
            let Some((xs, ys)) = part.trim().split_once(',') else {
                continue;
            };
            let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>()) else {
                continue;
            };
            out.push(Self::new(x, y));
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub id: String,
    pub from: End,
    pub to: End,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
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

/// Optional replacement for the top-left flowchart brand mark (`None` uses the template default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FlowLogo {
    /// Hide the logo inside the top-left header box.
    Hidden,
    /// Custom logo normalized to PNG (`width x height` pixels), stored as standard base64.
    Png {
        width: u32,
        height: u32,
        data_base64: String,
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
    /// Optional custom or hidden logo overriding the template brand mark.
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

    /// Verify the structural invariants modeled in `specs/FlowDocument.tla` and `specs/StepPolicy.tla`.
    pub fn check_invariants(&self) -> Result<(), String> {
        if let Some(pct) = self.logo_scale_pct
            && !(MIN_LOGO_SCALE_PCT..=MAX_LOGO_SCALE_PCT).contains(&pct)
        {
            return Err(format!(
                "ValidLogoScale violated: logo scale {pct}% outside {MIN_LOGO_SCALE_PCT}..={MAX_LOGO_SCALE_PCT}"
            ));
        }
        self.title_style.check_valid("header title")?;
        self.code_style.check_valid("header code")?;
        if let Some(FlowLogo::Png {
            width,
            height,
            data_base64,
        }) = &self.logo
            && (*width == 0 || *height == 0 || data_base64.is_empty())
        {
            return Err(
                "ValidCustomLogo violated: PNG logo must have positive size and data".to_owned(),
            );
        }

        if let Some(ref breaks) = self.page_breaks {
            for (idx, &col) in breaks.iter().enumerate() {
                if col == 0 {
                    return Err(
                        "ValidPageBreaks violated: page break column must be > 0".to_owned()
                    );
                }
                if idx > 0 && col <= breaks[idx - 1] {
                    return Err(
                        "ValidPageBreaks violated: page breaks must be strictly increasing"
                            .to_owned(),
                    );
                }
            }
        }

        self.spacing.check_valid()?;

        if self.lanes.is_empty() {
            return Err("AtLeastOneLane violated: flow has no lanes".to_owned());
        }

        let mut lane_ids = HashSet::with_capacity(self.lanes.len());
        for lane in &self.lanes {
            if !lane_ids.insert(lane.id.as_str()) {
                return Err(format!("duplicate lane id \"{}\"", lane.id));
            }
            lane.style.check_valid(&format!("lane \"{}\"", lane.id))?;
        }

        let mut step_ids = HashSet::with_capacity(self.steps.len());
        let mut occupied_slots = HashSet::with_capacity(self.steps.len());
        let mut tracks_per_lane: BTreeMap<&str, HashSet<u16>> = BTreeMap::new();
        for step in &self.steps {
            if !step_ids.insert(step.id.as_str()) {
                return Err(format!("duplicate step id \"{}\"", step.id));
            }
            if !lane_ids.contains(step.lane.as_str()) {
                return Err(format!(
                    "ValidStepLanes violated: step \"{}\" references missing lane \"{}\"",
                    step.id, step.lane
                ));
            }
            if !occupied_slots.insert((step.lane.as_str(), step.track, step.col)) {
                return Err(format!(
                    "UniqueOccupiedSlot violated: duplicate step at lane \"{}\" track {} col {}",
                    step.lane, step.track, step.col
                ));
            }
            tracks_per_lane
                .entry(step.lane.as_str())
                .or_default()
                .insert(step.track);
            if !step.kind.allows_document() {
                if step.document.is_some() || step.document_style != DocumentStyle::Single {
                    return Err(format!(
                        "TerminalNoDocument violated: terminal step \"{}\" cannot carry a document",
                        step.id
                    ));
                }
                if !step.number.is_empty() {
                    return Err(format!(
                        "TerminalNoNumber violated: terminal step \"{}\" cannot carry a number",
                        step.id
                    ));
                }
            }
            if step.document.as_deref() == Some("") {
                return Err(format!(
                    "NoEmptyDocument violated: step \"{}\" has empty Some(\"\") document",
                    step.id
                ));
            }
            if step.document.is_none() && step.document_style != DocumentStyle::Single {
                return Err(format!(
                    "DocumentStyleRequiresDocument violated: step \"{}\" has non-Single document_style without document",
                    step.id
                ));
            }
            step.style.check_valid(&format!("step \"{}\"", step.id))?;
        }

        for (lane_id, tracks) in &tracks_per_lane {
            for t in 0..tracks.len() {
                if !tracks.contains(&(t as u16)) {
                    return Err(format!(
                        "CompactLaneTracks violated: lane \"{lane_id}\" has gap before track {t}"
                    ));
                }
            }
        }

        let mut line_ids = HashSet::with_capacity(self.lines.len());
        let mut directed_pairs = HashSet::with_capacity(self.lines.len());
        for line in &self.lines {
            if !line_ids.insert(line.id.as_str()) {
                return Err(format!("duplicate line id \"{}\"", line.id));
            }
            if step_ids.contains(line.id.as_str()) {
                return Err(format!(
                    "DisjointStepLineIds violated: line id \"{}\" collides with a step id",
                    line.id
                ));
            }
            if line.label.as_deref() == Some("") {
                return Err(format!(
                    "NoEmptyLabel violated: line \"{}\" has empty Some(\"\") label",
                    line.id
                ));
            }
            if !step_ids.contains(line.from.step.as_str())
                || !step_ids.contains(line.to.step.as_str())
            {
                return Err(format!(
                    "ValidLineEndpoints violated: line \"{}\" connects \"{}\" -> \"{}\"",
                    line.id, line.from.step, line.to.step
                ));
            }
            if line.from.step == line.to.step {
                return Err(format!(
                    "NoSelfLoops violated: line \"{}\" connects step \"{}\" to itself",
                    line.id, line.from.step
                ));
            }
            if !directed_pairs.insert((line.from.step.as_str(), line.to.step.as_str())) {
                return Err(format!(
                    "NoDuplicateDirectedLines violated: duplicate line \"{}\" -> \"{}\"",
                    line.from.step, line.to.step
                ));
            }
            if line.via.len() > MAX_LINE_WAYPOINTS {
                return Err(format!(
                    "BoundedWaypoints violated: line \"{}\" has {} waypoints (limit {MAX_LINE_WAYPOINTS})",
                    line.id,
                    line.via.len()
                ));
            }
            line.style.check_valid(&format!("line \"{}\"", line.id))?;
        }

        Ok(())
    }
}
