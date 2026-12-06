//! Live conformance trace recorder for `specs/MultiLaneGrid.tla`.
//!
//! Exercises real `flow-core` multi-row and partial cross-lane edits (same-lane 2-row spans,
//! partial cross-lane spans such as `(l1, 1)..=(l2, 0)`, track insertion above/inside/below,
//! lane insertion inside a span, lane reorder, lane removal, column insert/delete, and row gaps)
//! and emits `MultiLaneGrid.jsonl` for `everystate conform`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use flow_core::{
    DocumentStyle, Flow, GridSlot, Lane, LayoutSpacing, Step, StepKind, TextStyle, delete_column,
    insert_column, insert_lane_at, move_step_to_new_track, move_step_to_slot, place_step,
    place_step_in_new_track, remove_items, remove_lane, reorder_lane, set_row_gap,
    set_step_row_span,
};
use serde_json::{Map, Value, json};

use crate::conformance::TraceWriter;

const STEP_IDS: [&str; 2] = ["s1", "s2"];

struct MultiLaneIds {
    step_real_to_tla: HashMap<String, String>,
    lane_real_to_tla: HashMap<String, String>,
}

impl MultiLaneIds {
    fn new() -> Self {
        let mut step_real_to_tla = HashMap::new();
        step_real_to_tla.insert("s1".to_owned(), "s1".to_owned());
        let mut lane_real_to_tla = HashMap::new();
        lane_real_to_tla.insert("l1".to_owned(), "l1".to_owned());
        lane_real_to_tla.insert("l2".to_owned(), "l2".to_owned());
        Self {
            step_real_to_tla,
            lane_real_to_tla,
        }
    }

    fn bind_step(&mut self, real: &str, tla: &str) {
        self.step_real_to_tla
            .insert(real.to_owned(), tla.to_owned());
    }

    fn bind_lane(&mut self, real: &str, tla: &str) {
        self.lane_real_to_tla
            .insert(real.to_owned(), tla.to_owned());
    }

    fn tla_lane<'a>(&'a self, real: &'a str) -> &'a str {
        self.lane_real_to_tla.get(real).map_or(real, String::as_str)
    }

    fn tla_step<'a>(&'a self, real: &'a str) -> &'a str {
        self.step_real_to_tla.get(real).map_or(real, String::as_str)
    }

    fn abstract_flow(&self, flow: &Flow) -> Result<Value, String> {
        flow.check_invariants()?;

        let lane_seq: Vec<Value> = flow
            .lanes
            .iter()
            .map(|l| Value::String(self.tla_lane(&l.id).to_owned()))
            .collect();

        let mut steps_set: Vec<Value> = Vec::new();
        let mut step_lane = Map::new();
        let mut step_track = Map::new();
        let mut step_end_lane = Map::new();
        let mut step_end_track = Map::new();
        let mut step_col = Map::new();
        for sid in STEP_IDS {
            step_lane.insert(sid.to_owned(), json!("none"));
            step_track.insert(sid.to_owned(), json!(99));
            step_end_lane.insert(sid.to_owned(), json!("none"));
            step_end_track.insert(sid.to_owned(), json!(99));
            step_col.insert(sid.to_owned(), json!(99));
        }

        for s in &flow.steps {
            let sid = self.tla_step(&s.id);
            steps_set.push(Value::String(sid.to_owned()));
            step_lane.insert(
                sid.to_owned(),
                Value::String(self.tla_lane(&s.lane).to_owned()),
            );
            step_track.insert(sid.to_owned(), json!(s.track));
            step_end_lane.insert(
                sid.to_owned(),
                Value::String(self.tla_lane(s.effective_end_lane()).to_owned()),
            );
            step_end_track.insert(sid.to_owned(), json!(s.effective_end_track()));
            step_col.insert(sid.to_owned(), json!(s.col));
        }

        steps_set.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        let mut row_gaps: Vec<Value> = Vec::new();
        for (lane_id, tracks) in &flow.spacing.row_gaps {
            let tla_l = self.tla_lane(lane_id);
            for &track in tracks.keys() {
                row_gaps.push(json!([tla_l, track]));
            }
        }

        Ok(json!({
            "laneSeq": lane_seq,
            "steps": steps_set,
            "stepLane": Value::Object(step_lane),
            "stepTrack": Value::Object(step_track),
            "stepEndLane": Value::Object(step_end_lane),
            "stepEndTrack": Value::Object(step_end_track),
            "stepCol": Value::Object(step_col),
            "rowGaps": row_gaps,
        }))
    }
}

