//! Revision-keyed cache for `ComputedLayout` and connector crossing hops so hovering,
//! panning, zooming, hit-testing, and repainting large flowcharts avoid re-running A* routing.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;

use flow_core::{
    ComputedLayout, Flow, FlowOutline, Hop, LayoutMetrics, layout_flow_with_metrics,
    line_hops_with_metrics, project_flow_outline,
};

use super::FlowchartEditor;
use super::perf::PerfMonitorHandle;
use super::state::PageViewMode;

/// Shared immutable snapshot of a computed flowchart layout and its crossing jump arcs.
#[derive(Debug, Clone)]
pub(in crate::editor) struct CachedLayout {
    pub layout: Arc<ComputedLayout>,
    pub hops: Arc<Vec<Vec<Hop>>>,
}

impl CachedLayout {
    fn compute_with_metrics(flow: &Flow) -> (Self, f64, LayoutMetrics) {
        let start = Instant::now();
        let (layout, mut metrics) = layout_flow_with_metrics(flow);
        let (hops, hops_metrics) = line_hops_with_metrics(&layout.line_paths);
        metrics.hops = hops_metrics;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let cached = Self {
            layout: Arc::new(layout),
            hops: Arc::new(hops),
        };
        (cached, ms, metrics)
    }
}

#[derive(Debug, Default)]
pub(super) struct LayoutCache {
    full: RefCell<Option<(u64, String, CachedLayout)>>,
    page: RefCell<Option<(u64, String, PageViewMode, CachedLayout)>>,
    outline: RefCell<Option<(u64, String, Arc<FlowOutline>)>>,
}

impl LayoutCache {
    fn get_or_compute_full(
        &self,
        doc_gen: u64,
        sheet_id: &str,
        flow: &Flow,
        perf: Option<&PerfMonitorHandle>,
    ) -> CachedLayout {
        if let Some((cached_gen, ref cached_id, ref cached)) = *self.full.borrow()
            && cached_gen == doc_gen
            && cached_id == sheet_id
        {
            if let Some(p) = perf {
                p.record_layout_hit();
            }
            return cached.clone();
        }
        let (computed, ms, metrics) = CachedLayout::compute_with_metrics(flow);
        if let Some(p) = perf {
            p.record_layout_miss(ms, metrics);
        }
        *self.full.borrow_mut() = Some((doc_gen, sheet_id.to_owned(), computed.clone()));
        computed
    }

    fn get_or_compute_page(
        &self,
        doc_gen: u64,
        sheet_id: &str,
        page_view: PageViewMode,
        flow: &Flow,
        perf: Option<&PerfMonitorHandle>,
    ) -> CachedLayout {
        if page_view == PageViewMode::All {
            return self.get_or_compute_full(doc_gen, sheet_id, flow, perf);
        }
        if let Some((cached_gen, ref cached_id, cached_view, ref cached)) = *self.page.borrow()
            && cached_gen == doc_gen
            && cached_id == sheet_id
            && cached_view == page_view
        {
            if let Some(p) = perf {
                p.record_layout_hit();
            }
            return cached.clone();
        }
        let (computed, ms, metrics) = CachedLayout::compute_with_metrics(flow);
        if let Some(p) = perf {
            p.record_layout_miss(ms, metrics);
        }
        *self.page.borrow_mut() = Some((doc_gen, sheet_id.to_owned(), page_view, computed.clone()));
        computed
    }

    fn get_or_compute_outline(
        &self,
        doc_gen: u64,
        sheet_id: &str,
        flow: &Flow,
    ) -> Arc<FlowOutline> {
        if let Some((cached_gen, ref cached_id, ref cached)) = *self.outline.borrow()
            && cached_gen == doc_gen
            && cached_id == sheet_id
        {
            return Arc::clone(cached);
        }
        let computed = Arc::new(project_flow_outline(flow));
        *self.outline.borrow_mut() = Some((doc_gen, sheet_id.to_owned(), Arc::clone(&computed)));
        computed
    }
}

impl FlowchartEditor {
    /// Return the cached `ComputedLayout` and crossing hops for the active sheet's full flow.
    pub(in crate::editor) fn cached_full_layout(&self) -> CachedLayout {
        let sheet = &self.sheets[self.active_sheet];
        let perf = self.perf_handle();
        self.layout_cache.get_or_compute_full(
            self.doc_gen,
            &sheet.id,
            sheet.history.current(),
            perf.as_ref(),
        )
    }

    /// Return the cached `ComputedLayout` and crossing hops for the currently displayed viewport
    /// flow (recomputing once when `is_live_preview` reflects an active drag preview).
    pub(in crate::editor) fn cached_displayed_layout(
        &self,
        live_flow: &Flow,
        is_live_preview: bool,
    ) -> CachedLayout {
        let perf = self.perf_handle();
        if is_live_preview {
            let (computed, ms, metrics) = CachedLayout::compute_with_metrics(live_flow);
            if let Some(p) = perf.as_ref() {
                p.record_layout_miss(ms, metrics);
            }
            return computed;
        }
        let sheet = &self.sheets[self.active_sheet];
        self.layout_cache.get_or_compute_page(
            self.doc_gen,
            &sheet.id,
            self.page_view_mode(),
            live_flow,
            perf.as_ref(),
        )
    }

    /// Return the cached start-to-finish [`FlowOutline`] for the active sheet.
    pub(in crate::editor) fn cached_outline(&self) -> Arc<FlowOutline> {
        let sheet = &self.sheets[self.active_sheet];
        self.layout_cache
            .get_or_compute_outline(self.doc_gen, &sheet.id, sheet.history.current())
    }
}
