//! Conformance trace recorder for `specs/WorkbookSheets.tla`.
//!
//! Exercises real `flow_core::Workbook` sheet mutations (`with_added_sheet`,
//! `with_duplicated_sheet`, `with_deleted_sheet`, `with_moved_sheet`) alongside
//! desktop tab-edit and transient UI state (`EditorMode`, `HoverState`,
//! `ContextMenuState`, `PageViewMode`).

use std::fmt::Write as _;
use std::path::Path;

use flow_core::{Workbook, new_flow};
use simpul_kernel::Seq;

use super::JsonlTrace;
use crate::editor::state::{
    ContextMenuState, ContextMenuTarget, EditorMode, HoverEvent, HoverState, InlineEditTarget,
    PageViewMode, sheet_tab_drop_target_index, sheet_tab_edge_scroll_delta,
    sheet_tab_insert_index_at,
};

struct SheetModelHarness {
    workbook: Workbook,
    id_map: Vec<(String, usize)>,
    next_id: usize,
    doc_gen: u64,
    mode: EditorMode,
    hover: HoverState,
    hover_seq: Seq,
    context_menu: ContextMenuState,
    page_view: PageViewMode,
}

impl SheetModelHarness {
    fn new() -> Self {
        let wb = Workbook::from_single_flow(new_flow("sop"), None);
        let first_id = wb.sheets[0].id.clone();
        Self {
            workbook: wb,
            id_map: vec![(first_id, 1)],
            next_id: 2,
            doc_gen: 0,
            mode: EditorMode::Idle,
            hover: HoverState::Hidden,
            hover_seq: Seq::default(),
            context_menu: ContextMenuState::Closed,
            page_view: PageViewMode::All,
        }
    }

    fn ensure_mapped(&mut self, sheet_id: &str) -> usize {
        if let Some(&(_, n)) = self.id_map.iter().find(|(id, _)| id == sheet_id) {
            return n;
        }
        let n = self.next_id;
        self.next_id += 1;
        self.id_map.push((sheet_id.to_owned(), n));
        n
    }

    fn clear_transient(&mut self) {
        self.mode = EditorMode::Idle;
        let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
        self.context_menu.close();
        self.page_view = PageViewMode::All;
    }

    fn state_json(&mut self) -> String {
        let sheet_ids: Vec<String> = self.workbook.sheets.iter().map(|s| s.id.clone()).collect();
        let mut seq = String::from("[");
        for (i, sid) in sheet_ids.iter().enumerate() {
            if i > 0 {
                seq.push(',');
            }
            let num = self.ensure_mapped(sid);
            let _ = write!(seq, "{num}");
        }
        seq.push(']');
        let active_1 = self.workbook.active_sheet + 1;
        let editing_tab = match self.mode {
            EditorMode::InlineEditing {
                target: InlineEditTarget::SheetTab(idx),
            } => idx + 1,
            _ => 0,
        };
        let dragging_tab = match self.mode {
            EditorMode::DraggingSheetTab { from_index, .. } => from_index + 1,
            _ => 0,
        };
        let transient_dirty = self.hover != HoverState::Hidden
            || !matches!(self.context_menu, ContextMenuState::Closed)
            || self.page_view != PageViewMode::All;
        format!(
            "{{\"sheets\":{seq},\"active\":{active_1},\"nextId\":{},\"docGen\":{},\"editingTab\":{editing_tab},\"draggingTab\":{dragging_tab},\"transientDirty\":{transient_dirty}}}",
            self.next_id, self.doc_gen
        )
    }
}

