//! JSON parsing, validation, serialization, and legacy pixel-JSON grid migration.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;
use thiserror::Error;

use crate::edits::{compact_lane_tracks, prune_spacing_for_flow};
use crate::model::{
    DEFAULT_LOGO_SCALE_PCT, DocumentStyle, End, Flow, FlowLogo, Lane, LayoutSpacing, Line,
    MAX_LINE_WAYPOINTS, MAX_LOGO_SCALE_PCT, MIN_LOGO_SCALE_PCT, Point, Side, Step, StepKind,
    TextStyle, Waypoint,
};
use crate::quantize::{RawPlacedStep, quantize_steps_to_grid};
use crate::workbook::{Workbook, parse_workbook_json};

#[derive(Debug, Error)]
pub enum FlowError {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("validation error: {0}")]
    Validation(String),
}

#[derive(Debug, Deserialize)]
struct WireFlow {
    id: String,
    template: String,
    #[serde(default)]
    fields: BTreeMap<String, String>,
    #[serde(default)]
    logo: Option<FlowLogo>,
    #[serde(default)]
    logo_scale_pct: Option<u16>,
    #[serde(default)]
    title_style: TextStyle,
    #[serde(default)]
    code_style: TextStyle,
    #[serde(default)]
    page_breaks: Option<Vec<u16>>,
    #[serde(default)]
    spacing: LayoutSpacing,
    lanes: Vec<WireLane>,
    steps: Vec<WireStep>,
    lines: Vec<WireLine>,
}

#[derive(Debug, Deserialize)]
struct WireLane {
    id: String,
    name: String,
    #[serde(default)]
    style: TextStyle,
}

#[derive(Debug, Deserialize)]
struct WireStep {
    id: String,
    #[serde(default)]
    number: String,
    kind: StepKind,
    #[serde(default)]
    text: String,
    lane: String,
    #[serde(default)]
    end_lane: Option<String>,
    #[serde(default)]
    track: Option<u16>,
    #[serde(default)]
    col: Option<u16>,
    // Legacy pixel fields for seamless upgrade of older `.json` documents.
    #[serde(default)]
    x: Option<f64>,
    #[serde(default)]
    y: Option<f64>,
    #[serde(default)]
    width: Option<f64>,
    #[serde(default)]
    height: Option<f64>,
    #[serde(default)]
    document: Option<String>,
    #[serde(default)]
    document_style: DocumentStyle,
    #[serde(default)]
    style: TextStyle,
}

#[derive(Debug, Deserialize)]
struct WireEnd {
    step: String,
    #[serde(default)]
    side: Option<Side>,
}

#[derive(Debug, Deserialize)]
struct WireWaypoint {
    x: f64,
    y: f64,
}

#[derive(Debug, Deserialize)]
struct WireLine {
    id: String,
    from: WireEnd,
    to: WireEnd,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    via: Vec<WireWaypoint>,
    #[serde(default)]
    style: TextStyle,
}

