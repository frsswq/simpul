//! Generative property checks for pure desktop editor state machines (`EditorMode`,
//! `HoverState`, `OpenFileState`, `SaveFileState`, `DiscardPromptState`, `DraftAutosaveState`,
//! `reconcile_editor_state`) and `Camera`.

mod conformance;
mod io;
mod snap;

use std::collections::HashSet;
use std::path::Path;

use flow_core::{
    End, GridSlot, Point, Rect, Side, StepKind, add_line, layout_flow, new_flow, place_step,
    reconnect_line, remove_items, remove_lane,
};
use simpul_kernel::{Seq, Token};

use super::{
    CommandPaletteState, ContextMenuState, ContextMenuTarget, EditorMode, HorizontalGap,
    HoverEffect, HoverEvent, HoverState, InlineEditTarget, PageViewMode, ToolbarMenu,
    check_editor_invariants, reconcile_editor_state,
};
use crate::camera::{Camera, MAX_ZOOM, MIN_ZOOM};
use crate::canvas_geom::{GridDropTarget, hit_drop_target};

pub(super) struct Rng(u64);

impl Rng {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(super) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }

    pub(super) fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

pub(super) fn check(cond: bool, msg: impl Into<String>) -> Result<(), String> {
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

        let mut mode = match trial % 14 {
            0 => EditorMode::MovingSteps {
                anchor_id: s1.clone(),
                step_ids: HashSet::new(),
                start_slot: GridSlot::new(&l0, 0, 0),
                target: GridDropTarget::Cell(GridSlot::new(&l1, 0, 1)),
                moved: false,
            },
            1 => EditorMode::DraggingPaletteShape {
                kind: StepKind::Process,
                start_screen: Point::ZERO,
                target: Some(GridDropTarget::Cell(GridSlot::new(&l1, 0, 1))),
                cursor_world: Some(Point::new(200.0, 200.0)),
                dragged: true,
            },
            2 => EditorMode::ReconnectingLine {
                line_id: e1.clone(),
                moving_from: true,
                fixed_end: End::auto(&s2),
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
            6 => EditorMode::DraggingZoomSlider {
                track_left: 900.0,
                track_width: 90.0,
            },
            7 => EditorMode::InlineEditing {
                target: InlineEditTarget::StepDocument(s2.clone()),
            },
            8 => EditorMode::DraggingPaletteDocument {
                start_screen: Point::ZERO,
                target_step: Some(s2.clone()),
                cursor_world: Some(Point::new(200.0, 120.0)),
                dragged: true,
            },
            9 => EditorMode::ResizingColumnGap {
                target: match rng.usize(3) {
                    0 => HorizontalGap::LeftMargin,
                    1 => HorizontalGap::Column(0),
                    _ => HorizontalGap::RightMargin,
                },
                start_world_x: 180.0,
                initial_gap: 80,
                current_gap: 92,
                moved: true,
            },
            10 => EditorMode::InlineEditing {
                target: InlineEditTarget::HorizontalGap(HorizontalGap::RightMargin),
            },
            11 => EditorMode::ResizingRowGap {
                lane_id: l1.clone(),
                track: 0,
                is_lane_bottom: false,
                start_world_y: 160.0,
                initial_gap: 56,
                current_gap: 70,
                moved: true,
            },
            12 => EditorMode::ResizingStepSpan {
                step_id: s1.clone(),
                dragging_bottom: true,
                start_lane: l0.clone(),
                start_track: 0,
                end_lane: l1.clone(),
                end_track: 0,
                moved: true,
            },
            _ => EditorMode::ReorderingLane {
                lane_id: l1.clone(),
                start_world_y: 200.0,
                target_index: 0,
                moved: true,
            },
        };

        if mode.is_editing() || matches!(mode, EditorMode::ConnectingFromStep { .. }) {
            hover = HoverState::Hidden;
        }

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

        if !mutated.lanes.iter().any(|l| l.id == l1)
            && let EditorMode::DraggingPaletteShape { target, .. } = &mode
        {
            check(
                target.is_none(),
                format!("trial {trial}: DraggingPaletteShape retained deleted lane target"),
            )?;
        }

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

    let mut ctx_doc = ContextMenuState::Open {
        screen_pos: Point::new(100.0, 100.0),
        target: ContextMenuTarget::StepDocument("gone".to_owned()),
    };
    ctx_doc.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        !ctx_doc.is_open(),
        "stale StepDocument context menu did not close on reconcile",
    )?;

    let mut ctx_sheet = ContextMenuState::Open {
        screen_pos: Point::new(200.0, 700.0),
        target: ContextMenuTarget::SheetTab { index: 0 },
    };
    ctx_sheet.reconcile(&valid_lanes, &valid_steps, &valid_lines);
    check(
        ctx_sheet.is_open(),
        "SheetTab context menu unexpectedly closed on reconcile",
    )?;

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

    let mut tm = ToolbarMenu::Closed;
    tm.toggle_export();
    check(
        tm == ToolbarMenu::Export,
        "toggle_export did not open Export",
    )?;
    tm.toggle(ToolbarMenu::FontFamily);
    check(
        tm == ToolbarMenu::FontFamily,
        "toggle did not switch from Export to FontFamily",
    )?;
    tm.toggle(ToolbarMenu::FontFamily);
    check(
        tm == ToolbarMenu::Closed,
        "second toggle on active popover did not close",
    )?;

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

    // Installed system font normalization: strips dot-prefixed internal names & control chars,
    // deduplicates case-insensitively, sorts alphabetically, and falls back when empty.
    let normalized = crate::editor::ribbon::normalize_installed_fonts(vec![
        ".SF NS Text".to_owned(),
        "  ".to_owned(),
        "Segoe UI".to_owned(),
        "arial".to_owned(),
        "Arial".to_owned(),
        ".AppleSystemUIFont".to_owned(),
        "IBM Plex Sans\n".to_owned(),
        "Calibri".to_owned(),
    ]);
    let names: Vec<&str> = normalized.iter().map(AsRef::as_ref).collect();
    check(
        names == vec!["Arial", "Calibri", "IBM Plex Sans", "Segoe UI"],
        format!("normalize_installed_fonts unexpected order/dedup: {names:?}"),
    )?;
    let fallback = crate::editor::ribbon::normalize_installed_fonts(vec![".SF Pro".to_owned()]);
    check(
        !fallback.is_empty()
            && fallback
                .windows(2)
                .all(|w| w[0].to_ascii_lowercase() <= w[1].to_ascii_lowercase()),
        format!("normalize_installed_fonts fallback invalid: {fallback:?}"),
    )?;
    Ok(())
}