pub(crate) fn record_multi_lane_grid(path: &Path) -> Result<(), String> {
    let mut trace = TraceWriter::create(path)?;
    let mut ids = MultiLaneIds::new();

    let mut flow = Flow {
        id: "mlg-conform".to_owned(),
        template: "sop".to_owned(),
        fields: BTreeMap::new(),
        logo: None,
        logo_scale_pct: None,
        title_style: TextStyle::default(),
        code_style: TextStyle::default(),
        page_breaks: None,
        spacing: LayoutSpacing::default(),
        lanes: vec![
            Lane {
                id: "l1".to_owned(),
                name: "Lane 1".to_owned(),
                style: TextStyle::default(),
            },
            Lane {
                id: "l2".to_owned(),
                name: "Lane 2".to_owned(),
                style: TextStyle::default(),
            },
        ],
        steps: vec![Step {
            id: "s1".to_owned(),
            number: "1".to_owned(),
            kind: StepKind::Process,
            text: "One".to_owned(),
            lane: "l1".to_owned(),
            end_lane: None,
            track: 0,
            end_track: None,
            col: 0,
            document: None,
            document_style: DocumentStyle::Single,
            style: TextStyle::default(),
        }],
        lines: Vec::new(),
    };
    trace.init(ids.abstract_flow(&flow)?)?;

    // 1. Place s2 in new track 0 of l1 (shifts s1 down to track 1), then span s1 across (l1, 1)..=(l2, 0).
    let (next_flow, Some(s2_id)) = place_step_in_new_track(&flow, StepKind::Process, "l1", 0, 0)
    else {
        return Err("MultiLaneGrid trace place_step_in_new_track failed".to_owned());
    };
    flow = next_flow;
    ids.bind_step(&s2_id, "s2");
    trace.step(
        "PlaceStepInNewTrack",
        Some(vec![json!("s2"), json!("l1"), json!(0), json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    // Partial cross-lane span: s1 covers ONLY row 1 of l1 + row 0 of l2, while s2 stays at (l1, 0)!
    flow = set_step_row_span(&flow, "s1", "l1", 1, "l2", 0);
    trace.step(
        "SetStepRowSpan",
        Some(vec![
            json!("s1"),
            json!("l1"),
            json!(1),
            json!("l2"),
            json!(0),
        ]),
        ids.abstract_flow(&flow)?,
    )?;

    // 2. Set row gap on (l1, 1), then move s2 to (l2, 1, col=0) directly below partial-span s1!
    flow = set_row_gap(&flow, "l1", 1, Some(64));
    trace.step(
        "SetRowGap",
        Some(vec![json!("l1"), json!(1)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = move_step_to_new_track(&flow, &s2_id, "l2", 1, 0);
    trace.step(
        "MoveStepToNewTrack",
        Some(vec![json!("s2"), json!("l2"), json!(1), json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 3. Insert l3 strictly inside s1's cross-lane span (between l1 and l2 -> 1-based pos 2).
    let (next_flow, l3_id) = insert_lane_at(&flow, 1, "Middle Lane");
    flow = next_flow;
    ids.bind_lane(&l3_id, "l3");
    trace.step(
        "InsertLaneAt",
        Some(vec![json!("l3"), json!(2)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 4. InsertColumn(0) shifts both steps right to col 1, then ReorderLane("l3", 1) swaps l3 above l1.
    flow = insert_column(&flow, 0);
    trace.step(
        "InsertColumn",
        Some(vec![json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = reorder_lane(&flow, &l3_id, 0);
    trace.step(
        "ReorderLane",
        Some(vec![json!("l3"), json!(1)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 5. RemoveLane("l1") shrinks s1 into l2 while s2 stays at (l2, 1).
    flow = remove_lane(&flow, "l1");
    trace.step(
        "RemoveLane",
        Some(vec![json!("l1")]),
        ids.abstract_flow(&flow)?,
    )?;

    // 6. Move s2 to col 0 so s1 can expand into a same-lane 2-row span (l2, 0)..=(l2, 1)!
    flow = move_step_to_slot(&flow, &s2_id, GridSlot::new("l2", 1, 0));
    trace.step(
        "MoveOrSwapStep",
        Some(vec![json!("s2"), json!("l2"), json!(1), json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = set_step_row_span(&flow, "s1", "l2", 0, "l2", 1);
    trace.step(
        "SetStepRowSpan",
        Some(vec![
            json!("s1"),
            json!("l2"),
            json!(0),
            json!("l2"),
            json!(1),
        ]),
        ids.abstract_flow(&flow)?,
    )?;

    // 7. Set row gap on (l2, 1), clear it, DeleteColumn(0) removes s2 while s1 keeps 2 rows, then RemoveStep.
    flow = set_row_gap(&flow, "l2", 1, Some(60));
    trace.step(
        "SetRowGap",
        Some(vec![json!("l2"), json!(1)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = set_row_gap(&flow, "l2", 1, None);
    trace.step(
        "ClearRowGap",
        Some(vec![json!("l2"), json!(1)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = delete_column(&flow, 0);
    trace.step(
        "DeleteColumn",
        Some(vec![json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    let (next_flow, Some(s2_again)) =
        place_step(&flow, StepKind::Process, GridSlot::new(&l3_id, 0, 0))
    else {
        return Err("MultiLaneGrid trace place_step failed".to_owned());
    };
    flow = next_flow;
    ids.bind_step(&s2_again, "s2");
    trace.step(
        "PlaceStep",
        Some(vec![json!("s2"), json!("l3"), json!(0), json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = remove_items(&flow, &HashSet::from([s2_again]));
    trace.step(
        "RemoveStep",
        Some(vec![json!("s2")]),
        ids.abstract_flow(&flow)?,
    )?;

    trace.finish()
}
