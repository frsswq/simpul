//! Generative property checks for pure desktop editor state machines (`EditorMode`,
//! `HoverState`, `OpenFileState`, `SaveFileState`, `reconcile_editor_state`) and `Camera`.
//!
//! Covers historical bugs H6, H7, H8 (`12d17ce`) and newly discovered counterexamples
//! I-23 (`MovingStepsValidAnchor`), I-24 (`DraggingPaletteShapeValidTarget`),
//! I-25 (`ReconnectingLineValidEndpoint`), I-26 (`SaveFileState` async fencing),
//! I-27 (`HoverHiddenDuringExclusiveModes`), and I-28 (`Camera` NaN/finite invariants).

use std::collections::HashSet;

use flow_core::{
    End, GridSlot, Point, Rect, Side, StepKind, add_line, layout_flow, new_flow, place_step,
    reconnect_line, remove_items, remove_lane,
};
use simpul_kernel::{Seq, Token};

use super::{
    CommandPaletteState, ContextMenuState, ContextMenuTarget, DiscardEffect, DiscardEvent,
    DiscardIntent, DiscardPromptState, EditorMode, HoverEffect, HoverEvent, HoverState,
    InlineEditTarget, OpenEffect, OpenEvent, OpenFileState, PageViewMode, SaveEffect, SaveEvent,
    SaveFileState, ToolbarMenu, check_editor_invariants, reconcile_editor_state,
};
use crate::camera::{Camera, MAX_ZOOM, MIN_ZOOM};
use crate::canvas_geom::{GridDropTarget, hit_drop_target};

struct Rng(u64);

impl Rng {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }

    fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

fn check(cond: bool, msg: impl Into<String>) -> Result<(), String> {
    if cond { Ok(()) } else { Err(msg.into()) }
}

/// Historical Bug H7 (`12d17ce`): stale grace-hide timers must never hide active hover.
fn prop_hover_fencing(rng: &mut Rng) -> Result<(), String> {
    let steps = ["s1", "s2", "s3"];
    for trial in 0..200 {
        let mut hover = HoverState::Hidden;
        let mut seq = Seq::default();
        let mut pending: Vec<Token> = Vec::new();
        let mut latest_tok: Option<Token> = None;

        for step_idx in 0..40 {
            let op = rng.usize(5);
            match op {
                0 => {
                    let s = steps[rng.usize(steps.len())].to_owned();
                    let _ = hover.step(&mut seq, HoverEvent::EnterStep(s));
                }
                1 => {
                    let s = steps[rng.usize(steps.len())].to_owned();
                    let side = Side::ALL[rng.usize(4)];
                    let _ = hover.step(&mut seq, HoverEvent::EnterArrow { step_id: s, side });
                }
                2 => {
                    let effects = hover.step(&mut seq, HoverEvent::PointerLeft);
                    for eff in effects {
                        if let HoverEffect::ScheduleGraceHide(tok) = eff {
                            check(tok.get() > 0, "GraceHiding token must be non-zero")?;
                            if let Some(prev) = latest_tok {
                                check(tok > prev, "hover tokens must be strictly monotonic")?;
                            }
                            latest_tok = Some(tok);
                            pending.push(tok);
                        }
                    }
                }
                3 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let tok = pending.swap_remove(idx);
                    let was_active_grace =
                        matches!(hover, HoverState::GraceHiding { token, .. } if token == tok);
                    let was_non_hidden = hover != HoverState::Hidden;
                    let _ = hover.step(&mut seq, HoverEvent::GraceExpired(tok));
                    if was_active_grace {
                        check(
                            hover == HoverState::Hidden,
                            format!(
                                "trial {trial} step {step_idx}: active grace timer did not hide"
                            ),
                        )?;
                    } else if was_non_hidden {
                        check(
                            hover != HoverState::Hidden,
                            format!(
                                "trial {trial} step {step_idx}: stale grace timer {tok:?} hid active hover!"
                            ),
                        )?;
                    }
                }
                _ => {
                    let _ = hover.step(&mut seq, HoverEvent::Clear);
                }
            }
        }
    }
    Ok(())
}