/// Parse and validate a flowchart JSON document (native grid format or legacy pixel format).
pub fn parse_flow_json(input: &str) -> Result<Flow, FlowError> {
    let wire: WireFlow = serde_json::from_str(input)?;

    if wire.lanes.is_empty() {
        return Err(FlowError::Validation(
            "flow must contain at least one lane".to_owned(),
        ));
    }

    let mut lane_ids: HashSet<String> = HashSet::with_capacity(wire.lanes.len());
    let mut lanes: Vec<Lane> = Vec::with_capacity(wire.lanes.len());
    for (index, lane) in wire.lanes.into_iter().enumerate() {
        if !lane_ids.insert(lane.id.clone()) {
            return Err(FlowError::Validation(format!(
                "lanes[{index}] duplicates lane id \"{}\"",
                lane.id
            )));
        }
        lanes.push(Lane {
            id: lane.id,
            name: lane.name,
            style: lane.style.sanitized(),
        });
    }
    let fallback_lane = lanes[0].id.clone();

    let mut step_ids: HashSet<String> = HashSet::with_capacity(wire.steps.len());
    let all_grid_native = wire.steps.iter().all(|s| s.col.is_some());

    let steps: Vec<Step> = if all_grid_native {
        let mut occupied: HashSet<(String, u16, u16)> = HashSet::with_capacity(wire.steps.len());
        let mut out = Vec::with_capacity(wire.steps.len());
        for (index, step) in wire.steps.into_iter().enumerate() {
            if !step_ids.insert(step.id.clone()) {
                return Err(FlowError::Validation(format!(
                    "steps[{index}] duplicates step id \"{}\"",
                    step.id
                )));
            }
            let lane = if lane_ids.contains(&step.lane) {
                step.lane
            } else {
                fallback_lane.clone()
            };
            let col = step.col.unwrap_or(0);
            let mut track = step.track.unwrap_or(0);
            while occupied.contains(&(lane.clone(), track, col)) {
                let Some(next_track) = track.checked_add(1) else {
                    return Err(FlowError::Validation(format!(
                        "steps[{index}] exhausted available tracks in lane \"{lane}\" col {col}"
                    )));
                };
                track = next_track;
            }
            occupied.insert((lane.clone(), track, col));

            let allows_doc = step.kind.allows_document();
            let document = if allows_doc {
                step.document.filter(|s| !s.is_empty())
            } else {
                None
            };
            let document_style = if document.is_some() {
                step.document_style
            } else {
                DocumentStyle::Single
            };

            out.push(Step {
                id: step.id,
                number: if allows_doc {
                    step.number
                } else {
                    String::new()
                },
                kind: step.kind,
                text: step.text,
                lane,
                end_lane: if allows_doc { step.end_lane } else { None },
                track,
                col,
                document,
                document_style,
                style: step.style.sanitized(),
            });
        }
        compact_lane_tracks(&mut out);
        out
    } else {
        let mut raw = Vec::with_capacity(wire.steps.len());
        for (index, step) in wire.steps.into_iter().enumerate() {
            if !step_ids.insert(step.id.clone()) {
                return Err(FlowError::Validation(format!(
                    "steps[{index}] duplicates step id \"{}\"",
                    step.id
                )));
            }
            let (def_w, def_h) = step.kind.default_size();
            let x = step.x.unwrap_or(0.0);
            let y = step.y.unwrap_or(0.0);
            let w = step.width.unwrap_or(def_w);
            let h = step.height.unwrap_or(def_h);
            let center_x = x + w / 2.0;
            let center_y = y + h / 2.0;
            if !x.is_finite()
                || !y.is_finite()
                || !w.is_finite()
                || !h.is_finite()
                || !center_x.is_finite()
                || !center_y.is_finite()
            {
                return Err(FlowError::Validation(format!(
                    "steps[{index}] has non-finite legacy coordinates"
                )));
            }
            raw.push(RawPlacedStep {
                id: step.id,
                number: step.number,
                kind: step.kind,
                text: step.text,
                lane: step.lane,
                end_lane: step.end_lane,
                center_x,
                center_y,
                document: step.document,
                document_style: step.document_style,
                explicit_col: step.col,
                explicit_track: step.track,
                style: step.style.sanitized(),
            });
        }
        quantize_steps_to_grid(&lanes, raw)
    };

    let mut line_ids: HashSet<String> = HashSet::with_capacity(wire.lines.len());
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    let mut lines: Vec<Line> = Vec::with_capacity(wire.lines.len());
    for (index, line) in wire.lines.into_iter().enumerate() {
        let where_label = format!("lines[{index}]");
        if !line_ids.insert(line.id.clone()) {
            return Err(FlowError::Validation(format!(
                "{where_label} duplicates line id \"{}\"",
                line.id
            )));
        }
        if step_ids.contains(line.id.as_str()) {
            return Err(FlowError::Validation(format!(
                "{where_label} id \"{}\" collides with a step id",
                line.id
            )));
        }
        if !step_ids.contains(line.from.step.as_str()) || !step_ids.contains(line.to.step.as_str())
        {
            return Err(FlowError::Validation(format!(
                "{where_label} goes to a step that does not exist"
            )));
        }
        if line.from.step == line.to.step {
            return Err(FlowError::Validation(format!(
                "{where_label} cannot connect a step to itself"
            )));
        }
        if !seen_pairs.insert((line.from.step.clone(), line.to.step.clone())) {
            return Err(FlowError::Validation(format!(
                "{where_label} duplicates an existing directed connector"
            )));
        }
        if line.via.len() > MAX_LINE_WAYPOINTS {
            return Err(FlowError::Validation(format!(
                "{where_label} exceeds maximum waypoint count ({MAX_LINE_WAYPOINTS})"
            )));
        }
        let mut via = Vec::with_capacity(line.via.len());
        for wp in line.via {
            if !wp.x.is_finite() || !wp.y.is_finite() {
                return Err(FlowError::Validation(format!(
                    "{where_label} has non-finite waypoint coordinates"
                )));
            }
            via.push(Waypoint::from_point(Point::new(wp.x, wp.y)));
        }
        lines.push(Line {
            id: line.id,
            from: End {
                step: line.from.step,
                side: line.from.side,
            },
            to: End {
                step: line.to.step,
                side: line.to.side,
            },
            label: line.label.filter(|s| !s.is_empty()),
            via,
            style: line.style.sanitized(),
        });
    }

    let logo_scale_pct = wire
        .logo_scale_pct
        .map(|v| v.clamp(MIN_LOGO_SCALE_PCT, MAX_LOGO_SCALE_PCT))
        .filter(|&v| v != DEFAULT_LOGO_SCALE_PCT);

    let mut spacing = wire.spacing.sanitized();
    prune_spacing_for_flow(&lanes, &steps, &mut spacing);

    let flow = Flow {
        id: wire.id,
        template: wire.template,
        fields: wire.fields,
        logo: wire.logo,
        logo_scale_pct,
        title_style: wire.title_style.sanitized(),
        code_style: wire.code_style.sanitized(),
        page_breaks: wire.page_breaks.filter(|b| !b.is_empty()),
        spacing,
        lanes,
        steps,
        lines,
    };

    if let Err(err) = flow.check_invariants() {
        return Err(FlowError::Validation(err));
    }
    Ok(flow)
}

