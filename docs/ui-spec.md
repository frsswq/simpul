# Simpul Desktop UI Specification (`simpul-desktop`)

This document defines the UI rules, workspace regions, pointer cursor contract, and copy rules for Simpul.
All numeric token values (hex colors, corner radii, spacing steps, typography scales, control heights, icon sizes, and shadow tiers) live in `apps/desktop/src/theme.rs` as the single source of truth.

## Design Rules

1. **Theme tokens only.**
   Read colors, radii, spacing, typography, control sizes, and shadows from `apps/desktop/src/theme.rs`.
   Never write raw hex literals or off-scale spacing inside editor chrome modules.
2. **Paired surfaces and foregrounds.**
   Pair each surface token (`BACKGROUND`, `CARD`, `SIDEBAR`, `PRIMARY`, `ACCENT`, `MUTED`, `HOVER`) with its matching foreground token so text and icons keep clean contrast.
3. **One primary accent per screen.**
   Reserve `PRIMARY` for the primary `Export` action, active page tab underlines, and pane titles.
4. **Separate app chrome fonts from diagram fonts.**
   Bundle `Inter` v4.1 (`apps/desktop/assets/fonts/`) as `UI_FONT_FAMILY` with OpenType kerning (`font_features_ui()`) and tabular numerals (`font_features_tabular()`) on numeric indicators.
   Keep diagram template fonts (`Georgia`, `Calibri`, `Arial Narrow`) in `crates/flow-core/src/style.rs`.
5. **Single floating elevation tier.**
   Use `shadow_popover()` for all floating overlays (`Export` menu, Draft Library popover, canvas context menus, Command Palette modal, and inline text editor).

## Workspace Shell Regions

Keep the window structure fixed to five regions:

1. **Unified Top Toolbar (`TOOLBAR_HEIGHT`):** Simpul app icon, icon-only action buttons with hover tooltips (`New`, `Open`, `Save`, `Draft Library`, `Undo`, `Redo`, `Edit Text`, `Delete`, `Number Shapes`, `Grid`, `Compact Grid`), `Command Palette` (`Ctrl+K`), `Properties` pane toggle, and the primary `Export` dropdown (`Visio .vsdx`, `draw.io .drawio`, `PDF .pdf`, `PNG .png`).
   The native window titlebar displays `<Document Name> - Simpul`.
2. **Collapsible `Shapes` Stencil Pane (`SHAPES_RAIL_WIDTH` default / `SHAPES_PANE_WIDTH` expanded):** Opens collapsed as a slim icon rail with draggable `Process`, `Decision`, `Subprocess`, `Start/End`, and `Swimlane` items, and expands to a labeled 2-column stencil grid.
3. **Strict Grid Canvas Viewport:** Neutral pasteboard, elevated diagram sheet with click-to-edit header `Title` and `Code` plus a clickable top-left `Logo` menu (`Replace Logo Image...`, `Reset to Default Logo`, `Hide Logo`), optional faint alignment guides, draggable vertical dashed print page-break guides (plus right-click insert/remove/reset) on multi-page diagrams, live spatial drop guides during drags, 2-row Top/Bottom `AutoConnect` menus, right-click context menus (shapes, connectors, swimlane headers, page breaks, empty canvas), flow-direction Off-Page Connector pentagon badges in single-page preview, and an optional Pan & Zoom minimap.
4. **Collapsible `Properties` Task Pane (`PROPERTIES_PANE_WIDTH`):** Collapsed by default so the canvas opens at maximum width, showing Visio-style `Font & Size` formatting (font family presets, `A-`/`A+` size steppers, size preset chips, Bold toggle, Reset, and `Mixed` state across multi-selections) for single-selected or multi-selected shapes, connectors, and swimlanes, alongside shape controls (read-only grid coordinates `Col N · Row M`, `Change Shape` 4-icon strip, `Single` / `Multiple` document callout toggle) and connector controls (quick `Yes` / `No` labels, `Start Side` / `End Side` port overrides, `Reset Routing`).
5. **Bottom Page Strip and Status Bar (`PAGE_TAB_HEIGHT` and `STATUS_BAR_HEIGHT`):** Active `Flowchart` tab (or clickable `All`, `Page 1`, `Page 2`, ... tabs when a flowchart spans multiple print pages), status messages, tabular page and item counts, Pan & Zoom toggle, Fit to Window button, and zoom controls with click-to-reset percentage.

## Canvas Pointer Cursors

One hit classifier (`apps/desktop/src/editor/pointer/hit.rs`) controls both the mouse-down action and the hover cursor so they always agree.

| Target or interaction | Cursor |
| --- | --- |
| Empty canvas, pasteboard, Pan & Zoom minimap, and area selection | Arrow |
| Unselected or selected shape body, and swimlane header | Open hand (closed hand during slot move or lane reorder) |
| Connection point, connector end handle, connect mode (`C` / `Ctrl+3`), and connector drawing or gluing | Crosshair |
| Selected connector segment midpoint handle (and segment drag) | Vertical resize (horizontal segment) / Horizontal resize (vertical segment) |
| `AutoConnect` arrow, `AutoConnect` mini-menu shape, connector line, and header logo | Pointing hand |
| Flowchart header title and code text | I-beam (click to edit inline) |
| Print page-break line and `Page N` pill | Horizontal resize (drag to adjust cut column) |
| Space held, or pan in progress | Open hand, then closed hand |
| Stencil shape or swimlane dragged over the page | Copy |
| Stencil shape or swimlane dragged outside the page | Not allowed |

During a drag, the cursor stays locked across the window until button release.
GPUI has no four-headed move cursor, so Simpul uses open and closed hand cursors.
On Windows, GPUI renders open hand, closed hand, and copy cursors as the standard arrow.

## Copy and Audience Rules

Simpul is for non-technical business users.

- Never surface `.json`, `JSON`, schema jargon, or internal element IDs in buttons, titles, dialogs, or status messages.
- Use standard Microsoft Visio terminology across controls and messages: `Process`, `Decision`, `Subprocess`, `Start/End`, `Connector`, `Swimlane`, `Change Shape`, `Number Shapes`, `Fit to Window`, `Pan & Zoom`, `Properties`, `Export`, and `draw.io`.
- Prefer crisp vector icons with hover tooltips over text abbreviations.
- Keep destructive controls calm (neutral ghost icons instead of bright red pills) unless confirming an irreversible action.

## Visual Verification

After any UI layout or styling edit, capture and inspect a live headless screenshot outside the git repository:

```bash
./scripts/capture_ui.sh /tmp/simpul-ui.png
```

Do not commit screenshots to git.