/// Historical Bug H8 (`12d17ce`): stale async open completions must never overwrite newer docs.
fn prop_open_file_fencing(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..200 {
        let mut state = OpenFileState::Idle;
        let mut seq = Seq::default();
        let mut doc_gen = 0u64;
        let mut latest_req: Option<Token> = None;
        let mut pending: Vec<(Token, u64)> = Vec::new();

        for step_idx in 0..40 {
            match rng.usize(5) {
                0 => {
                    doc_gen += 1;
                }
                1 => {
                    let effects = state.step(&mut seq, OpenEvent::Begin { doc_gen });
                    for eff in effects {
                        if let OpenEffect::PromptForPath(tok) = eff {
                            latest_req = Some(tok);
                            pending.push((tok, doc_gen));
                        }
                    }
                }
                2 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, captured_gen) = pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        OpenEvent::Loaded {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    let accepted = effects
                        .into_iter()
                        .any(|e| matches!(e, OpenEffect::AcceptLoaded));
                    if accepted {
                        check(
                            Some(req) == latest_req && captured_gen == doc_gen,
                            format!(
                                "trial {trial} step {step_idx}: stale async open accepted (req={req:?}, latest={latest_req:?}, gen={captured_gen} vs {doc_gen})"
                            ),
                        )?;
                        doc_gen += 1;
                    }
                }
                3 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _) = pending.swap_remove(idx);
                    let _ = state.step(&mut seq, OpenEvent::Cancelled { request_id: req });
                }
                _ if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _) = pending.swap_remove(idx);
                    let _ = state.step(&mut seq, OpenEvent::Failed { request_id: req });
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Counterexample I-26 (`DocumentIo.tla`): stale async Save As must never hijack `current_file`.
fn prop_save_file_fencing(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..200 {
        let mut state = SaveFileState::Idle;
        let mut seq = Seq::default();
        let mut doc_id = 1u64;
        let mut doc_gen = 0u64;
        let mut current_file_doc: Option<u64> = None;
        let mut latest_req: Option<Token> = None;
        let mut pending: Vec<(Token, u64, u64)> = Vec::new();

        for step_idx in 0..40 {
            match rng.usize(5) {
                0 => {
                    // User edits current document.
                    doc_gen += 1;
                }
                1 => {
                    // User clicks New / Open -> new document identity.
                    doc_id += 1;
                    doc_gen += 1;
                    current_file_doc = None;
                }
                2 => {
                    let effects = state.step(&mut seq, SaveEvent::Begin { doc_gen });
                    for eff in effects {
                        if let SaveEffect::PromptForPath(tok) = eff {
                            latest_req = Some(tok);
                            pending.push((tok, doc_gen, doc_id));
                        }
                    }
                }
                3 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, captured_gen, captured_doc) = pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        SaveEvent::Saved {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        if matches!(eff, SaveEffect::AttachCurrentFile) {
                            check(
                                Some(req) == latest_req
                                    && captured_gen == doc_gen
                                    && captured_doc == doc_id,
                                format!(
                                    "trial {trial} step {step_idx}: stale Save As hijacked current_file!"
                                ),
                            )?;
                            current_file_doc = Some(captured_doc);
                        }
                    }
                }
                _ if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _, _) = pending.swap_remove(idx);
                    let _ = state.step(&mut seq, SaveEvent::Finished { request_id: req });
                }
                _ => {}
            }
            if let Some(owner) = current_file_doc {
                check(
                    owner == doc_id,
                    format!("trial {trial} step {step_idx}: current_file owner mismatch"),
                )?;
            }
        }
    }
    Ok(())
}

