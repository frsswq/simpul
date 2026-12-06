//! Pure UI-independent layout helpers for context menu anchoring, tooltip suppression,
//! and WYSIWYG inline text editor geometry so both the GPUI views and `verify_desktop`
//! exercise the exact same math.

use super::ContextMenuState;

/// Vertical anchor edge for a floating context menu inside the window viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::editor) enum ContextMenuVertical {
    /// Anchor the menu's top edge at `offset` pixels below the top of the window.
    Top(f32),
    /// Anchor the menu's bottom edge at `offset` pixels above the bottom of the window.
    Bottom(f32),
}

/// Computed window-relative coordinates for a floating context menu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::editor) struct ContextMenuPlacement {
    pub left: f32,
    pub vertical: ContextMenuVertical,
}

/// Compute on-screen placement for a context menu triggered at `(click_x, click_y)` inside a
/// `(win_w, win_h)` viewport.
///
/// Bottom-edge menus and sheet-tab menus (`force_upward = true`) open upward with their bottom
/// edge anchored right at `click_y` (never offset by a hardcoded height guess).
pub(in crate::editor) fn compute_context_menu_placement(
    click_x: f32,
    click_y: f32,
    win_w: f32,
    win_h: f32,
    menu_w: f32,
    est_h: f32,
    force_upward: bool,
) -> ContextMenuPlacement {
    let max_x = (win_w - menu_w - 8.0).max(8.0);
    let left = click_x.clamp(8.0, max_x);
    let open_upward = force_upward || (click_y + est_h > win_h - 8.0 && click_y > est_h);
    let vertical = if open_upward {
        let bottom_offset = (win_h - click_y).clamp(8.0, (win_h - 48.0).max(8.0));
        ContextMenuVertical::Bottom(bottom_offset)
    } else {
        let max_y = (win_h - est_h - 8.0).max(8.0);
        ContextMenuVertical::Top(click_y.clamp(8.0, max_y))
    };
    ContextMenuPlacement { left, vertical }
}

/// Sheet tab hover tooltips must be suppressed while a context menu is open so the tooltip
/// popup never overlaps the bottom menu item.
pub(in crate::editor) const fn should_show_sheet_tab_tooltips(
    menu: Option<&ContextMenuState>,
) -> bool {
    !matches!(menu, Some(ContextMenuState::Open { .. }))
}

/// Compute the zoomed inline editor font size matching `paint_wrapped_text` down to `6.0px`
/// so zoomed-out shapes (`50%..75%`) do not jump to a larger font when entering inline edit.
pub(in crate::editor) fn compute_inline_editor_font_size(
    base_pt: f64,
    zoom: f64,
    max_pt: f64,
) -> f32 {
    if !base_pt.is_finite() || !zoom.is_finite() || !max_pt.is_finite() {
        return 12.0;
    }
    let hi = max_pt.max(6.0);
    (base_pt * zoom).clamp(6.0, hi) as f32
}

/// Compute snug `Textarea::xsmall()` dimensions around shaped text `(widest, total_h)` inside
/// `(max_w, max_h)`, reserving internal padding (`+30px` horizontal, `+16px` vertical) so
/// single-line labels stay on one line with zero scrollbar while the outer flex shell centers
/// or right-aligns them identically to the canvas text.
pub(in crate::editor) fn compute_inline_editor_dimensions(
    widest: f32,
    total_h: f32,
    line_h: f32,
    max_w: f32,
    max_h: f32,
) -> (f32, f32) {
    let safe_max_w = max_w.max(32.0);
    let safe_max_h = max_h.max(line_h + 14.0);
    let w = (widest + 30.0).clamp(32.0, safe_max_w);
    let h = (total_h + 16.0).clamp(line_h + 14.0, safe_max_h);
    (w, h)
}
