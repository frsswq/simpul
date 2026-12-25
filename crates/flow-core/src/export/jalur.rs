//! Import and export for `jalur` `DiagramSpec` JSON (ISO 5807:1985 schema v1.0).
//!
//! Enables zero-coupling round-tripping between `simpul` and `jalur` (`jalur check`,
//! `jalur render`, `@jalur/wasm`) without FFI or external runtime dependencies.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::edits::renumber;
use crate::model::{
    DocumentStyle, End, Flow, Lane, LayoutSpacing, Line, Side, Step, StepKind, TextStyle,
};
use crate::parse::FlowError;
use crate::template::SOP_TEMPLATE;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JalurDiagramSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schema_version: Option<String>,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crossing_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    metadata: Option<JalurMetadata>,
    lanes: Vec<JalurLaneSpec>,
    nodes: Vec<JalurNodeSpec>,
    edges: Vec<JalurEdgeSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct JalurMetadata {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    document_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    effective_date: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    owner: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    approver: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    classification: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JalurLaneSpec {
    id: String,
    title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JalurNodeSpec {
    id: String,
    lane: usize,
    kind: String,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    col: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JalurEdgeSpec {
    id: String,
    from: usize,
    to: usize,
    #[serde(default)]
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from_port: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to_port: Option<String>,
}

fn step_kind_to_jalur(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Start => "Start",
        StepKind::End => "End",
        StepKind::Process => "Process",
        StepKind::Decision => "Decision",
        StepKind::Subprocess => "Subprocess",
    }
}

fn jalur_kind_to_step(kind: &str) -> StepKind {
    match kind.trim() {
        "Start" => StepKind::Start,
        "End" => StepKind::End,
        "Decision" => StepKind::Decision,
        "Subprocess" => StepKind::Subprocess,
        _ => StepKind::Process,
    }
}

fn side_to_jalur_port(side: Side) -> &'static str {
    match side {
        Side::Top => "Top",
        Side::Right => "Right",
        Side::Bottom => "Bottom",
        Side::Left => "Left",
    }
}

fn jalur_port_to_side(port: &str) -> Option<Side> {
    match port.trim() {
        "Top" | "top" => Some(Side::Top),
        "Right" | "right" => Some(Side::Right),
        "Bottom" | "bottom" => Some(Side::Bottom),
        "Left" | "left" => Some(Side::Left),
        _ => None,
    }
}

fn sanitize_id(raw: &str, fallback_prefix: &str, idx: usize, seen: &mut HashSet<String>) -> String {
    let fallback = format!("{fallback_prefix}_{}", idx + 1);
    crate::export::unique_id(raw, &fallback, seen)
}

const MAX_JALUR_COL: u16 = 512;

/// Assign deterministic topological columns for `jalur` nodes that omit `col`.
fn assign_missing_columns(nodes: &[JalurNodeSpec], edges: &[JalurEdgeSpec]) -> Vec<u16> {
    let n = nodes.len();
    let mut cols: Vec<Option<u16>> = nodes
        .iter()
        .map(|node| node.col.map(|c| c.min(MAX_JALUR_COL)))
        .collect();
    if cols.iter().all(Option::is_some) {
        return cols.into_iter().map(|c| c.unwrap_or(0)).collect();
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_deg: Vec<usize> = vec![0; n];
    for edge in edges {
        if edge.from < n && edge.to < n && edge.from != edge.to {
            adj[edge.from].push(edge.to);
            in_deg[edge.to] += 1;
        }
    }

    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut visited: Vec<bool> = vec![false; n];
    for i in 0..n {
        if in_deg[i] == 0 || nodes[i].kind == "Start" {
            if cols[i].is_none() {
                cols[i] = Some(0);
            }
            if !visited[i] {
                visited[i] = true;
                queue.push_back(i);
            }
        }
    }

    while let Some(u) = queue.pop_front() {
        let cur_col = cols[u].unwrap_or(0);
        for &v in &adj[u] {
            let proposed = cur_col.saturating_add(1).min(MAX_JALUR_COL);
            if nodes[v].col.is_none() {
                cols[v] = Some(cols[v].map_or(proposed, |prev| prev.max(proposed)));
            }
            if !visited[v] {
                visited[v] = true;
                queue.push_back(v);
            }
        }
    }

    for (idx, slot) in cols.iter_mut().enumerate() {
        if slot.is_none() {
            *slot = Some(
                u16::try_from(idx)
                    .unwrap_or(MAX_JALUR_COL)
                    .min(MAX_JALUR_COL),
            );
        }
    }
    cols.into_iter().map(|c| c.unwrap_or(0)).collect()
}

/// Export a [`Flow`] as pretty-printed `jalur` `DiagramSpec` JSON (schema v1.0).
pub fn write_jalur_json(flow: &Flow) -> Result<String, FlowError> {
    let title = flow
        .fields
        .get(SOP_TEMPLATE.title_field)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled Flowchart")
        .to_owned();

    let code = flow
        .fields
        .get(SOP_TEMPLATE.code_field)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let metadata = code.map(|document_id| JalurMetadata {
        document_id,
        ..JalurMetadata::default()
    });

    let lane_index: HashMap<&str, usize> = flow
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| (lane.id.as_str(), idx))
        .collect();

    let lanes: Vec<JalurLaneSpec> = flow
        .lanes
        .iter()
        .map(|lane| JalurLaneSpec {
            id: lane.id.clone(),
            title: lane.name.clone(),
        })
        .collect();

    let mut ordered_steps: Vec<&Step> = flow.steps.iter().collect();
    ordered_steps.sort_by(|a, b| {
        let la = lane_index.get(a.lane.as_str()).copied().unwrap_or(0);
        let lb = lane_index.get(b.lane.as_str()).copied().unwrap_or(0);
        a.col
            .cmp(&b.col)
            .then_with(|| la.cmp(&lb))
            .then_with(|| a.track.cmp(&b.track))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut node_index: HashMap<&str, usize> = HashMap::with_capacity(ordered_steps.len());
    let mut nodes: Vec<JalurNodeSpec> = Vec::with_capacity(ordered_steps.len());
    for (idx, step) in ordered_steps.iter().enumerate() {
        node_index.insert(step.id.as_str(), idx);
        let lane = lane_index.get(step.lane.as_str()).copied().unwrap_or(0);
        let label = if step.text.trim().is_empty() {
            step.kind.default_text().to_owned()
        } else {
            step.text.clone()
        };
        nodes.push(JalurNodeSpec {
            id: step.id.clone(),
            lane,
            kind: step_kind_to_jalur(step.kind).to_owned(),
            label,
            col: Some(step.col),
        });
    }

    let mut edges: Vec<JalurEdgeSpec> = Vec::with_capacity(flow.lines.len());
    for line in &flow.lines {
        let (Some(&from), Some(&to)) = (
            node_index.get(line.from.step.as_str()),
            node_index.get(line.to.step.as_str()),
        ) else {
            continue;
        };
        edges.push(JalurEdgeSpec {
            id: line.id.clone(),
            from,
            to,
            label: line.label.clone().unwrap_or_default(),
            from_port: line.from.side.map(|s| side_to_jalur_port(s).to_owned()),
            to_port: line.to.side.map(|s| side_to_jalur_port(s).to_owned()),
        });
    }

    let spec = JalurDiagramSpec {
        schema_version: Some("1.0".to_owned()),
        title,
        direction: Some("Horizontal".to_owned()),
        crossing_style: Some("JumpHop".to_owned()),
        metadata,
        lanes,
        nodes,
        edges,
    };

    serde_json::to_string_pretty(&spec)
        .map_err(|err| FlowError::Validation(format!("failed to serialize jalur JSON: {err}")))
}

/// Import a `jalur` `DiagramSpec` JSON string into a strict-grid [`Flow`].
pub(crate) fn read_jalur_json(input: &str) -> Result<Flow, FlowError> {
    let spec: JalurDiagramSpec = serde_json::from_str(input)
        .map_err(|err| FlowError::Validation(format!("invalid jalur DiagramSpec JSON: {err}")))?;

    if spec.lanes.is_empty() {
        return Err(FlowError::Validation(
            "jalur DiagramSpec JSON must define at least one lane".to_owned(),
        ));
    }

    let mut seen_lane_ids = HashSet::new();
    let lanes: Vec<Lane> = spec
        .lanes
        .iter()
        .enumerate()
        .map(|(idx, lane)| Lane {
            id: sanitize_id(&lane.id, "lane", idx, &mut seen_lane_ids),
            name: if lane.title.trim().is_empty() {
                format!("Role {}", idx + 1)
            } else {
                lane.title.trim().to_owned()
            },
            style: TextStyle::default(),
        })
        .collect();

    let resolved_cols = assign_missing_columns(&spec.nodes, &spec.edges);
    let mut occupied: HashSet<(usize, u16, u16)> = HashSet::new();
    let mut seen_item_ids = HashSet::new();
    let mut steps: Vec<Step> = Vec::with_capacity(spec.nodes.len());

    for (idx, node) in spec.nodes.iter().enumerate() {
        let lane_idx = node.lane.min(lanes.len().saturating_sub(1));
        let col = resolved_cols.get(idx).copied().unwrap_or(0);
        let mut track = 0_u16;
        while occupied.contains(&(lane_idx, col, track)) {
            track = track.checked_add(1).ok_or_else(|| {
                FlowError::Validation(format!(
                    "jalur DiagramSpec JSON exceeds maximum tracks in lane {lane_idx} col {col}"
                ))
            })?;
        }
        occupied.insert((lane_idx, col, track));

        let kind = jalur_kind_to_step(&node.kind);
        let step_id = sanitize_id(&node.id, "step", idx, &mut seen_item_ids);
        let text = if node.label.trim().is_empty() {
            kind.default_text().to_owned()
        } else {
            node.label.clone()
        };

        steps.push(Step {
            id: step_id,
            number: String::new(),
            kind,
            text,
            lane: lanes[lane_idx].id.clone(),
            end_lane: None,
            col,
            track,
            end_track: None,
            document: None,
            document_style: DocumentStyle::Single,
            style: TextStyle::default(),
        });
    }

    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::with_capacity(spec.edges.len());
    let mut lines: Vec<Line> = Vec::with_capacity(spec.edges.len());
    for (idx, edge) in spec.edges.iter().enumerate() {
        let (Some(from_step), Some(to_step)) = (steps.get(edge.from), steps.get(edge.to)) else {
            continue;
        };
        if edge.from == edge.to || !seen_pairs.insert((edge.from, edge.to)) {
            continue;
        }
        let line_id = sanitize_id(&edge.id, "line", idx, &mut seen_item_ids);
        let label = {
            let trimmed = edge.label.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        };
        lines.push(Line {
            id: line_id,
            from: End {
                step: from_step.id.clone(),
                side: edge.from_port.as_deref().and_then(jalur_port_to_side),
                anchor: None,
            },
            to: End {
                step: to_step.id.clone(),
                side: edge.to_port.as_deref().and_then(jalur_port_to_side),
                anchor: None,
            },
            label,
            via: Vec::new(),
            label_offset: None,
            style: TextStyle::default(),
        });
    }

    let mut fields = BTreeMap::new();
    fields.insert(
        SOP_TEMPLATE.title_field.to_owned(),
        spec.title.trim().to_owned(),
    );
    let doc_code = spec
        .metadata
        .as_ref()
        .map(|m| m.document_id.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
        .to_owned();
    fields.insert(SOP_TEMPLATE.code_field.to_owned(), doc_code);

    let raw_flow = Flow {
        id: "jalur-import".to_owned(),
        template: SOP_TEMPLATE.id.to_owned(),
        fields,
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes,
        steps,
        lines,
    };

    let numbered = renumber(&raw_flow);
    numbered.check_invariants().map_err(|err| {
        FlowError::Validation(format!("imported jalur flow invariant error: {err}"))
    })?;
    Ok(numbered)
}
