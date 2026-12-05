use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub id: String,
    pub name: String,
    /// Lane height in pixels. Lanes are stacked from the top in list order.
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    /// The step number shown in the top-left corner box (process steps only), e.g. "9a".
    pub number: String,
    pub kind: StepKind,
    pub text: String,
    pub lane: String,
    /// Top-left corner on the page in pixels (96 px/in).
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Optional document produced by the step, rendered at its bottom-right corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// True when the user placed or resized the step, so future Tidy keeps it in place.
    #[serde(default)]
    pub pinned: bool,
}

impl Step {
    pub const fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }

    pub fn center(&self) -> Point {
        self.rect().center()
    }
}

/// One end of a connector line: a point on a side of a step, `at` from 0 (left/top) to 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct End {
    pub step: String,
    pub side: Side,
    pub at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub id: String,
    pub from: End,
    pub to: End,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// User-adjusted bend points between the two ends, in order. Empty for automatic routing.
    #[serde(default)]
    pub via: Vec<Point>,
    #[serde(default)]
    pub pinned: bool,
}

/// The flowchart document saved to `.json` and consumed by the editor and exporters.
///
/// Units are pixels at 96 per inch, origin at top-left, Y increasing downward.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub template: String,
    /// Values of template fields, such as title, code, and version.
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    pub lanes: Vec<Lane>,
    pub steps: Vec<Step>,
    pub lines: Vec<Line>,
}

impl Flow {
    /// Verify the structural invariants modeled in `specs/FlowDocument.tla`.
    pub fn check_invariants(&self) -> Result<(), String> {
        if self.lanes.is_empty() {
            return Err("AtLeastOneLane violated: flow has no lanes".to_owned());
        }

        let mut lane_ids = HashSet::with_capacity(self.lanes.len());
        for lane in &self.lanes {
            if !lane_ids.insert(lane.id.as_str()) {
                return Err(format!("duplicate lane id \"{}\"", lane.id));
            }
            if !lane.height.is_finite() || lane.height <= 0.0 {
                return Err(format!(
                    "lane \"{}\" has invalid height {}",
                    lane.id, lane.height
                ));
            }
        }

        let mut step_ids = HashSet::with_capacity(self.steps.len());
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
            if !step.x.is_finite()
                || !step.y.is_finite()
                || !step.width.is_finite()
                || !step.height.is_finite()
                || step.width <= 0.0
                || step.height <= 0.0
            {
                return Err(format!("step \"{}\" has invalid geometry", step.id));
            }
        }

        let mut line_ids = HashSet::with_capacity(self.lines.len());
        let mut directed_pairs = HashSet::with_capacity(self.lines.len());
        for line in &self.lines {
            if !line_ids.insert(line.id.as_str()) {
                return Err(format!("duplicate line id \"{}\"", line.id));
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
            if !line.from.at.is_finite()
                || !(0.0..=1.0).contains(&line.from.at)
                || !line.to.at.is_finite()
                || !(0.0..=1.0).contains(&line.to.at)
            {
                return Err(format!(
                    "line \"{}\" has out-of-range endpoint offset",
                    line.id
                ));
            }
            if line.pinned == line.via.is_empty() {
                return Err(format!(
                    "Pinned/HasVia invariant violated on line \"{}\": pinned={}, via.len()={}",
                    line.id,
                    line.pinned,
                    line.via.len()
                ));
            }
            if line
                .via
                .iter()
                .any(|p| !p.x.is_finite() || !p.y.is_finite())
            {
                return Err(format!("line \"{}\" has non-finite bend point", line.id));
            }
        }

        Ok(())
    }
}