/// Serialize a flowchart to pretty-printed JSON.
pub fn write_flow_json(flow: &Flow) -> Result<String, FlowError> {
    Ok(serde_json::to_string_pretty(flow)?)
}

/// Validated `Flow` loaded from `.vsdx`, `.drawio`, or `.json`, along with source page metadata
/// and any non-fatal import warnings (such as multi-page files where only page 1 was imported).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFlow {
    pub flow: Flow,
    pub source_pages: usize,
    pub warnings: Vec<String>,
}

impl LoadedFlow {
    pub fn from_pages(flow: Flow, source_pages: usize) -> Self {
        let pages = source_pages.max(1);
        let mut warnings = Vec::new();
        if pages > 1 {
            warnings.push(format!(
                "Opened page 1 of {pages}; additional pages were not imported."
            ));
        }
        Self {
            flow,
            source_pages: pages,
            warnings,
        }
    }
}

/// Load a Simpul flowchart from `.vsdx` (default native Visio archive), `.drawio` XML,
/// or `.json` bytes.
pub fn load_flow_bytes(bytes: &[u8]) -> Result<Flow, FlowError> {
    load_flow_bytes_with_info(bytes).map(|loaded| loaded.flow)
}

/// Load a Simpul flowchart from `.vsdx`, `.drawio`, or `.json` bytes along with source page count
/// and any non-fatal import warnings.
pub fn load_flow_bytes_with_info(bytes: &[u8]) -> Result<LoadedFlow, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_vsdx_with_info(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation("file is not valid UTF-8 or Visio archive".to_owned())
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_drawio_with_info(trimmed);
    }
    Ok(LoadedFlow::from_pages(parse_flow_json(trimmed)?, 1))
}

/// Load a multi-sheet Simpul [`Workbook`] from `.vsdx`, `.drawio`, or `.json` bytes.
pub fn load_workbook_bytes(bytes: &[u8]) -> Result<Workbook, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_workbook_vsdx(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation("file is not valid UTF-8 or Visio archive".to_owned())
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_workbook_drawio(trimmed);
    }
    parse_workbook_json(trimmed)
}