/// Historical Bug H6 (`12d17ce`) + Counterexamples I-23, I-24, I-25, I-27:
/// `reconcile_editor_state` always restores every invariant after any document mutation.
fn prop_reconcile_editor_invariants(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..150 {
        let base = new_flow("sop");
        let l0 = base.lanes[0].id.clone();
        let l1 = base.lanes[1].id.clone();
        let (f1, s1_opt) = place_step(&base, StepKind::Start, GridSlot::new(&l0, 0, 0));
        let s1 = s1_opt.ok_or_else(|| "s1 place failed".to_owned())?;
        let (f2, s2_opt) = place_step(&f1, StepKind::Process, GridSlot::new(&l1, 0, 1));
        let s2 = s2_opt.ok_or_else(|| "s2 place failed".to_owned())?;
        let (f3, s3_opt) = place_step(&f2, StepKind::End, GridSlot::new(&l1, 0, 2));
        let s3 = s3_opt.ok_or_else(|| "s3 place failed".to_owned())?;
        let (flow, e1_opt) = add_line(&f3, End::auto(&s1), End::auto(&s2));
        let e1 = e1_opt.ok_or_else(|| "e1 add_line failed".to_owned())?;

        let mut selection = HashSet::from([s1.clone(), e1.clone()]);
        let mut selected_lane = rng.bool().then(|| l1.clone());
        let mut hover = HoverState::OnStep {
            step_id: s2.clone(),
        };

        // Test every tricky mode including our 3 newly discovered counterexamples:
        // - MovingSteps with empty step_ids / missing anchor (I-23)
        // - DraggingPaletteShape with target referencing lane l1 (I-24)
        // - ReconnectingLine whose fixed endpoint gets invalidated by reconnect_line (I-25)
        let mut mode = match trial % 7 {
            0 => EditorMode::MovingSteps {
                anchor_id: s1.clone(),
                step_ids: HashSet::new(), // Counterexample I-23
                start_slot: GridSlot::new(&l0, 0, 0),
                target: GridDropTarget::Cell(GridSlot::new(&l1, 0, 1)),
                moved: false,
            },
            1 => EditorMode::DraggingPaletteShape {
                kind: StepKind::Process,
                start_screen: Point::ZERO,
                target: Some(GridDropTarget::Cell(GridSlot::new(&l1, 0, 1))), // Counterexample I-24
                cursor_world: Some(Point::new(200.0, 200.0)),
                dragged: true,
            },
            2 => EditorMode::ReconnectingLine {
                line_id: e1.clone(),
                moving_from: true,
                fixed_end: End::auto(&s2), // Counterexample I-25 when e1 reconnects to s3
                cursor_world: Point::new(250.0, 120.0),
            },
            3 => EditorMode::DraggingLineSegment {
                line_id: e1.clone(),
                seg_idx: 1,
                horizontal: true,
                initial_path: vec![Point::ZERO, Point::new(100.0, 0.0)],
                from_side: Side::Right,
                to_side: Side::Left,
                preview_via: Vec::new(),
                moved: true,
            },
            4 => EditorMode::InlineEditing {
                target: InlineEditTarget::Step(s2.clone()),
            },
            5 => EditorMode::ConnectingFromStep {
                from_step: s2.clone(),
            },
            _ => EditorMode::ReorderingLane {
                lane_id: l1.clone(),
                start_world_y: 200.0,
                target_index: 0,
                moved: true,
            },
        };

        // Exclusive modes start with hidden hover.
        if mode.is_editing() || matches!(mode, EditorMode::ConnectingFromStep { .. }) {
            hover = HoverState::Hidden;
        }

        // Apply a mutating document change.
        let mutated = match rng.usize(4) {
            0 => remove_lane(&flow, &l1),
            1 => remove_items(&flow, &HashSet::from([s2.clone()])),
            2 => reconnect_line(&flow, &e1, End::auto(&s1), End::auto(&s3)),
            _ => remove_items(&flow, &HashSet::from([e1.clone()])),
        };
        mutated.check_invariants()?;

        let _ = reconcile_editor_state(
            &mutated,
            &mut selection,
            &mut selected_lane,
            &mut mode,
            &mut hover,
        );
        check_editor_invariants(
            &mutated,
            &selection,
            selected_lane.as_deref(),
            &mode,
            &hover,
        )
        .map_err(|e| format!("trial {trial}: post-reconcile invariant failed: {e}"))?;

        // Specifically verify DraggingPaletteShape cleared stale lane target if l1 was removed.
        if !mutated.lanes.iter().any(|l| l.id == l1)
            && let EditorMode::DraggingPaletteShape { target, .. } = &mode
        {
            check(
                target.is_none(),
                format!("trial {trial}: DraggingPaletteShape retained deleted lane target"),
            )?;
        }

        // Verify hit_drop_target always returns a valid lane ID in the layout.
        let layout = layout_flow(&mutated);
        let probe = Point::new(
            200.0 + (rng.usize(400) as f64),
            80.0 + (rng.usize(250) as f64),
        );
        if let Some(drop_target) = hit_drop_target(&mutated, &layout, probe) {
            check(
                mutated.lanes.iter().any(|l| l.id == drop_target.lane_id()),
                format!("trial {trial}: hit_drop_target returned unknown lane"),
            )?;
        }
    }
    Ok(())
}

