//! Conformance trace recorder for `specs/EditorStateMachine.tla`.
//!
//! Drives real `Flow`, `EditorMode`, `HoverState`, `OpenFileState`, `reconcile_editor_state`,
//! and `check_editor_invariants` across every modeled action and writes JSON Lines observations.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use flow_core::{
    DocumentStyle, End, Flow, GridSlot, Lane, LayoutSpacing, Line, Point, Side, Step, StepKind,
    TextStyle, remove_items, remove_lane,
};
use simpul_kernel::{Seq, Token};

use super::{JsonlTrace, fmt_pairs};
use crate::canvas_geom::GridDropTarget;
use crate::editor::state::{
    EditorMode, HorizontalGap, HoverEffect, HoverEvent, HoverState, InlineEditTarget, OpenEffect,
    OpenEvent, OpenFileState, check_editor_invariants, reconcile_editor_state,
};

fn fmt_str_set<'a>(items: impl IntoIterator<Item = &'a str>) -> String {
    let mut sorted: Vec<&'a str> = items.into_iter().collect();
    sorted.sort_unstable();
    let mut out = String::from("[");
    for (idx, s) in sorted.into_iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{s}\"");
    }
    out.push(']');
    out
}

fn fmt_u64_set(items: &[Token]) -> String {
    let mut sorted: Vec<u64> = items.iter().map(|t| t.get()).collect();
    sorted.sort_unstable();
    let mut out = String::from("[");
    for (idx, v) in sorted.into_iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "{v}");
    }
    out.push(']');
    out
}

struct EditorDriver {
    flow: Flow,
    selection: HashSet<String>,
    selected_lane: Option<String>,
    mode: EditorMode,
    hover: HoverState,
    hover_seq: Seq,
    pending_timers: Vec<Token>,
    open: OpenFileState,
    open_seq: Seq,
    pending_opens: Vec<(Token, u64)>,
    doc_gen: u64,
    stale_grace_hide: bool,
    stale_open_applied: bool,
}

fn make_conform_flow(id: &str, steps: Vec<Step>, lines: Vec<Line>) -> Result<Flow, String> {
    let flow = Flow {
        id: id.to_owned(),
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
        steps,
        lines,
    };
    flow.check_invariants()?;
    Ok(flow)
}

fn make_step(id: &str, number: &str, text: &str, lane: &str, col: u16) -> Step {
    Step {
        id: id.to_owned(),
        number: number.to_owned(),
        kind: StepKind::Process,
        text: text.to_owned(),
        lane: lane.to_owned(),
        end_lane: None,
        track: 0,
        end_track: None,
        col,
        document: None,
        document_style: DocumentStyle::Single,
        style: TextStyle::default(),
    }
}

impl EditorDriver {
    fn new() -> Result<Self, String> {
        let flow = make_conform_flow(
            "editor-conform",
            vec![
                make_step("s1", "1", "One", "l1", 0),
                make_step("s2", "2", "Two", "l2", 1),
            ],
            vec![Line {
                id: "e1".to_owned(),
                from: End::auto("s1"),
                to: End::auto("s2"),
                label: None,
                label_offset: None,
                via: Vec::new(),
                style: TextStyle::default(),
            }],
        )?;
        Ok(Self {
            flow,
            selection: HashSet::new(),
            selected_lane: None,
            mode: EditorMode::Idle,
            hover: HoverState::Hidden,
            hover_seq: Seq::default(),
            pending_timers: Vec::new(),
            open: OpenFileState::Idle,
            open_seq: Seq::default(),
            pending_opens: Vec::new(),
            doc_gen: 0,
            stale_grace_hide: false,
            stale_open_applied: false,
        })
    }

