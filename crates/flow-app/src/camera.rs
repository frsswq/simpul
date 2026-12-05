//! Explicit world-to-screen camera for the flowchart canvas viewport.

use flow_core::{Point, Rect};

pub const MIN_ZOOM: f64 = 0.1;
pub const MAX_ZOOM: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Translation in viewport-local pixels applied after scaling.
    pub offset: Point,
    /// Scale factor (screen pixels per world pixel).
    pub zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            offset: Point::new(40.0, 40.0),
            zoom: 1.0,
        }
    }
}

impl Camera {
    /// Convert a world coordinate to viewport-local pixel coordinates.
    pub fn world_to_local(self, world: Point) -> Point {
        Point::new(
            self.offset.x + world.x * self.zoom,
            self.offset.y + world.y * self.zoom,
        )
    }

    /// Convert a viewport-local pixel coordinate to world coordinates.
    pub fn local_to_world(self, local: Point) -> Point {
        Point::new(
            (local.x - self.offset.x) / self.zoom,
            (local.y - self.offset.y) / self.zoom,
        )
    }

    /// Convert a world rectangle to viewport-local pixel coordinates.
    pub fn world_rect_to_local(self, rect: Rect) -> Rect {
        let top_left = self.world_to_local(Point::new(rect.x, rect.y));
        Rect::new(
            top_left.x,
            top_left.y,
            rect.width * self.zoom,
            rect.height * self.zoom,
        )
    }

    /// Zoom around a viewport-local anchor point so the world point under the cursor stays fixed.
    pub fn zoom_at(&mut self, cursor_local: Point, factor: f64) {
        let world_before = self.local_to_world(cursor_local);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.offset = Point::new(
            cursor_local.x - world_before.x * self.zoom,
            cursor_local.y - world_before.y * self.zoom,
        );
    }

    /// Pan the camera by a delta in screen pixels.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.offset.x += dx;
        self.offset.y += dy;
    }

    /// Fit a world bounding box inside a viewport of size `(view_w, view_h)` with `padding`.
    pub fn fit_rect(&mut self, view_w: f64, view_h: f64, world: Rect, padding: f64) {
        if view_w <= 1.0 || view_h <= 1.0 || world.width <= 1.0 || world.height <= 1.0 {
            return;
        }
        let avail_w = (view_w - padding * 2.0).max(40.0);
        let avail_h = (view_h - padding * 2.0).max(40.0);
        let zoom = (avail_w / world.width)
            .min(avail_h / world.height)
            .clamp(MIN_ZOOM, 1.5);
        self.zoom = zoom;
        self.offset = Point::new(
            (view_w - world.width * zoom) / 2.0 - world.x * zoom,
            (view_h - world.height * zoom) / 2.0 - world.y * zoom,
        );
    }
}

/// Snap a scalar coordinate to the nearest integer pixel for crisp strokes.
pub fn snap_px(value: f64) -> f32 {
    value.round() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_at_keeps_world_point_invariant() {
        let mut cam = Camera::default();
        let cursor = Point::new(320.0, 240.0);
        let before = cam.local_to_world(cursor);
        cam.zoom_at(cursor, 1.5);
        let after = cam.local_to_world(cursor);
        assert!((before.x - after.x).abs() < 1e-6);
        assert!((before.y - after.y).abs() < 1e-6);
    }

    #[test]
    fn fit_rect_centers_world_content() {
        let mut cam = Camera::default();
        cam.fit_rect(1000.0, 600.0, Rect::new(0.0, 0.0, 1200.0, 500.0), 40.0);
        let center_local = cam.world_to_local(Point::new(600.0, 250.0));
        assert!((center_local.x - 500.0).abs() < 1e-3);
        assert!((center_local.y - 300.0).abs() < 1e-3);
    }
}
