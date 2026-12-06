//! Revision-keyed cache for `ComputedLayout` and connector crossing hops so hovering,
//! panning, zooming, hit-testing, and repainting large flowcharts avoid re-running A* routing.

use std::cell::RefCell;
use std::sync::Arc;

use flow_core::{ComputedLayout, Flow, Hop, layout_flow, line_hops};

use super::FlowchartEditor;
use super::state::PageViewMode;

/// Shared immutable snapshot of a computed flowchart layout and its crossing jump arcs.
#[derive(Debug, Clone)]
pub(in crate::editor) struct CachedLayout {
    pub layout: Arc<ComputedLayout>,
    pub hops: Arc<Vec<Vec<Hop>>>,
}

impl CachedLayout {
    pub(in crate::editor) fn compute(flow: &Flow) -> Self {
        let layout = layout_flow(flow);
        let hops = line_hops(&layout.line_paths);
        Self {
            layout: Arc::new(layout),
            hops: Arc::new(hops),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct LayoutCache {
    full: RefCell<Option<(u64, String, CachedLayout)>>,
    page: RefCell<Option<(u64, String, PageViewMode, CachedLayout)>>,
}

impl LayoutCache {
    fn get_or_compute_full(&self, doc_gen: u64, sheet_id: &str, flow: &Flow) -> CachedLayout {
        if let Some((cached_gen, ref cached_id, ref cached)) = *self.full.borrow()
            && cached_gen == doc_gen
            && cached_id == sheet_id
        {
            return cached.clone();
        }
        let computed = CachedLayout::compute(flow);
        *self.full.borrow_mut() = Some((doc_gen, sheet_id.to_owned(), computed.clone()));
        computed
    }

    fn get_or_compute_page(
        &self,
        doc_gen: u64,
        sheet_id: &str,
        page_view: PageViewMode,
        flow: &Flow,
    ) -> CachedLayout {
        if page_view == PageViewMode::All {
            return self.get_or_compute_full(doc_gen, sheet_id, flow);
        }
        if let Some((cached_gen, ref cached_id, cached_view, ref cached)) = *self.page.borrow()
            && cached_gen == doc_gen
            && cached_id == sheet_id
            && cached_view == page_view
        {
            return cached.clone();
        }
        let computed = CachedLayout::compute(flow);
        *self.page.borrow_mut() = Some((doc_gen, sheet_id.to_owned(), page_view, computed.clone()));
        computed
    }
}

impl FlowchartEditor {
    /// Return the cached `ComputedLayout` and crossing hops for the active sheet's full flow.
    pub(in crate::editor) fn cached_full_layout(&self) -> CachedLayout {
        let sheet = &self.sheets[self.active_sheet];
        self.layout_cache
            .get_or_compute_full(self.doc_gen, &sheet.id, sheet.history.current())
    }

    /// Return the cached `ComputedLayout` and crossing hops for the currently displayed viewport
    /// flow (recomputing once when `is_live_preview` reflects an active drag preview).
    pub(in crate::editor) fn cached_displayed_layout(
        &self,
        live_flow: &Flow,
        is_live_preview: bool,
    ) -> CachedLayout {
        if is_live_preview {
            return CachedLayout::compute(live_flow);
        }
        let sheet = &self.sheets[self.active_sheet];
        self.layout_cache.get_or_compute_page(
            self.doc_gen,
            &sheet.id,
            self.page_view_mode(),
            live_flow,
        )
    }
}