    fn state_json(&self) -> Result<String, String> {
        check_editor_invariants(
            &self.flow,
            &self.selection,
            self.selected_lane.as_deref(),
            &self.mode,
            &self.hover,
        )?;
        let lanes = fmt_str_set(self.flow.lanes.iter().map(|l| l.id.as_str()));
        let steps = fmt_str_set(self.flow.steps.iter().map(|s| s.id.as_str()));
        let lines = fmt_str_set(self.flow.lines.iter().map(|l| l.id.as_str()));
        let s1_lane = self
            .flow
            .steps
            .iter()
            .find(|s| s.id == "s1")
            .map_or("none", |s| s.lane.as_str());
        let s2_lane = self
            .flow
            .steps
            .iter()
            .find(|s| s.id == "s2")
            .map_or("none", |s| s.lane.as_str());
        let selection = fmt_str_set(self.selection.iter().map(String::as_str));
        let selected_lane = self.selected_lane.as_deref().unwrap_or("none");

        let (mode_s, mode_target, mode_lane, mode_line): (&str, &str, &str, &str) = match &self.mode
        {
            EditorMode::Idle => ("idle", "none", "none", "none"),
            EditorMode::Panning { .. } => ("pan", "none", "none", "none"),
            EditorMode::MarqueeSelect { .. } => ("marquee", "none", "none", "none"),
            EditorMode::DraggingZoomSlider { .. } => ("drag_zoom", "none", "none", "none"),
            EditorMode::InlineEditing {
                target: InlineEditTarget::Step(s),
            } => ("inline_editing", s.as_str(), "none", "none"),
            EditorMode::InlineEditing {
                target: InlineEditTarget::StepDocument(s),
            } => ("edit_doc", s.as_str(), "none", "none"),
            EditorMode::InlineEditing {
                target: InlineEditTarget::Lane(l),
            } => ("edit_lane", "none", l.as_str(), "none"),
            EditorMode::InlineEditing {
                target: InlineEditTarget::Line(e),
            } => ("edit_line", "none", "none", e.as_str()),
            EditorMode::InlineEditing {
                target: InlineEditTarget::HorizontalGap(_),
            } => ("edit_gap", "none", "none", "none"),
            EditorMode::ResizingColumnGap { .. } => ("resize_col_gap", "none", "none", "none"),
            EditorMode::ResizingRowGap { lane_id, .. } => {
                ("resize_row_gap", "none", lane_id.as_str(), "none")
            }
            EditorMode::ResizingStepSpan { step_id, .. } => {
                ("move_steps", step_id.as_str(), "none", "none")
            }
            EditorMode::MovingSteps { anchor_id, .. } => {
                ("move_steps", anchor_id.as_str(), "none", "none")
            }
            EditorMode::ConnectingLine { from_step, .. } => {
                ("connect", from_step.as_str(), "none", "none")
            }
            EditorMode::ConnectingFromStep { from_step } => {
                ("connect_kb", from_step.as_str(), "none", "none")
            }
            EditorMode::ReorderingLane { lane_id, .. } => {
                ("reorder_lane", "none", lane_id.as_str(), "none")
            }
            EditorMode::DraggingPaletteShape {
                target: Some(t), ..
            } => ("palette_shape", "none", t.lane_id(), "none"),
            EditorMode::ReconnectingLine {
                line_id, fixed_end, ..
            } => (
                "reconnect",
                fixed_end.step.as_str(),
                "none",
                line_id.as_str(),
            ),
            EditorMode::DraggingLineSegment { line_id, .. } => {
                ("drag_segment", "none", "none", line_id.as_str())
            }
            other => {
                return Err(format!(
                    "EditorStateMachine trace encountered unmodeled mode {other:?}"
                ));
            }
        };

        let (hover_kind, hover_step, hover_token) = match &self.hover {
            HoverState::Hidden => ("hidden", "none", 0),
            HoverState::OnStep { step_id } => ("on_step", step_id.as_str(), 0),
            HoverState::OnArrow { step_id, .. } => ("on_arrow", step_id.as_str(), 0),
            HoverState::GraceHiding { step_id, token, .. } => {
                ("grace_hiding", step_id.as_str(), token.get())
            }
        };
        let (open_s, a_open_req, a_open_gen) = match self.open {
            OpenFileState::Idle => ("idle", 0, 0),
            OpenFileState::Pending {
                request_id,
                doc_gen,
            } => ("pending", request_id.get(), doc_gen),
        };

        Ok(format!(
            "{{\"lanes\":{lanes},\"steps\":{steps},\"stepLane\":{{\"s1\":\"{s1_lane}\",\"s2\":\"{s2_lane}\"}},\"lines\":{lines},\"selection\":{selection},\"selectedLane\":\"{selected_lane}\",\"mode\":\"{mode_s}\",\"modeTarget\":\"{mode_target}\",\"modeLane\":\"{mode_lane}\",\"modeLine\":\"{mode_line}\",\"hoverKind\":\"{hover_kind}\",\"hoverStep\":\"{hover_step}\",\"hoverToken\":{hover_token},\"nextHoverToken\":{},\"pendingTimers\":{},\"openState\":\"{open_s}\",\"activeOpenReq\":{a_open_req},\"activeOpenGen\":{a_open_gen},\"nextOpenReq\":{},\"pendingOpens\":{},\"docGen\":{},\"staleGraceHide\":{},\"staleOpenApplied\":{}}}",
            self.hover_seq.current().map_or(0, Token::get),
            fmt_u64_set(&self.pending_timers),
            self.open_seq.current().map_or(0, Token::get),
            fmt_pairs(&self.pending_opens),
            self.doc_gen,
            self.stale_grace_hide,
            self.stale_open_applied,
        ))
    }