/// Verify vertical lane header SVG atlas keys stay invariant across arbitrary zoom ticks,
/// quantize lane height drags to coarse buckets, and bound custom logo GPU cache evictions.
fn prop_paint_atlas_and_logo_cache() -> Result<(), String> {
    let baseline =
        crate::paint::lane_header_svg_spec("Approver", "Calibri", 11.0, true, 44.0, 180.0);
    // Zooming does not participate in `lane_header_svg_spec` (zoom is applied via GPU matrix);
    // repeated calls with identical logical inputs always yield the exact same cache key & size.
    for _ in 0..200 {
        let again =
            crate::paint::lane_header_svg_spec("Approver", "Calibri", 11.0, true, 44.0, 180.0);
        check(
            again == baseline,
            format!("lane_header_svg_spec drifted: {again:?} != {baseline:?}"),
        )?;
    }

    // Continuous world lane-height drag across 100..=400 must quantize into coarse 32px buckets.
    let mut keys = HashSet::new();
    for h in 100..=400 {
        let spec = crate::paint::lane_header_svg_spec(
            "Approver",
            "Calibri",
            11.0,
            true,
            44.0,
            f64::from(h),
        );
        keys.insert(spec.cache_key.to_string());
    }
    check(
        keys.len() <= 12,
        format!(
            "lane_header_svg_spec minted too many keys across 301 height steps: {}",
            keys.len()
        ),
    )?;

    // Non-finite dimensions clamp safely without panicking or producing NaN sizes.
    check(
        crate::paint::quantize_lane_header_extent(f64::NAN, 32.0, 32.0, 2048.0) == 32.0
            && crate::paint::quantize_lane_header_extent(f64::INFINITY, 32.0, 32.0, 2048.0) == 32.0,
        "quantize_lane_header_extent did not clamp non-finite values safely",
    )?;

    // Bounded LRU cache holds at most MAX_LOGO_CACHE_ENTRIES, promotes hits, and returns evicted
    // values so callers can call `window.drop_image(evicted)`.
    let cap = crate::paint::MAX_LOGO_CACHE_ENTRIES;
    let mut lru: crate::paint::BoundedLru<usize, usize> = crate::paint::BoundedLru::new(cap);
    for i in 0..cap {
        let evicted = lru.insert(i, i * 10);
        check(
            evicted.is_none(),
            format!("unexpected early eviction at insert {i}: {evicted:?}"),
        )?;
    }
    check(
        lru.len() == cap,
        format!("LRU len mismatch after fill: {}", lru.len()),
    )?;
    // Touch key 0 (sheet switch back to first logo) so key 1 becomes the LRU victim.
    check(
        lru.get_cloned(|k| *k == 0) == Some(0),
        "LRU did not hit key 0",
    )?;
    let evicted = lru.insert(cap, cap * 10);
    check(
        evicted == Some(10) && lru.len() == cap,
        format!("LRU evicted wrong entry after touching 0: {evicted:?}"),
    )?;

    let mut total_evicted = 0usize;
    for i in (cap + 1)..40 {
        if lru.insert(i, i * 10).is_some() {
            total_evicted += 1;
        }
        check(
            lru.len() <= cap,
            format!("LRU exceeded capacity {cap}: {}", lru.len()),
        )?;
    }
    check(
        total_evicted == 40 - (cap + 1),
        format!("expected {} evictions, got {total_evicted}", 40 - (cap + 1)),
    )?;
    Ok(())
}