/// Counterexample I-28: `Camera` zoom/offset stay finite & clamped even under adversarial inputs,
/// and world<->local transforms are exact inverses.
fn prop_camera_invariants(rng: &mut Rng) -> Result<(), String> {
    for trial in 0..150 {
        let mut cam = Camera::default();
        for _ in 0..20 {
            let cursor = Point::new(rng.usize(1200) as f64, rng.usize(800) as f64);
            match rng.usize(5) {
                0 => {
                    // Adversarial NaN / non-positive zoom factors must not poison camera.
                    let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.5][rng.usize(5)];
                    cam.zoom_at(cursor, bad);
                }
                1 => {
                    let factor = if rng.bool() { 1.15 } else { 1.0 / 1.15 };
                    let world_before = cam.local_to_world(cursor);
                    cam.zoom_at(cursor, factor);
                    let world_after = cam.local_to_world(cursor);
                    check(
                        world_before.distance(world_after) < 1e-6,
                        format!("trial {trial}: zoom_at drifted anchor point"),
                    )?;
                }
                2 => {
                    let dx = if rng.usize(5) == 0 {
                        f64::NAN
                    } else {
                        (rng.usize(200) as f64) - 100.0
                    };
                    let dy = (rng.usize(200) as f64) - 100.0;
                    cam.pan(dx, dy);
                }
                3 => {
                    let rect = if rng.usize(5) == 0 {
                        Rect::new(f64::NAN, 0.0, 500.0, 300.0)
                    } else {
                        Rect::new(
                            0.0,
                            0.0,
                            600.0 + (rng.usize(600) as f64),
                            300.0 + (rng.usize(400) as f64),
                        )
                    };
                    cam.fit_rect(1200.0, 800.0, rect, 24.0);
                }
                _ => {
                    let p = Point::new(
                        (rng.usize(2000) as f64) - 500.0,
                        (rng.usize(1500) as f64) - 200.0,
                    );
                    let roundtrip = cam.local_to_world(cam.world_to_local(p));
                    check(
                        roundtrip.distance(p) < 1e-6,
                        format!("trial {trial}: camera world<->local inverse drifted"),
                    )?;
                }
            }
            check(
                cam.zoom.is_finite()
                    && cam.zoom >= MIN_ZOOM
                    && cam.zoom <= MAX_ZOOM
                    && cam.offset.x.is_finite()
                    && cam.offset.y.is_finite(),
                format!("trial {trial}: camera invariants violated: {cam:?}"),
            )?;
        }
    }
    Ok(())
}

