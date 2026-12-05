//! JSON parsing, validation, and serialization matching `web/src/model/flow.ts`.

use std::collections::HashSet;

use thiserror::Error;

use crate::model::{Flow, Point};

#[derive(Debug, Error)]
pub enum FlowError {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("validation error: {0}")]
    Validation(String),
}

fn check_finite(value: f64, where_label: &str) -> Result<f64, FlowError> {
    if !value.is_finite() {
        return Err(FlowError::Validation(format!(
            "{where_label} must be a finite number"
        )));
    }
    Ok(value)
}

fn check_point(point: Point, where_label: &str) -> Result<Point, FlowError> {
    Ok(Point::new(
        check_finite(point.x, &format!("{where_label}.x"))?,
        check_finite(point.y, &format!("{where_label}.y"))?,
    ))
}

/// Parse and validate a flowchart JSON document.
pub fn parse_flow_json(input: &str) -> Result<Flow, FlowError> {
    let mut flow: Flow = serde_json::from_str(input)?;

    if flow.lanes.is_empty() {
        return Err(FlowError::Validation(
            "flow must contain at least one lane".to_owned(),
        ));
    }

    for (index, lane) in flow.lanes.iter_mut().enumerate() {
        let h = check_finite(lane.height, &format!("lanes[{index}].height"))?;
        lane.height = h.max(40.0);
    }

    let mut lane_ids: HashSet<&str> = HashSet::with_capacity(flow.lanes.len());
    for (index, lane) in flow.lanes.iter().enumerate() {
        if !lane_ids.insert(lane.id.as_str()) {
            return Err(FlowError::Validation(format!(
                "lanes[{index}] duplicates lane id \"{}\"",
                lane.id
            )));
        }
    }
    let fallback_lane = flow.lanes[0].id.clone();

    for (index, step) in flow.steps.iter_mut().enumerate() {
        let where_label = format!("steps[{index}]");
        step.x = check_finite(step.x, &format!("{where_label}.x"))?;
        step.y = check_finite(step.y, &format!("{where_label}.y"))?;
        step.width = check_finite(step.width, &format!("{where_label}.width"))?.max(20.0);
        step.height = check_finite(step.height, &format!("{where_label}.height"))?.max(20.0);
        if !lane_ids.contains(step.lane.as_str()) {
            step.lane.clone_from(&fallback_lane);
        }
        if !step.kind.allows_document() || step.document.as_deref() == Some("") {
            step.document = None;
        }
    }

    let mut step_ids: HashSet<&str> = HashSet::with_capacity(flow.steps.len());
    for (index, step) in flow.steps.iter().enumerate() {
        if !step_ids.insert(step.id.as_str()) {
            return Err(FlowError::Validation(format!(
                "steps[{index}] duplicates step id \"{}\"",
                step.id
            )));
        }
    }

    let mut line_ids: HashSet<String> = HashSet::with_capacity(flow.lines.len());
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();
    for (index, line) in flow.lines.iter_mut().enumerate() {
        let where_label = format!("lines[{index}]");
        if !line_ids.insert(line.id.clone()) {
            return Err(FlowError::Validation(format!(
                "{where_label} duplicates line id \"{}\"",
                line.id
            )));
        }
        line.from.at =
            check_finite(line.from.at, &format!("{where_label}.from.at"))?.clamp(0.0, 1.0);
        line.to.at = check_finite(line.to.at, &format!("{where_label}.to.at"))?.clamp(0.0, 1.0);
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
        for (via_idx, point) in line.via.iter_mut().enumerate() {
            *point = check_point(*point, &format!("{where_label}.via[{via_idx}]"))?;
        }
        line.pinned = !line.via.is_empty();
        if line.label.as_deref() == Some("") {
            line.label = None;
        }
    }

    debug_assert!(
        flow.check_invariants().is_ok(),
        "parsed flow violated invariants: {:?}",
        flow.check_invariants()
    );
    Ok(flow)
}

/// Serialize a flowchart to pretty-printed JSON.
pub fn write_flow_json(flow: &Flow) -> Result<String, FlowError> {
    Ok(serde_json::to_string_pretty(flow)?)
}

/// Load a Simpul flowchart from `.vsdx` (default native Visio archive), `.drawio` XML,
/// or legacy `.json` bytes.
pub fn load_flow_bytes(bytes: &[u8]) -> Result<Flow, FlowError> {
    if bytes.starts_with(b"PK\x03\x04") {
        return crate::export::vsdx::read_vsdx(bytes);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        FlowError::Validation("file is not valid UTF-8 or Visio archive".to_owned())
    })?;
    let trimmed = text.trim_start();
    if trimmed.starts_with('<') {
        return crate::export::drawio::read_drawio(trimmed);
    }
    parse_flow_json(trimmed)
}
