//! Conformance trace recorders for `flow-core` TLA+ specifications:
//! - `specs/StepPolicy.tla`
//! - `specs/UndoHistory.tla`
//! - `specs/FlowDocument.tla`
//!
//! Each recorder executes real `flow-core` functions, abstracts the resulting Rust state into the
//! matching TLA+ state space, and writes JSON Lines observations consumed by `everystate conform`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Write as _};
use std::path::Path;
use std::time::{Duration, Instant};

use flow_core::{
    DocumentStyle, End, Flow, GridSlot, History, Lane, LayoutSpacing, Line, Step, StepKind,
    TextStyle, Waypoint, add_lane, add_line, delete_column, insert_column, move_step_to_new_track,
    move_step_to_slot, new_flow, place_step, place_step_in_new_track, reconnect_line, remove_items,
    remove_lane, renumber, reset_line_via, set_document, set_document_style, set_line_via,
    set_step_end_lane, toggle_step_number, update_step_kind, update_step_number,
};
use serde_json::{Map, Value, json};

/// Emit conformance traces for all `flow-core` TLA+ specs into `traces_dir`.
pub(crate) fn write_core_traces(traces_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(traces_dir)
        .map_err(|e| format!("failed creating traces dir {}: {e}", traces_dir.display()))?;
    record_step_policy(&traces_dir.join("StepPolicy.jsonl"))?;
    record_undo_history(&traces_dir.join("UndoHistory.jsonl"))?;
    record_flow_document(&traces_dir.join("FlowDocument.jsonl"))?;
    crate::conformance_multilane::record_multi_lane_grid(&traces_dir.join("MultiLaneGrid.jsonl"))?;
    Ok(())
}

pub(crate) struct TraceWriter {
    writer: BufWriter<File>,
}

impl TraceWriter {
    pub(crate) fn create(path: &Path) -> Result<Self, String> {
        let file = File::create(path)
            .map_err(|e| format!("failed creating trace {}: {e}", path.display()))?;
        Ok(Self {
            writer: BufWriter::new(file),
        })
    }

    pub(crate) fn init(&mut self, state: Value) -> Result<(), String> {
        let line = json!({ "state": state });
        self.write_value(&line)
    }

    pub(crate) fn step(
        &mut self,
        action: &str,
        params: Option<Vec<Value>>,
        state: Value,
    ) -> Result<(), String> {
        let mut obj = Map::new();
        obj.insert("action".to_owned(), Value::String(action.to_owned()));
        if let Some(p) = params {
            obj.insert("params".to_owned(), Value::Array(p));
        }
        obj.insert("state".to_owned(), state);
        self.write_value(&Value::Object(obj))
    }

    fn write_value(&mut self, value: &Value) -> Result<(), String> {
        serde_json::to_writer(&mut self.writer, value)
            .map_err(|e| format!("failed serializing trace observation: {e}"))?;
        self.writer
            .write_all(b"\n")
            .map_err(|e| format!("failed writing trace newline: {e}"))
    }

    pub(crate) fn finish(mut self) -> Result<(), String> {
        self.writer
            .flush()
            .map_err(|e| format!("failed flushing trace: {e}"))
    }
}

fn kind_name(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Process => "process",
        StepKind::Decision => "decision",
        StepKind::Subprocess => "subprocess",
        StepKind::Start => "start",
        StepKind::End => "end",
    }
}

fn abstract_step_policy(flow: &Flow, step_id: &str) -> Result<Value, String> {
    let step = flow
        .steps
        .iter()
        .find(|s| s.id == step_id)
        .ok_or_else(|| format!("StepPolicy trace missing step '{step_id}'"))?;
    Ok(json!({
        "kind": kind_name(step.kind),
        "hasDoc": step.document.is_some(),
        "docMulti": step.document_style == DocumentStyle::Multiple,
        "hasNum": !step.number.trim().is_empty(),
        "isMultiLane": step.is_multi_lane(),
    }))
}