/// Verify context-menu reconciliation, multi-page view clamping, toolbar menu exclusivity,
/// and command registry uniqueness.
fn prop_popovers_pages_and_commands(rng: &mut Rng) -> Result<(), String> {
    let valid_lanes = HashSet::from(["l0", "l1"]);
    let valid_steps = HashSet::from(["s1", "s2"]);
    let valid_lines = HashSet::from(["e1"]);

    // ContextMenuState::reconcile closes stale step/line/lane targets, keeps valid & Empty.
    let mut ctx_step = ContextMenuState::Open {
        screen_pos: Point::new(100.0, 100.0),
        target: ContextMenuTarget::Step("gone".to_owned()),
    };
    ctx_step.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        !ctx_step.is_open(),
        "stale Step context menu did not close on reconcile",
    )?;

    let mut ctx_line = ContextMenuState::Open {
        screen_pos: Point::new(100.0, 100.0),
        target: ContextMenuTarget::Line("e1".to_owned()),
    };
    ctx_line.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        ctx_line.is_open(),
        "valid Line context menu unexpectedly closed on reconcile",
    )?;

    let mut ctx_lane = ContextMenuState::Open {
        screen_pos: Point::new(100.0, 100.0),
        target: ContextMenuTarget::Lane {
            lane_id: "removed-lane".to_owned(),
            index: 0,
        },
    };
    ctx_lane.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        !ctx_lane.is_open(),
        "stale Lane context menu did not close on reconcile",
    )?;

    let mut ctx_empty = ContextMenuState::Open {
        screen_pos: Point::new(50.0, 50.0),
        target: ContextMenuTarget::Empty {
            world_pt: Point::new(200.0, 200.0),
        },
    };
    ctx_empty.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        ctx_empty.is_open(),
        "Empty canvas context menu unexpectedly closed on reconcile",
    )?;

    let mut ctx_logo = ContextMenuState::Open {
        screen_pos: Point::new(40.0, 60.0),
        target: ContextMenuTarget::Logo,
    };
    ctx_logo.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        ctx_logo.is_open(),
        "Logo context menu unexpectedly closed on reconcile",
    )?;

    let mut ctx_pb = ContextMenuState::Open {
        screen_pos: Point::new(400.0, 120.0),
        target: ContextMenuTarget::PageBreak { col: 3 },
    };
    ctx_pb.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        ctx_pb.is_open(),
        "PageBreak context menu unexpectedly closed on reconcile",
    )?;

    let mut pb_mode = EditorMode::DraggingPageBreak {
        original_col: 6,
        target_col: 4,
    };
    let mut pb_sel = HashSet::new();
    let mut pb_lane = None;
    let mut pb_hover = HoverState::Hidden;
    let pb_flow = new_flow("sop");
    let pb_cancelled = reconcile_editor_state(
        &pb_flow,
        &mut pb_sel,
        &mut pb_lane,
        &mut pb_mode,
        &mut pb_hover,
    );
    check(
        !pb_cancelled
            && matches!(
                pb_mode,
                EditorMode::DraggingPageBreak {
                    original_col: 6,
                    target_col: 4
                }
            ),
        "DraggingPageBreak mode unexpectedly cancelled during reconcile",
    )?;

    let header_flow = new_flow("sop");
    let mut header_sel = HashSet::new();
    let mut header_lane = None;
    let mut header_mode = EditorMode::InlineEditing {
        target: InlineEditTarget::HeaderField("title".to_owned()),
    };
    let mut header_hover = HoverState::Hidden;
    let cancelled = reconcile_editor_state(
        &header_flow,
        &mut header_sel,
        &mut header_lane,
        &mut header_mode,
        &mut header_hover,
    );
    check(
        !cancelled && header_mode.editing_field() == Some("title"),
        "HeaderField inline edit unexpectedly cancelled during reconcile",
    )?;

    // PageViewMode::reconcile always keeps Page(idx) within 0..page_count and falls back to All on <= 1.
    for _ in 0..100 {
        let mut pv = if rng.bool() {
            PageViewMode::All
        } else {
            PageViewMode::Page(rng.usize(10))
        };
        let pages = rng.usize(6);
        pv.reconcile(pages);
        match pv {
            PageViewMode::All => {}
            PageViewMode::Page(idx) => {
                check(
                    pages > 1 && idx < pages,
                    format!(
                        "PageViewMode::reconcile left out-of-bounds Page({idx}) for {pages} pages"
                    ),
                )?;
            }
        }
    }

    // ToolbarMenu exclusivity across Export, Library, and ribbon popovers.
    let mut tm = ToolbarMenu::Closed;
    tm.toggle_export();
    check(
        tm == ToolbarMenu::Export,
        "toggle_export did not open Export",
    )?;
    tm.toggle_library();
    check(
        tm == ToolbarMenu::Library,
        "toggle_library did not switch from Export to Library",
    )?;
    tm.toggle(ToolbarMenu::FontFamily);
    check(
        tm == ToolbarMenu::FontFamily,
        "toggle did not switch from Library to FontFamily",
    )?;
    tm.toggle(ToolbarMenu::FontSize);
    check(
        tm == ToolbarMenu::FontSize,
        "toggle did not switch from FontFamily to FontSize",
    )?;
    tm.toggle(ToolbarMenu::SpacingPresets);
    check(
        tm == ToolbarMenu::SpacingPresets,
        "toggle did not switch from FontSize to SpacingPresets",
    )?;
    tm.toggle(ToolbarMenu::SpacingPresets);
    check(
        tm == ToolbarMenu::Closed,
        "second toggle on active popover did not close",
    )?;

    // CommandPaletteState transitions and CommandRegistry uniqueness.
    let closed = CommandPaletteState::Closed;
    let open = CommandPaletteState::Open { selected_index: 0 };
    check(
        !closed.is_open() && open.is_open(),
        "CommandPaletteState::is_open mismatch",
    )?;

    let registry = crate::editor::commands::default_command_registry();
    let mut ids = HashSet::new();
    for spec in registry.all() {
        check(
            ids.insert(spec.id) && !spec.title.is_empty() && !spec.category.is_empty(),
            format!("invalid or duplicate command spec: {spec:?}"),
        )?;
    }
    check(
        registry.all().len() >= 25,
        "command registry unexpectedly incomplete",
    )?;
    Ok(())
}

