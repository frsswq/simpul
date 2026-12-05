//! Visual style constants shared by the editor, draw.io export, and Visio export.
//!
//! Units are 96 px/in pixels (so 12 px equals 9 pt in Visio).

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