    fn clear_hover(&mut self) {
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
    }
}

pub(super) fn record_editor_state_machine(path: &Path) -> Result<(), String> {
    let mut trace = JsonlTrace::create(path)?;
    let mut ed = EditorDriver::new()?;
    trace.init(&ed.state_json()?)?;

    // 1. Selection modes: SelectStep, SelectLine, SelectLane.
    ed.selection = HashSet::from(["s1".to_owned()]);
    ed.selected_lane = None;
    trace.action("SelectStep", Some("[\"s1\"]"), &ed.state_json()?)?;

    ed.selection = HashSet::from(["e1".to_owned()]);
    ed.selected_lane = None;
    trace.action("SelectLine", Some("[\"e1\"]"), &ed.state_json()?)?;

    ed.selection.clear();
    ed.selected_lane = Some("l2".to_owned());
    trace.action("SelectLane", Some("[\"l2\"]"), &ed.state_json()?)?;

    // 2. Hover + grace timer fencing (stale timer ignored, active timer hides).
    let _ = ed
        .hover
        .step(&mut ed.hover_seq, HoverEvent::EnterStep("s1".to_owned()));
    trace.action("HoverEnterStep", Some("[\"s1\"]"), &ed.state_json()?)?;

    for eff in ed.hover.step(&mut ed.hover_seq, HoverEvent::PointerLeft) {
        if let HoverEffect::ScheduleGraceHide(tok) = eff {
            ed.pending_timers.push(tok);
        }
    }
    trace.action("HoverLeave", None, &ed.state_json()?)?;

    let _ = ed
        .hover
        .step(&mut ed.hover_seq, HoverEvent::EnterStep("s2".to_owned()));
    trace.action("HoverEnterStep", Some("[\"s2\"]"), &ed.state_json()?)?;

    let stale_tok = ed.pending_timers.remove(0);
    let was_grace = matches!(ed.hover, HoverState::GraceHiding { token, .. } if token == stale_tok);
    let _ = ed
        .hover
        .step(&mut ed.hover_seq, HoverEvent::GraceExpired(stale_tok));
    if was_grace && stale_tok.get() < ed.hover_seq.current().map_or(0, Token::get) {
        ed.stale_grace_hide = true;
    }
    trace.next_step("GraceTimerFires(stale)", &ed.state_json()?)?;

    for eff in ed.hover.step(&mut ed.hover_seq, HoverEvent::PointerLeft) {
        if let HoverEffect::ScheduleGraceHide(tok) = eff {
            ed.pending_timers.push(tok);
        }
    }
    trace.action("HoverLeave", None, &ed.state_json()?)?;

    let active_tok = ed.pending_timers.remove(0);
    let was_grace =
        matches!(ed.hover, HoverState::GraceHiding { token, .. } if token == active_tok);
    let _ = ed
        .hover
        .step(&mut ed.hover_seq, HoverEvent::GraceExpired(active_tok));
    if was_grace && active_tok.get() < ed.hover_seq.current().map_or(0, Token::get) {
        ed.stale_grace_hide = true;
    }
    trace.next_step("GraceTimerFires(active)", &ed.state_json()?)?;

    // 3. Inline editing modes (step, lane, line) + CommitInlineEdit.
    let _ = ed
        .hover
        .step(&mut ed.hover_seq, HoverEvent::EnterStep("s1".to_owned()));
    trace.action("HoverEnterStep", Some("[\"s1\"]"), &ed.state_json()?)?;

    ed.selection = HashSet::from(["s1".to_owned()]);
    ed.selected_lane = None;
    ed.mode = EditorMode::InlineEditing {
        target: InlineEditTarget::Step("s1".to_owned()),
    };
    ed.clear_hover();
    trace.action("BeginInlineEdit", Some("[\"s1\"]"), &ed.state_json()?)?;

    let _ = ed.mode.take_inline_editing();
    ed.doc_gen += 1;
    trace.action("CommitInlineEdit", None, &ed.state_json()?)?;

    ed.selection.clear();
    ed.selected_lane = None;
    ed.mode = EditorMode::InlineEditing {
        target: InlineEditTarget::StepDocument("s1".to_owned()),
    };
    ed.clear_hover();
    trace.action(
        "BeginInlineDocumentEdit",
        Some("[\"s1\"]"),
        &ed.state_json()?,
    )?;

    let _ = ed.mode.take_inline_editing();
    ed.doc_gen += 1;
    trace.action("CommitInlineEdit", None, &ed.state_json()?)?;

    ed.selection.clear();
    ed.selected_lane = Some("l1".to_owned());
    ed.mode = EditorMode::InlineEditing {
        target: InlineEditTarget::Lane("l1".to_owned()),
    };
    ed.clear_hover();
    trace.action("BeginInlineLaneEdit", Some("[\"l1\"]"), &ed.state_json()?)?;

    let _ = ed.mode.take_inline_editing();
    ed.doc_gen += 1;
    trace.action("CommitInlineEdit", None, &ed.state_json()?)?;

    ed.selection = HashSet::from(["e1".to_owned()]);
    ed.selected_lane = None;
    ed.mode = EditorMode::InlineEditing {
        target: InlineEditTarget::Line("e1".to_owned()),
    };
    ed.clear_hover();
    trace.action("BeginInlineLineEdit", Some("[\"e1\"]"), &ed.state_json()?)?;

    let _ = ed.mode.take_inline_editing();
    ed.doc_gen += 1;
    trace.action("CommitInlineEdit", None, &ed.state_json()?)?;

    for target in [
        HorizontalGap::LeftMargin,
        HorizontalGap::Column(0),
        HorizontalGap::RightMargin,
    ] {
        ed.mode = EditorMode::ResizingColumnGap {
            target,
            start_world_x: 200.0,
            initial_gap: 60,
            current_gap: 96,
            moved: true,
        };
        trace.action("StartColumnGapResize", None, &ed.state_json()?)?;
        ed.mode = EditorMode::Idle;
        ed.doc_gen += 1;
        trace.action("FinishEditInteraction", None, &ed.state_json()?)?;
    }

    ed.mode = EditorMode::InlineEditing {
        target: InlineEditTarget::HorizontalGap(HorizontalGap::LeftMargin),
    };
    ed.clear_hover();
    trace.action("BeginInlineGapEdit", None, &ed.state_json()?)?;
    let _ = ed.mode.take_inline_editing();
    ed.doc_gen += 1;
    trace.action("CommitInlineEdit", None, &ed.state_json()?)?;

    ed.mode = EditorMode::ResizingRowGap {
        lane_id: "l1".to_owned(),
        track: 0,
        is_lane_bottom: false,
        start_world_y: 180.0,
        initial_gap: 56,
        current_gap: 72,
        moved: true,
    };
    trace.action(
        "StartLaneInteraction",
        Some("[\"resize_row_gap\",\"l1\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    // 4. All interactive edit modes + FinishEditInteraction.
    ed.selection = HashSet::from(["s1".to_owned()]);
    ed.selected_lane = None;
    ed.mode = EditorMode::MovingSteps {
        anchor_id: "s1".to_owned(),
        step_ids: HashSet::from(["s1".to_owned()]),
        start_slot: GridSlot::new("l1", 0, 0),
        target: GridDropTarget::Cell(GridSlot::new("l1", 0, 0)),
        moved: false,
    };
    trace.action(
        "StartStepInteraction",
        Some("[\"move_steps\",\"s1\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    ed.selection = HashSet::from(["s1".to_owned()]);
    ed.selected_lane = None;
    ed.mode = EditorMode::ConnectingLine {
        from_step: "s1".to_owned(),
        from_side: None,
        from_anchor: None,
        cursor_world: Point::ZERO,
    };
    trace.action(
        "StartStepInteraction",
        Some("[\"connect\",\"s1\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    ed.selection = HashSet::from(["s2".to_owned()]);
    ed.selected_lane = None;
    ed.mode = EditorMode::ConnectingFromStep {
        from_step: "s2".to_owned(),
    };
    ed.clear_hover();
    trace.action(
        "StartStepInteraction",
        Some("[\"connect_kb\",\"s2\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    ed.selection.clear();
    ed.selected_lane = Some("l1".to_owned());
    ed.mode = EditorMode::ReorderingLane {
        lane_id: "l1".to_owned(),
        start_world_y: 100.0,
        target_index: 0,
        moved: false,
    };
    trace.action(
        "StartLaneInteraction",
        Some("[\"reorder_lane\",\"l1\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    ed.mode = EditorMode::DraggingPaletteShape {
        kind: StepKind::Process,
        start_screen: Point::ZERO,
        target: Some(GridDropTarget::Cell(GridSlot::new("l2", 0, 0))),
        cursor_world: Some(Point::new(200.0, 250.0)),
        dragged: true,
    };
    trace.action(
        "StartLaneInteraction",
        Some("[\"palette_shape\",\"l2\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    ed.selection = HashSet::from(["e1".to_owned()]);
    ed.selected_lane = None;
    ed.mode = EditorMode::ReconnectingLine {
        line_id: "e1".to_owned(),
        moving_from: false,
        fixed_end: End::auto("s1"),
        cursor_world: Point::ZERO,
    };
    trace.action(
        "StartReconnectInteraction",
        Some("[\"e1\",\"s1\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    ed.selection = HashSet::from(["e1".to_owned()]);
    ed.selected_lane = None;
    ed.mode = EditorMode::DraggingLineSegment {
        line_id: "e1".to_owned(),
        seg_idx: 1,
        horizontal: true,
        initial_path: vec![Point::ZERO, Point::new(100.0, 0.0)],
        from_side: Side::Right,
        to_side: Side::Left,
        preview_via: Vec::new(),
        moved: false,
    };
    trace.action("StartSegmentDrag", Some("[\"e1\"]"), &ed.state_json()?)?;
    ed.mode = EditorMode::Idle;
    ed.doc_gen += 1;
    trace.action("FinishEditInteraction", None, &ed.state_json()?)?;

    // 5. Target-free canvas gestures + FinishCanvasGesture.
    ed.mode = EditorMode::Panning {
        last_screen: Point::ZERO,
    };
    trace.action("StartCanvasGesture", Some("[\"pan\"]"), &ed.state_json()?)?;
    ed.mode = EditorMode::Idle;
    trace.action("FinishCanvasGesture", None, &ed.state_json()?)?;

    ed.mode = EditorMode::MarqueeSelect {
        start_world: Point::ZERO,
        current_world: Point::ZERO,
        additive: false,
    };
    trace.action(
        "StartCanvasGesture",
        Some("[\"marquee\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    trace.action("FinishCanvasGesture", None, &ed.state_json()?)?;

    ed.mode = EditorMode::DraggingZoomSlider {
        track_left: 900.0,
        track_width: 90.0,
    };
    trace.action(
        "StartCanvasGesture",
        Some("[\"drag_zoom\"]"),
        &ed.state_json()?,
    )?;
    ed.mode = EditorMode::Idle;
    trace.action("FinishCanvasGesture", None, &ed.state_json()?)?;

    // 6. Real deletions + reconcile_editor_state (InspectorDeleteLine, InspectorDeleteStep, KeyDeleteSelectedLane).
    ed.selection = HashSet::from(["e1".to_owned()]);
    ed.selected_lane = None;
    trace.action("SelectLine", Some("[\"e1\"]"), &ed.state_json()?)?;

    ed.flow = remove_items(&ed.flow, &HashSet::from(["e1".to_owned()]));
    ed.doc_gen += 1;
    let _ = reconcile_editor_state(
        &ed.flow,
        &mut ed.selection,
        &mut ed.selected_lane,
        &mut ed.mode,
        &mut ed.hover,
    );
    trace.action("InspectorDeleteLine", Some("[\"e1\"]"), &ed.state_json()?)?;

    ed.selection = HashSet::from(["s2".to_owned()]);
    ed.selected_lane = None;
    trace.action("SelectStep", Some("[\"s2\"]"), &ed.state_json()?)?;

    let _ = ed
        .hover
        .step(&mut ed.hover_seq, HoverEvent::EnterStep("s2".to_owned()));
    trace.action("HoverEnterStep", Some("[\"s2\"]"), &ed.state_json()?)?;

    ed.flow = remove_items(&ed.flow, &HashSet::from(["s2".to_owned()]));
    ed.doc_gen += 1;
    let _ = reconcile_editor_state(
        &ed.flow,
        &mut ed.selection,
        &mut ed.selected_lane,
        &mut ed.mode,
        &mut ed.hover,
    );
    trace.action("InspectorDeleteStep", Some("[\"s2\"]"), &ed.state_json()?)?;

    ed.selection.clear();
    ed.selected_lane = Some("l2".to_owned());
    trace.action("SelectLane", Some("[\"l2\"]"), &ed.state_json()?)?;

    ed.flow = remove_lane(&ed.flow, "l2");
    ed.doc_gen += 1;
    let _ = reconcile_editor_state(
        &ed.flow,
        &mut ed.selection,
        &mut ed.selected_lane,
        &mut ed.mode,
        &mut ed.hover,
    );
    trace.action("KeyDeleteSelectedLane", None, &ed.state_json()?)?;

    // 7. ActionNew, InspectorRemoveLane, async OpenFileState (Cancel, stale gen rejected, fresh accepted) + KeyDeleteSelected.
    ed.flow = make_conform_flow("new", Vec::new(), Vec::new())?;
    ed.selection.clear();
    ed.selected_lane = None;
    ed.mode = EditorMode::Idle;
    ed.clear_hover();
    ed.doc_gen += 1;
    trace.action("ActionNew", None, &ed.state_json()?)?;

    ed.flow = remove_lane(&ed.flow, "l2");
    ed.doc_gen += 1;
    let _ = reconcile_editor_state(
        &ed.flow,
        &mut ed.selection,
        &mut ed.selected_lane,
        &mut ed.mode,
        &mut ed.hover,
    );
    trace.action("InspectorRemoveLane", Some("[\"l2\"]"), &ed.state_json()?)?;

    // StartOpenDialog -> CancelOpenDialog
    for eff in ed.open.step(
        &mut ed.open_seq,
        OpenEvent::Begin {
            doc_gen: ed.doc_gen,
        },
    ) {
        if let OpenEffect::PromptForPath(tok) = eff {
            ed.pending_opens.push((tok, ed.doc_gen));
        }
    }
    trace.action("StartOpenDialog", None, &ed.state_json()?)?;

    let (req, _) = ed.pending_opens.remove(0);
    let _ = ed
        .open
        .step(&mut ed.open_seq, OpenEvent::Cancelled { request_id: req });
    trace.next_step("CancelOpenDialog", &ed.state_json()?)?;

    // StartOpenDialog -> ActionNew -> CompleteOpenDialog (stale gen ignored).
    for eff in ed.open.step(
        &mut ed.open_seq,
        OpenEvent::Begin {
            doc_gen: ed.doc_gen,
        },
    ) {
        if let OpenEffect::PromptForPath(tok) = eff {
            ed.pending_opens.push((tok, ed.doc_gen));
        }
    }
    trace.action("StartOpenDialog", None, &ed.state_json()?)?;

    ed.flow = make_conform_flow("new2", Vec::new(), Vec::new())?;
    ed.selection.clear();
    ed.selected_lane = None;
    ed.mode = EditorMode::Idle;
    ed.clear_hover();
    ed.doc_gen += 1;
    trace.action("ActionNew", None, &ed.state_json()?)?;

    let (req, cap_gen) = ed.pending_opens.remove(0);
    for eff in ed.open.step(
        &mut ed.open_seq,
        OpenEvent::Loaded {
            request_id: req,
            current_doc_gen: ed.doc_gen,
        },
    ) {
        if let OpenEffect::AcceptLoaded = eff {
            if cap_gen < ed.doc_gen || req.get() < ed.open_seq.current().map_or(0, Token::get) {
                ed.stale_open_applied = true;
            }
            ed.doc_gen += 1;
        }
    }
    trace.next_step("CompleteOpenDialog(stale_gen)", &ed.state_json()?)?;

    // StartOpenDialog -> CompleteOpenDialog (fresh) loads s1 -> SelectStep("s1") -> KeyDeleteSelected.
    for eff in ed.open.step(
        &mut ed.open_seq,
        OpenEvent::Begin {
            doc_gen: ed.doc_gen,
        },
    ) {
        if let OpenEffect::PromptForPath(tok) = eff {
            ed.pending_opens.push((tok, ed.doc_gen));
        }
    }
    trace.action("StartOpenDialog", None, &ed.state_json()?)?;

    let (req, cap_gen) = ed.pending_opens.remove(0);
    for eff in ed.open.step(
        &mut ed.open_seq,
        OpenEvent::Loaded {
            request_id: req,
            current_doc_gen: ed.doc_gen,
        },
    ) {
        if let OpenEffect::AcceptLoaded = eff {
            if cap_gen < ed.doc_gen || req.get() < ed.open_seq.current().map_or(0, Token::get) {
                ed.stale_open_applied = true;
            }
            ed.flow = make_conform_flow(
                "opened",
                vec![make_step("s1", "1", "Loaded", "l1", 0)],
                Vec::new(),
            )?;
            ed.selection.clear();
            ed.selected_lane = None;
            ed.mode = EditorMode::Idle;
            ed.clear_hover();
            ed.doc_gen += 1;
        }
    }
    trace.next_step("CompleteOpenDialog(active)", &ed.state_json()?)?;

    ed.selection = HashSet::from(["s1".to_owned()]);
    ed.selected_lane = None;
    trace.action("SelectStep", Some("[\"s1\"]"), &ed.state_json()?)?;

    ed.flow = remove_items(&ed.flow, &ed.selection);
    ed.doc_gen += 1;
    let _ = reconcile_editor_state(
        &ed.flow,
        &mut ed.selection,
        &mut ed.selected_lane,
        &mut ed.mode,
        &mut ed.hover,
    );
    trace.action("KeyDeleteSelected", None, &ed.state_json()?)?;

    trace.finish()
}