/// Regression properties for UI anchoring, tooltip suppression, and WYSIWYG inline text editing:
/// 1. Sheet-tab & bottom-edge context menus anchor right at the click point (`Bottom` edge), never
///    offset by `-150px`, and always stay inside `[8, win - 8]`.
/// 2. Sheet-tab hover tooltips are suppressed whenever `ContextMenuState::Open` is active.
/// 3. Inline editor font sizing matches zoomed canvas text down to `6.0px` (no bump at 66% zoom)
///    and reserves `Textarea::xsmall()` padding (`+30px` w, `+16px` h) to prevent spurious wrapping.
fn prop_ui_regressions(rng: &mut Rng) -> Result<(), String> {
    use super::ui_layout::{
        ContextMenuVertical, compute_context_menu_placement, compute_inline_editor_dimensions,
        compute_inline_editor_font_size, should_show_sheet_tab_tooltips,
    };

    // Tooltip suppression predicate matches open/closed state exactly.
    check(
        should_show_sheet_tab_tooltips(None)
            && should_show_sheet_tab_tooltips(Some(&ContextMenuState::Closed)),
        "sheet tab tooltips unexpectedly disabled when context menu is closed",
    )?;
    let open_sheet = ContextMenuState::Open {
        screen_pos: Point::new(80.0, 660.0),
        target: ContextMenuTarget::SheetTab { index: 0 },
    };
    check(
        !should_show_sheet_tab_tooltips(Some(&open_sheet)),
        "sheet tab tooltips must be suppressed while context menu is open",
    )?;

    // Context menu anchoring across 300 randomized viewports & clicks.
    for trial in 0..300 {
        let win_w = 480.0 + (rng.usize(2000) as f32);
        let win_h = 360.0 + (rng.usize(1200) as f32);
        let menu_w = 216.0_f32;
        let est_h = 80.0 + (rng.usize(360) as f32);
        let force_upward = rng.bool();
        let click_x = rng.usize(win_w as usize) as f32;
        let click_y = if force_upward {
            // Sheet tab strip sits along the bottom ~48px of the window.
            win_h - 10.0 - (rng.usize(40) as f32)
        } else {
            rng.usize(win_h as usize) as f32
        };

        let placed = compute_context_menu_placement(
            click_x,
            click_y,
            win_w,
            win_h,
            menu_w,
            est_h,
            force_upward,
        );
        check(
            placed.left >= 8.0 && placed.left + menu_w <= win_w - 7.9,
            format!(
                "trial {trial}: menu X out of bounds: left={} win_w={win_w}",
                placed.left
            ),
        )?;
        match placed.vertical {
            ContextMenuVertical::Bottom(bottom_off) => {
                let bottom_edge_y = win_h - bottom_off;
                check(
                    bottom_off >= 8.0 && bottom_edge_y >= 47.9,
                    format!("trial {trial}: upward menu bottom_off={bottom_off} out of bounds"),
                )?;
                if force_upward {
                    check(
                        (bottom_edge_y - click_y).abs() <= 8.5,
                        format!(
                            "trial {trial}: sheet tab menu drifted from click_y={click_y} (bottom_edge_y={bottom_edge_y})"
                        ),
                    )?;
                }
            }
            ContextMenuVertical::Top(top_off) => {
                check(
                    !force_upward,
                    format!("trial {trial}: force_upward menu opened downward!"),
                )?;
                check(
                    top_off >= 8.0 && top_off <= (win_h - est_h - 8.0).max(8.0) + 0.1,
                    format!("trial {trial}: downward menu top_off={top_off} out of bounds"),
                )?;
            }
        }
    }

    // Inline editor font size and dimensions across 300 randomized zooms & box sizes.
    for trial in 0..300 {
        let base_pt = 8.0 + (rng.usize(28) as f64);
        let zoom = 0.25 + (rng.usize(275) as f64) / 100.0;
        let max_pt = 64.0;
        let fs = compute_inline_editor_font_size(base_pt, zoom, max_pt);
        let expected = (base_pt * zoom).clamp(6.0, max_pt) as f32;
        check(
            fs.is_finite() && (fs - expected).abs() < 1e-4,
            format!(
                "trial {trial}: inline font size {fs} != {expected} at base={base_pt} zoom={zoom}"
            ),
        )?;

        let line_h = (fs * 1.24).max(11.0);
        let widest = 4.0 + (rng.usize(500) as f32);
        let total_h = line_h * (1 + rng.usize(4)) as f32;
        let max_w = 40.0 + (rng.usize(800) as f32);
        let max_h = 28.0 + (rng.usize(300) as f32);
        let (w, h) = compute_inline_editor_dimensions(widest, total_h, line_h, max_w, max_h);
        check(
            w >= 32.0
                && w <= max_w.max(32.0) + 0.01
                && h >= line_h + 13.9
                && h <= max_h.max(line_h + 14.0) + 0.01,
            format!("trial {trial}: inline editor dims ({w}, {h}) out of ({max_w}, {max_h})"),
        )?;
        if widest + 30.0 <= max_w {
            check(
                w >= widest + 29.9,
                format!(
                    "trial {trial}: inline editor width {w} starved Textarea padding for widest={widest}"
                ),
            )?;
        }
        if total_h + 16.0 <= max_h {
            check(
                h >= total_h + 15.9,
                format!("trial {trial}: inline editor height {h} clipped total_h={total_h}"),
            )?;
        }
    }
    check(
        compute_inline_editor_font_size(f64::NAN, 1.0, 64.0) == 12.0,
        "non-finite inline font size did not fall back safely",
    )?;
    Ok(())
}