/// `DiscardPromptState` prevents re-entrant GPUI prompts, fences async prompt answers by
/// `(Token, doc_gen)`, and arms `AllowClose` when closing cleanly or after confirmation.
fn prop_discard_prompt_fencing(rng: &mut Rng) -> Result<(), String> {
    const INTENTS: [DiscardIntent; 3] = [
        DiscardIntent::NewFlow,
        DiscardIntent::OpenFlow,
        DiscardIntent::CloseWindow,
    ];
    for trial in 0..200 {
        let mut state = DiscardPromptState::Idle;
        let mut seq = Seq::default();
        let mut doc_gen: u64 = 0;
        let mut pending: Vec<(Token, u64, DiscardIntent)> = Vec::new();
        let mut latest_req: Option<Token> = None;

        for step_idx in 0..40 {
            match rng.usize(5) {
                0 => {
                    let intent = INTENTS[rng.usize(INTENTS.len())];
                    let is_dirty = rng.bool();
                    let was_prompting = matches!(state, DiscardPromptState::Prompting { .. });
                    let was_allow = state.allows_close();
                    let emitted: Vec<DiscardEffect> = state
                        .step(
                            &mut seq,
                            DiscardEvent::Request {
                                intent,
                                doc_gen,
                                is_dirty,
                            },
                        )
                        .into_iter()
                        .collect();
                    if was_prompting || was_allow {
                        check(
                            emitted.is_empty(),
                            format!(
                                "trial {trial} step {step_idx}: re-entrant or post-close prompt emitted effect"
                            ),
                        )?;
                    } else if !is_dirty {
                        check(
                            emitted == [DiscardEffect::Proceed(intent)],
                            "clean discard request did not proceed immediately",
                        )?;
                        check(
                            state.allows_close() == (intent == DiscardIntent::CloseWindow),
                            "clean CloseWindow did not arm AllowClose",
                        )?;
                        if intent == DiscardIntent::CloseWindow {
                            break;
                        }
                    } else {
                        check(emitted.len() == 1, "dirty request must emit ShowPrompt")?;
                        if let DiscardEffect::ShowPrompt {
                            request_id,
                            intent: shown,
                        } = emitted[0]
                        {
                            check(shown == intent, "ShowPrompt intent mismatch")?;
                            if let Some(prev) = latest_req {
                                check(request_id > prev, "discard prompt tokens not monotonic")?;
                            }
                            latest_req = Some(request_id);
                            pending.push((request_id, doc_gen, intent));
                        } else {
                            return Err("dirty request emitted non-ShowPrompt effect".to_owned());
                        }
                    }
                }
                1 => {
                    doc_gen = doc_gen.wrapping_add(1);
                }
                2 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, cap_gen, intent) = pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        DiscardEvent::ConfirmDiscard {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        check(
                            eff == DiscardEffect::Proceed(intent)
                                && latest_req == Some(req)
                                && cap_gen == doc_gen,
                            format!(
                                "trial {trial} step {step_idx}: stale ConfirmDiscard proceeded"
                            ),
                        )?;
                    }
                    if state.allows_close() {
                        break;
                    }
                }
                3 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, cap_gen, intent) = pending.swap_remove(idx);
                    let effects = state.step(
                        &mut seq,
                        DiscardEvent::ConfirmSaveAndProceed {
                            request_id: req,
                            current_doc_gen: doc_gen,
                        },
                    );
                    for eff in effects {
                        check(
                            eff == DiscardEffect::SaveThenProceed(intent)
                                && latest_req == Some(req)
                                && cap_gen == doc_gen,
                            format!(
                                "trial {trial} step {step_idx}: stale ConfirmSaveAndProceed fired"
                            ),
                        )?;
                    }
                }
                4 if !pending.is_empty() => {
                    let idx = rng.usize(pending.len());
                    let (req, _, _) = pending.swap_remove(idx);
                    let effects = state.step(&mut seq, DiscardEvent::Cancel { request_id: req });
                    check(effects.is_empty(), "Cancel must emit no effects")?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Run all pure desktop state-machine and camera property checks.
pub fn verify_desktop_state_machines() -> Result<(), String> {
    let mut rng = Rng::new(0xDE5C_0001_2026_1206);
    prop_hover_fencing(&mut rng)?;
    prop_open_file_fencing(&mut rng)?;
    prop_save_file_fencing(&mut rng)?;
    prop_discard_prompt_fencing(&mut rng)?;
    prop_reconcile_editor_invariants(&mut rng)?;
    prop_camera_invariants(&mut rng)?;
    prop_popovers_pages_and_commands(&mut rng)?;
    Ok(())
}
