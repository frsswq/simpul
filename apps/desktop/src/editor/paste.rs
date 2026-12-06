//! Paste placement: where pasted shapes land on the grid and keeping them in view.

use flow_core::{FlowClipboard, PastePlacement, Point, Rect, paste_clipboard, paste_clipboard_at};

use super::FlowchartEditor;
use super::state::CHROME_SLOT;
use crate::canvas_geom::{GridDropTarget, hit_drop_target};

impl FlowchartEditor {
    /// World point of the visible canvas center.
    fn view_center_world(&self) -> Point {
        let w = f64::from(self.canvas_bounds.size.width);
        let h = f64::from(self.canvas_bounds.size.height);
        self.camera.local_to_world(Point::new(w / 2.0, h / 2.0))
    }

    /// Visible world rectangle of the canvas.
    fn visible_world_rect(&self) -> Rect {
        let w = f64::from(self.canvas_bounds.size.width);
        let h = f64::from(self.canvas_bounds.size.height);
        let tl = self.camera.local_to_world(Point::new(0.0, 0.0));
        let br = self.camera.local_to_world(Point::new(w, h));
        Rect::new(tl.x, tl.y, (br.x - tl.x).max(0.0), (br.y - tl.y).max(0.0))
    }

    /// Paste `clip` at the grid cell under the pointer (when it is over the visible canvas),
    /// otherwise at the cell nearest the view center. Falls back to one column right of the
    /// source when neither point is inside a swimlane.
    pub(super) fn paste_at_pointer_or_center(
        &self,
        clip: &FlowClipboard,
    ) -> (flow_core::Flow, Vec<String>) {
        let flow = self.flow();
        let cached = self.cached_full_layout();
        let visible = self.visible_world_rect();
        let pointer = self
            .slots
            .get(&CHROME_SLOT)
            .and_then(|chrome| chrome.pointer_world)
            .filter(|pt| visible.contains(*pt));
        let target = pointer
            .and_then(|pt| hit_drop_target(flow, &cached.layout, pt))
            .or_else(|| hit_drop_target(flow, &cached.layout, self.view_center_world()));
        let Some(target) = target else {
            return paste_clipboard(flow, clip, 1);
        };
        let (lane, track, col) = match target {
            GridDropTarget::Cell(slot) => (slot.lane, slot.track, slot.col),
            GridDropTarget::InsertColumn { lane, track, col } => (lane, track, col),
            GridDropTarget::InsertTrack {
                lane,
                insert_track,
                col,
            } => (lane, insert_track, col),
        };
        paste_clipboard_at(
            flow,
            clip,
            PastePlacement::At {
                lane: &lane,
                track,
                col,
            },
        )
    }

    /// Pan the view so the given steps are visible, centering them when any is off-screen.
    pub(super) fn reveal_steps(&mut self, step_ids: &[String]) {
        let cached = self.cached_full_layout();
        let rects: Vec<Rect> = step_ids
            .iter()
            .filter_map(|id| cached.layout.step_rect(id))
            .collect();
        let Some(first) = rects.first().copied() else {
            return;
        };
        let union = rects.iter().skip(1).fold(first, |acc, r| {
            let x0 = acc.x.min(r.x);
            let y0 = acc.y.min(r.y);
            let x1 = acc.right().max(r.right());
            let y1 = acc.bottom().max(r.bottom());
            Rect::new(x0, y0, x1 - x0, y1 - y0)
        });
        let visible = self.visible_world_rect();
        let inside = union.x >= visible.x
            && union.y >= visible.y
            && union.right() <= visible.right()
            && union.bottom() <= visible.bottom();
        if inside {
            return;
        }
        let center = self.camera.world_to_local(union.center());
        let w = f64::from(self.canvas_bounds.size.width);
        let h = f64::from(self.canvas_bounds.size.height);
        self.camera.pan(w / 2.0 - center.x, h / 2.0 - center.y);
    }
}