fn record_step_policy(path: &Path) -> Result<(), String> {
    let base = new_flow("sop");
    let lane0 = base.lanes[0].id.clone();
    let lane1 = base.lanes[1].id.clone();
    let (mut flow, Some(sid)) = place_step(&base, StepKind::Process, GridSlot::new(&lane0, 0, 0))
    else {
        return Err("StepPolicy trace failed to place initial process step".to_owned());
    };
    let mut trace = TraceWriter::create(path)?;
    trace.init(abstract_step_policy(&flow, &sid)?)?;

    // Exercise SetDocumentStyle without a document (must remain single), then attach doc + multi.
    flow = set_document_style(&flow, &sid, DocumentStyle::Multiple);
    trace.step(
        "SetDocumentStyle",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    flow = set_document(&flow, &sid, Some("SOP Form".to_owned()));
    trace.step(
        "SetDocument",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    flow = set_document_style(&flow, &sid, DocumentStyle::Multiple);
    trace.step(
        "SetDocumentStyle",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    // Clearing document resets docMulti to FALSE.
    flow = set_document(&flow, &sid, None);
    trace.step(
        "SetDocument",
        Some(vec![json!(false)]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    // Re-attach doc + multi, then switch to Decision (preserves doc/style/num).
    flow = set_document(&flow, &sid, Some("Checklist".to_owned()));
    trace.step(
        "SetDocument",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = set_document_style(&flow, &sid, DocumentStyle::Multiple);
    trace.step(
        "SetDocumentStyle",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = update_step_kind(&flow, &sid, StepKind::Decision);
    trace.step(
        "UpdateKind",
        Some(vec![json!("decision")]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    // Toggle number OFF, then Renumber (unnumbered Decision stays unnumbered),
    // toggle back ON, then Renumber (explicitly numbered Decision keeps its number).
    flow = toggle_step_number(&flow, &sid);
    trace.step("ToggleNumber", None, abstract_step_policy(&flow, &sid)?)?;
    flow = renumber(&flow);
    trace.step("Renumber", None, abstract_step_policy(&flow, &sid)?)?;
    flow = toggle_step_number(&flow, &sid);
    trace.step("ToggleNumber", None, abstract_step_policy(&flow, &sid)?)?;
    flow = renumber(&flow);
    trace.step("Renumber", None, abstract_step_policy(&flow, &sid)?)?;

    // Switch to Subprocess, clear number via UpdateNumber(false), Renumber keeps it FALSE,
    // toggle back ON, Renumber keeps it TRUE.
    flow = update_step_kind(&flow, &sid, StepKind::Subprocess);
    trace.step(
        "UpdateKind",
        Some(vec![json!("subprocess")]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = update_step_number(&flow, &sid, String::new());
    trace.step(
        "UpdateNumber",
        Some(vec![json!(false)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = renumber(&flow);
    trace.step("Renumber", None, abstract_step_policy(&flow, &sid)?)?;
    flow = toggle_step_number(&flow, &sid);
    trace.step("ToggleNumber", None, abstract_step_policy(&flow, &sid)?)?;
    flow = renumber(&flow);
    trace.step("Renumber", None, abstract_step_policy(&flow, &sid)?)?;

    flow = set_step_end_lane(&flow, &sid, Some(&lane1));
    trace.step(
        "SetMultiLane",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    // A spanned step switched to Decision keeps its span, document, and number;
    // a Decision can also collapse and re-span rows or lanes.
    flow = update_step_kind(&flow, &sid, StepKind::Decision);
    trace.step(
        "UpdateKind",
        Some(vec![json!("decision")]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = set_step_end_lane(&flow, &sid, None);
    trace.step(
        "SetMultiLane",
        Some(vec![json!(false)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = set_step_end_lane(&flow, &sid, Some(&lane1));
    trace.step(
        "SetMultiLane",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    // Switch to Start (clears doc, docMulti, hasNum, isMultiLane) and verify terminal guards.
    flow = update_step_kind(&flow, &sid, StepKind::Start);
    trace.step(
        "UpdateKind",
        Some(vec![json!("start")]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = set_step_end_lane(&flow, &sid, Some(&lane1));
    trace.step(
        "SetMultiLane",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = set_document(&flow, &sid, Some("Rejected".to_owned()));
    trace.step(
        "SetDocument",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = set_document_style(&flow, &sid, DocumentStyle::Multiple);
    trace.step(
        "SetDocumentStyle",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = update_step_number(&flow, &sid, "9".to_owned());
    trace.step(
        "UpdateNumber",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = toggle_step_number(&flow, &sid);
    trace.step("ToggleNumber", None, abstract_step_policy(&flow, &sid)?)?;
    flow = renumber(&flow);
    trace.step("Renumber", None, abstract_step_policy(&flow, &sid)?)?;

    // Switch to End, then back to Process and re-enable number via UpdateNumber(true) and Renumber.
    flow = update_step_kind(&flow, &sid, StepKind::End);
    trace.step(
        "UpdateKind",
        Some(vec![json!("end")]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = update_step_kind(&flow, &sid, StepKind::Process);
    trace.step(
        "UpdateKind",
        Some(vec![json!("process")]),
        abstract_step_policy(&flow, &sid)?,
    )?;
    flow = renumber(&flow);
    trace.step("Renumber", None, abstract_step_policy(&flow, &sid)?)?;
    flow = update_step_number(&flow, &sid, "1".to_owned());
    trace.step(
        "UpdateNumber",
        Some(vec![json!(true)]),
        abstract_step_policy(&flow, &sid)?,
    )?;

    trace.finish()
}

fn abstract_history(hist: &History<u32>, t0: Instant, time: u64, last_op_noop: bool) -> Value {
    let past: Vec<u32> = hist.past().iter().copied().collect();
    let future: Vec<u32> = hist.future().to_vec();
    let last_group = hist.last_coalesce_group().unwrap_or("none");
    let last_time = hist
        .last_coalesce_at()
        .map_or(0, |at| at.saturating_duration_since(t0).as_secs());
    json!({
        "past": past,
        "present": *hist.current(),
        "future": future,
        "lastGroup": last_group,
        "lastTime": last_time,
        "time": time,
        "lastOpNoOp": last_op_noop,
    })
}

fn record_undo_history(path: &Path) -> Result<(), String> {
    let t0 = Instant::now();
    let window = Duration::from_secs(1);
    let mut time = 0u64;
    let mut hist = History::with_capacity(1u32, 3);
    let mut trace = TraceWriter::create(path)?;
    trace.init(abstract_history(&hist, t0, time, false))?;

    // Coalesce start + merge in same group at t = 0.
    hist.push_coalesced("g1", 2, t0 + Duration::from_secs(time), window);
    trace.step(
        "PushCoalesced",
        Some(vec![json!("g1"), json!(2)]),
        abstract_history(&hist, t0, time, false),
    )?;
    hist.push_coalesced("g1", 3, t0 + Duration::from_secs(time), window);
    trace.step(
        "PushCoalesced",
        Some(vec![json!("g1"), json!(3)]),
        abstract_history(&hist, t0, time, false),
    )?;

    // Tick to t = 1 (still within CoalesceWindow = 1), revert to past.back() = 1 -> drops entry.
    time += 1;
    trace.step("Tick", None, abstract_history(&hist, t0, time, false))?;
    hist.push_coalesced("g1", 1, t0 + Duration::from_secs(time), window);
    trace.step(
        "PushCoalesced",
        Some(vec![json!("g1"), json!(1)]),
        abstract_history(&hist, t0, time, false),
    )?;

    // Start new coalesce group g1, then switch to g2 (cannot merge across groups).
    hist.push_coalesced("g1", 2, t0 + Duration::from_secs(time), window);
    trace.step(
        "PushCoalesced",
        Some(vec![json!("g1"), json!(2)]),
        abstract_history(&hist, t0, time, false),
    )?;
    hist.push_coalesced("g2", 3, t0 + Duration::from_secs(time), window);
    trace.step(
        "PushCoalesced",
        Some(vec![json!("g2"), json!(3)]),
        abstract_history(&hist, t0, time, false),
    )?;

    // Discrete Push fills past to MaxDepth = 3 and trims oldest when pushed again.
    hist.push(1);
    trace.step(
        "Push",
        Some(vec![json!(1)]),
        abstract_history(&hist, t0, time, false),
    )?;
    hist.push(2);
    trace.step(
        "Push",
        Some(vec![json!(2)]),
        abstract_history(&hist, t0, time, false),
    )?;

    // Undo twice, Redo once, then Push to clear future.
    let before = *hist.current();
    let undone = hist.undo();
    trace.step(
        "Undo",
        None,
        abstract_history(&hist, t0, time, !undone || *hist.current() == before),
    )?;
    let before = *hist.current();
    let undone = hist.undo();
    trace.step(
        "Undo",
        None,
        abstract_history(&hist, t0, time, !undone || *hist.current() == before),
    )?;
    let before = *hist.current();
    let redone = hist.redo();
    trace.step(
        "Redo",
        None,
        abstract_history(&hist, t0, time, !redone || *hist.current() == before),
    )?;
    hist.push(3);
    trace.step(
        "Push",
        Some(vec![json!(3)]),
        abstract_history(&hist, t0, time, false),
    )?;

    // Tick to t = 2 (MaxTime), Reset to 2, coalesce, undo, redo.
    time += 1;
    trace.step("Tick", None, abstract_history(&hist, t0, time, false))?;
    hist.reset(2);
    trace.step(
        "Reset",
        Some(vec![json!(2)]),
        abstract_history(&hist, t0, time, false),
    )?;
    hist.push_coalesced("g1", 3, t0 + Duration::from_secs(time), window);
    trace.step(
        "PushCoalesced",
        Some(vec![json!("g1"), json!(3)]),
        abstract_history(&hist, t0, time, false),
    )?;
    let before = *hist.current();
    let undone = hist.undo();
    trace.step(
        "Undo",
        None,
        abstract_history(&hist, t0, time, !undone || *hist.current() == before),
    )?;
    let before = *hist.current();
    let redone = hist.redo();
    trace.step(
        "Redo",
        None,
        abstract_history(&hist, t0, time, !redone || *hist.current() == before),
    )?;

    trace.finish()
}

/// Bijective mapper from concrete `Flow` IDs to `FlowDocument.cfg`'s bounded ID constants.
///
/// Steps and lines share one namespace map so any Rust violation of `DisjointStepLineIds`
/// surfaces directly in the trace instead of being masked.
struct FlowIdMap {
    lane_to_abs: HashMap<String, String>,
    entity_to_abs: HashMap<String, String>,
}

impl FlowIdMap {
    fn new() -> Self {
        let mut lane_to_abs = HashMap::new();
        lane_to_abs.insert("l1".to_owned(), "l1".to_owned());
        lane_to_abs.insert("l2".to_owned(), "l2".to_owned());
        let mut entity_to_abs = HashMap::new();
        entity_to_abs.insert("s1".to_owned(), "s1".to_owned());
        entity_to_abs.insert("s2".to_owned(), "s2".to_owned());
        entity_to_abs.insert("e1".to_owned(), "e1".to_owned());
        Self {
            lane_to_abs,
            entity_to_abs,
        }
    }

    fn bind_lane(&mut self, real: &str, abs: &str) {
        self.lane_to_abs.insert(real.to_owned(), abs.to_owned());
    }

    fn bind_entity(&mut self, real: &str, abs: &str) {
        self.entity_to_abs.insert(real.to_owned(), abs.to_owned());
    }

    fn lane<'a>(&'a self, real: &str) -> Result<&'a str, String> {
        self.lane_to_abs
            .get(real)
            .map(String::as_str)
            .ok_or_else(|| format!("unmapped lane id '{real}'"))
    }

    fn entity<'a>(&'a self, real: &str) -> Result<&'a str, String> {
        self.entity_to_abs
            .get(real)
            .map(String::as_str)
            .ok_or_else(|| format!("unmapped step/line id '{real}'"))
    }

    fn abstract_flow(&self, flow: &Flow) -> Result<Value, String> {
        let mut lanes: Vec<String> = Vec::with_capacity(flow.lanes.len());
        for l in &flow.lanes {
            lanes.push(self.lane(&l.id)?.to_owned());
        }
        lanes.sort();

        let mut steps: Vec<String> = Vec::with_capacity(flow.steps.len());
        let mut step_lane: Map<String, Value> = ["s1", "s2", "x1"]
            .into_iter()
            .map(|id| (id.to_owned(), json!("none")))
            .collect();
        let mut step_end_lane: Map<String, Value> = ["s1", "s2", "x1"]
            .into_iter()
            .map(|id| (id.to_owned(), json!("none")))
            .collect();
        let mut step_track: Map<String, Value> = ["s1", "s2", "x1"]
            .into_iter()
            .map(|id| (id.to_owned(), json!(99)))
            .collect();
        let mut step_col: Map<String, Value> = ["s1", "s2", "x1"]
            .into_iter()
            .map(|id| (id.to_owned(), json!(99)))
            .collect();
        for s in &flow.steps {
            let abs = self.entity(&s.id)?;
            steps.push(abs.to_owned());
            step_lane.insert(abs.to_owned(), json!(self.lane(&s.lane)?));
            if let Some(ref end_l) = s.end_lane {
                step_end_lane.insert(abs.to_owned(), json!(self.lane(end_l)?));
            }
            step_track.insert(abs.to_owned(), json!(s.track));
            step_col.insert(abs.to_owned(), json!(s.col));
        }
        steps.sort();

        let mut lines: Vec<String> = Vec::with_capacity(flow.lines.len());
        let mut line_from: Map<String, Value> = ["e1", "x1"]
            .into_iter()
            .map(|id| (id.to_owned(), json!("none")))
            .collect();
        let mut line_to: Map<String, Value> = ["e1", "x1"]
            .into_iter()
            .map(|id| (id.to_owned(), json!("none")))
            .collect();
        let mut line_has_via: Map<String, Value> = ["e1", "x1"]
            .into_iter()
            .map(|id| (id.to_owned(), json!(false)))
            .collect();
        for e in &flow.lines {
            let abs = self.entity(&e.id)?;
            lines.push(abs.to_owned());
            line_from.insert(abs.to_owned(), json!(self.entity(&e.from.step)?));
            line_to.insert(abs.to_owned(), json!(self.entity(&e.to.step)?));
            line_has_via.insert(abs.to_owned(), json!(!e.via.is_empty()));
        }
        lines.sort();

        Ok(json!({
            "lanes": lanes,
            "steps": steps,
            "stepLane": step_lane,
            "stepEndLane": step_end_lane,
            "stepTrack": step_track,
            "stepCol": step_col,
            "lines": lines,
            "lineFrom": line_from,
            "lineTo": line_to,
            "lineHasVia": line_has_via,
        }))
    }
}

fn record_flow_document(path: &Path) -> Result<(), String> {
    let mut flow = Flow {
        id: "conform-doc".to_owned(),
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
        steps: vec![
            Step {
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
            },
            Step {
                id: "s2".to_owned(),
                number: "2".to_owned(),
                kind: StepKind::Process,
                text: "Two".to_owned(),
                lane: "l2".to_owned(),
                end_lane: None,
                track: 0,
                end_track: None,
                col: 1,
                document: None,
                document_style: DocumentStyle::Single,
                style: TextStyle::default(),
            },
        ],
        lines: vec![Line {
            id: "e1".to_owned(),
            from: End::auto("s1"),
            to: End::auto("s2"),
            label: None,
            label_offset: None,
            via: Vec::new(),
            style: TextStyle::default(),
        }],
    };
    flow.check_invariants()?;
    let mut ids = FlowIdMap::new();
    let mut trace = TraceWriter::create(path)?;
    trace.init(ids.abstract_flow(&flow)?)?;

    // 1. SetLineVia + rigid upstream InsertColumn(0) preserves via + DeleteColumn(0) preserves via.
    flow = set_line_via(&flow, "e1", vec![Waypoint::new(340, 212)]);
    trace.step(
        "SetLineVia",
        Some(vec![json!("e1")]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = insert_column(&flow, 0);
    trace.step(
        "InsertColumn",
        Some(vec![json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = delete_column(&flow, 0);
    trace.step(
        "DeleteColumn",
        Some(vec![json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 2. ResetLineVia clears via; set again, then non-rigid InsertColumn(1) clears via.
    flow = reset_line_via(&flow, "e1");
    trace.step(
        "ResetLineVia",
        Some(vec![json!("e1")]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = set_line_via(&flow, "e1", vec![Waypoint::new(340, 212)]);
    trace.step(
        "SetLineVia",
        Some(vec![json!("e1")]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = insert_column(&flow, 1);
    trace.step(
        "InsertColumn",
        Some(vec![json!(1)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 3. PlaceStep("x1", "l1", 0, 1), MoveOrSwapStep (swap with s1, then move to empty slot).
    let (next_flow, Some(x1_real)) =
        place_step(&flow, StepKind::Process, GridSlot::new("l1", 0, 1))
    else {
        return Err("FlowDocument trace place_step failed".to_owned());
    };
    flow = next_flow;
    ids.bind_entity(&x1_real, "x1");
    trace.step(
        "PlaceStep",
        Some(vec![json!("x1"), json!("l1"), json!(0), json!(1)]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = move_step_to_slot(&flow, &x1_real, GridSlot::new("l1", 0, 0));
    trace.step(
        "MoveOrSwapStep",
        Some(vec![json!("x1"), json!("l1"), json!(0), json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 4. MoveStepToNewTrack opens track 0 in l1 for s1 (shifts x1 to track 1).
    flow = move_step_to_new_track(&flow, "s1", "l1", 0, 0);
    trace.step(
        "MoveStepToNewTrack",
        Some(vec![json!("s1"), json!("l1"), json!(0), json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 5. ReconnectLine("e1", "x1", "s2") and RemoveStep("x1") (cascades e1 + compacts tracks).
    flow = set_line_via(&flow, "e1", vec![Waypoint::new(380, 220)]);
    trace.step(
        "SetLineVia",
        Some(vec![json!("e1")]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = reconnect_line(&flow, "e1", End::auto(&x1_real), End::auto("s2"));
    trace.step(
        "ReconnectLine",
        Some(vec![json!("e1"), json!("x1"), json!("s2")]),
        ids.abstract_flow(&flow)?,
    )?;

    flow = remove_items(&flow, &HashSet::from([x1_real]));
    trace.step(
        "RemoveStep",
        Some(vec![json!("x1")]),
        ids.abstract_flow(&flow)?,
    )?;

    // 6. AddLine("e1", "s1", "s2") and AddLine("x1", "s2", "s1") (overlapping x1 namespace).
    let (next_flow, Some(e1_new)) = add_line(&flow, End::auto("s1"), End::auto("s2")) else {
        return Err("FlowDocument trace add_line e1 failed".to_owned());
    };
    flow = next_flow;
    ids.bind_entity(&e1_new, "e1");
    trace.step(
        "AddLine",
        Some(vec![json!("e1"), json!("s1"), json!("s2")]),
        ids.abstract_flow(&flow)?,
    )?;

    let (next_flow, Some(x1_line)) = add_line(&flow, End::auto("s2"), End::auto("s1")) else {
        return Err("FlowDocument trace add_line x1 failed".to_owned());
    };
    flow = next_flow;
    ids.bind_entity(&x1_line, "x1");
    trace.step(
        "AddLine",
        Some(vec![json!("x1"), json!("s2"), json!("s1")]),
        ids.abstract_flow(&flow)?,
    )?;

    // 7. DeleteColumn(2) removes s2 and cascades both e1 and x1.
    flow = delete_column(&flow, 2);
    trace.step(
        "DeleteColumn",
        Some(vec![json!(2)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 8. PlaceStepInNewTrack("s2", "l1", 0, 0) shifts s1 to track 1.
    let (next_flow, Some(s2_new)) = place_step_in_new_track(&flow, StepKind::Process, "l1", 0, 0)
    else {
        return Err("FlowDocument trace place_step_in_new_track failed".to_owned());
    };
    flow = next_flow;
    ids.bind_entity(&s2_new, "s2");
    trace.step(
        "PlaceStepInNewTrack",
        Some(vec![json!("s2"), json!("l1"), json!(0), json!(0)]),
        ids.abstract_flow(&flow)?,
    )?;

    // 8b. Expand s1 across l1..=l2, then RemoveLane("l2") shrinks s1 back to l1 (instead of deleting), then AddLane("l2").
    flow = set_step_end_lane(&flow, "s1", Some("l2"));
    trace.step(
        "SetStepEndLane",
        Some(vec![json!("s1"), json!("l2")]),
        ids.abstract_flow(&flow)?,
    )?;

    // 9. RemoveLane("l2") then AddLane("l2").
    flow = remove_lane(&flow, "l2");
    trace.step(
        "RemoveLane",
        Some(vec![json!("l2")]),
        ids.abstract_flow(&flow)?,
    )?;

    let prev_lanes: HashSet<String> = flow.lanes.iter().map(|l| l.id.clone()).collect();
    flow = add_lane(&flow, "Lane 2 Restored");
    let new_lane_real = flow
        .lanes
        .iter()
        .find(|l| !prev_lanes.contains(&l.id))
        .map(|l| l.id.clone())
        .ok_or_else(|| "FlowDocument trace add_lane did not add a lane".to_owned())?;
    ids.bind_lane(&new_lane_real, "l2");
    trace.step(
        "AddLane",
        Some(vec![json!("l2")]),
        ids.abstract_flow(&flow)?,
    )?;

    trace.finish()
}