/// Run all pure desktop state-machine and camera property checks.
pub fn verify_desktop_state_machines() -> Result<(), String> {
    verify_desktop_state_machines_with_traces(None)
}

/// Run all pure desktop state-machine and camera property checks, optionally emitting
/// `everystate conform` JSONL traces into `traces_dir`.
pub fn verify_desktop_state_machines_with_traces(traces_dir: Option<&Path>) -> Result<(), String> {
    let mut rng = Rng::new(0xDE5C_0001_2026_1206);
    prop_hover_fencing(&mut rng)?;
    io::prop_open_file_fencing(&mut rng)?;
    io::prop_save_file_fencing(&mut rng)?;
    io::prop_discard_prompt_fencing(&mut rng)?;
    io::prop_draft_autosave_fencing(&mut rng)?;
    prop_reconcile_editor_invariants(&mut rng)?;
    prop_camera_invariants(&mut rng)?;
    prop_popovers_pages_and_commands(&mut rng)?;
    prop_paint_atlas_and_logo_cache()?;
    prop_ui_regressions(&mut rng)?;
    snap::prop_connector_drop_snapping()?;
    snap::prop_document_selection_reconcile()?;
    snap::prop_outline_sidebar_state()?;
    if let Some(dir) = traces_dir {
        conformance::write_desktop_traces(dir)?;
    }
    Ok(())
}