pub(super) fn record_workbook_sheets(path: &Path) -> Result<(), String> {
    let mut trace = JsonlTrace::create(path)?;
    let mut h = SheetModelHarness::new();
    h.workbook.check_invariants()?;
    trace.init(&h.state_json())?;

    // 1. Touch transient UI state (open context menu + page view).
    h.context_menu = ContextMenuState::Open {
        screen_pos: flow_core::Point::new(10.0, 10.0),
        target: ContextMenuTarget::Empty {
            world_pt: flow_core::Point::new(10.0, 10.0),
        },
    };
    h.page_view = PageViewMode::Page(0);
    trace.next_step("TouchTransient", &h.state_json())?;

    // 2. Begin inline sheet tab edit on sheet 1 (clears transient state).
    h.clear_transient();
    h.mode = EditorMode::InlineEditing {
        target: InlineEditTarget::SheetTab(0),
    };
    trace.next_step("BeginTabEdit", &h.state_json())?;

    // 3. Commit sheet rename on sheet 1.
    h.workbook = h.workbook.with_renamed_sheet(0, "Intake".to_owned());
    h.workbook.check_invariants()?;
    h.mode = EditorMode::Idle;
    h.doc_gen += 1;
    trace.next_step("CommitTabEdit", &h.state_json())?;

    // 4. Add a second sheet (resets transient state, activates sheet 2).
    h.clear_transient();
    h.workbook = h.workbook.with_added_sheet(None);
    h.workbook.check_invariants()?;
    h.doc_gen += 1;
    trace.next_step("AddSheet", &h.state_json())?;

    // 5. Dirty transient state then duplicate sheet 1 (index 0).
    h.page_view = PageViewMode::Page(0);
    trace.next_step("TouchTransient", &h.state_json())?;
    h.clear_transient();
    h.workbook = h.workbook.with_duplicated_sheet(0);
    h.workbook.check_invariants()?;
    h.doc_gen += 1;
    trace.next_step("DuplicateSheet", &h.state_json())?;

    // 6. Switch back to sheet 1 (index 0).
    h.clear_transient();
    h.workbook.active_sheet = 0;
    h.workbook.check_invariants()?;
    trace.next_step("SwitchSheet", &h.state_json())?;

    // 7. Begin tab edit on sheet 3, then move sheet 1 to position 3 (clears tab edit, preserves active ID).
    h.clear_transient();
    h.mode = EditorMode::InlineEditing {
        target: InlineEditTarget::SheetTab(2),
    };
    trace.next_step("BeginTabEdit", &h.state_json())?;
    h.clear_transient();
    h.workbook = h.workbook.with_moved_sheet(0, 2);
    h.workbook.check_invariants()?;
    h.doc_gen += 1;
    trace.next_step("MoveSheet", &h.state_json())?;

    // 7b. Begin a sheet tab drag on index 1, cancel it, then drag index 2 to gap 0 (target 0).
    h.clear_transient();
    h.workbook.active_sheet = 1;
    h.mode = EditorMode::DraggingSheetTab {
        from_index: 1,
        start_screen_x: 120.0,
        insert_index: None,
        moved: false,
    };
    trace.next_step("BeginTabDrag", &h.state_json())?;
    h.mode = EditorMode::Idle;
    trace.next_step("CancelTabDrag", &h.state_json())?;

    h.clear_transient();
    h.workbook.active_sheet = 2;
    h.mode = EditorMode::DraggingSheetTab {
        from_index: 2,
        start_screen_x: 240.0,
        insert_index: Some(0),
        moved: true,
    };
    trace.next_step("BeginTabDrag", &h.state_json())?;
    let drop_target = sheet_tab_drop_target_index(h.workbook.sheets.len(), 2, 0)
        .ok_or_else(|| "expected valid drop target for (2 -> gap 0)".to_owned())?;
    h.workbook = h.workbook.with_moved_sheet(2, drop_target);
    h.workbook.check_invariants()?;
    h.mode = EditorMode::Idle;
    h.doc_gen += 1;
    trace.next_step("DropTabDrag", &h.state_json())?;

    // Pure geometry checks for sheet tab drop targets, gap lookup, and edge auto-scroll.
    if sheet_tab_drop_target_index(3, 1, 1).is_some()
        || sheet_tab_drop_target_index(3, 1, 2).is_some()
        || sheet_tab_drop_target_index(3, 0, 3) != Some(2)
        || sheet_tab_drop_target_index(3, 2, 0) != Some(0)
    {
        return Err("sheet_tab_drop_target_index returned wrong target".to_owned());
    }
    if sheet_tab_insert_index_at(&[50.0, 150.0, 250.0], 10.0) != 0
        || sheet_tab_insert_index_at(&[50.0, 150.0, 250.0], 100.0) != 1
        || sheet_tab_insert_index_at(&[50.0, 150.0, 250.0], 290.0) != 3
    {
        return Err("sheet_tab_insert_index_at returned wrong gap".to_owned());
    }
    if sheet_tab_edge_scroll_delta(100.0, 400.0, 105.0) <= 0.0
        || sheet_tab_edge_scroll_delta(100.0, 400.0, 395.0) >= 0.0
        || sheet_tab_edge_scroll_delta(100.0, 400.0, 250.0) != 0.0
    {
        return Err("sheet_tab_edge_scroll_delta returned wrong direction".to_owned());
    }

    // 8. Delete sheet 2 (index 1); active index shifts left cleanly.
    h.clear_transient();
    h.workbook = h.workbook.with_deleted_sheet(1);
    h.workbook.check_invariants()?;
    h.doc_gen += 1;
    trace.next_step("DeleteSheet", &h.state_json())?;

    trace.finish()
}
