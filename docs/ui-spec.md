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
   Use `shadow_popover()` for all floating overlays (`Export` menu, Font Family and Size popovers, Document Callout popover, Connector Ports popover, canvas context menus, Command Palette modal, and inline text editor).

## Workspace Shell Regions

Keep the window structure fixed to four regions so the flowchart canvas always gets maximum width:

1. **Two-Row Top Ribbon (`TOOLBAR_HEIGHT` + `FORMAT_BAR_HEIGHT`):**
   - Row 1 (Primary Toolbar): Simpul app icon, icon-only action buttons with hover tooltips (`New`, `Open`, `Save`, `Undo`, `Redo`, `Edit Text`, `Delete`, `Number Shapes`, `Alignment Guides`, `Compact Grid`, optional `Page Splitting` toggle which defaults to Off), `Command Palette` (`Ctrl+K`), and the primary `Export` dropdown (`Visio .vsdx`, `draw.io .drawio`, `PDF .pdf`, `SVG .svg`, `PNG .png`).
   - Row 2 (Figma-Style Format & Layout Ribbon): Searchable installed system Font Family dropdown (with `Mixed` readout), Bold toggle, compact editable Font Size combobox with preset dropdown (`8`-`36` px) that formats selected shapes, connectors, swimlanes, or header `Title` / `Code`, context-aware Horizontal and Vertical Spacing numeric inputs (per-column and per-row when a shape or lane is selected, or global otherwise, with local override reset), and contextual selection controls (`Change Shape` 4-icon strip, Shape Number toggle + input, `Document` callout popover with `Single` / `Multiple`, multi-lane span `-` / `N lanes` / `+` stepper, Connector `Yes` / `No` / `None` + `Ports` popover + `Reset Routing`, Swimlane `Rename`, or Header `Edit Text`).
   The native window titlebar displays `<Document Name> - Simpul`.
2. **Fixed Slim Left Stencil Rail (`SHAPES_RAIL_WIDTH`):**
   Always displays a compact icon rail with draggable `Process`, `Decision`, `Subprocess`, `Start/End`, `Document`, and `Swimlane` items.
   Clicking `Document` with a selected `Process`, `Decision`, or `Subprocess` attaches and edits its document callout.
3. **Strict Grid Canvas Viewport:**
   Neutral pasteboard, elevated diagram sheet with wrapped click-to-edit header `Title` and `Code` (whose font family, size, and bold weight edit from the top ribbon and whose header height grows automatically to fit wrapped lines), an empty top-left `Logo` box by default with a subtle dashed `Add logo` cue on canvas (left-click to upload when empty, or open the logo menu with size controls `-` / `100%` / `+` / `Reset Size`, `Replace Logo Image...`, and `Remove Logo` once a custom logo is added; exports leave the box cleanly blank when empty), direct click-to-edit document callout shapes, hoverable and draggable column and row gap corridors (double-click to reset to the global gap), optional faint alignment guides, optional draggable vertical dashed print page-break guides (off by default; enabled via toolbar toggle or right-click insert), live spatial drop guides during drags, 2-row Top/Bottom `AutoConnect` menus, right-click context menus (shapes, document callouts, connectors, swimlane headers, page breaks, sheet tabs, empty canvas), flow-direction Off-Page Connector pentagon badges in single-page preview, and an optional Pan & Zoom minimap.
   Mouse wheel scrolls vertically, `Shift` + wheel scrolls horizontally, and `Ctrl`/`Cmd` + wheel zooms around the pointer.
4. **Visio-Style Bottom Sheet Tab Strip and Status Bar (`PAGE_TAB_HEIGHT` and `STATUS_BAR_HEIGHT`):**
   Multi-sheet tabs (`Page-1`, `Page-2`, ...) with `+` to add a sheet, double-click inline tab rename, and right-click menu (`Rename`, `Duplicate`, `Move Left`, `Move Right`, `Delete`), plus compact `All` / `p.1` / `p.2` print-page preview chips when page splitting is enabled.
   The status bar below shows tabular sheet/page and item counts on the left, live status messages in the center, and Pan & Zoom toggle, Fit to Window button, interactive zoom slider (`25%`-`250%`), zoom controls with click-to-reset percentage, and the app version badge on the right.

## Canvas Pointer Cursors

One hit classifier (`apps/desktop/src/editor/pointer/hit.rs`) controls both the mouse-down action and the hover cursor so they always agree.

| Target or interaction | Cursor |
| --- | --- |
| Empty canvas, pasteboard, Pan & Zoom minimap, and area selection | Arrow |
| Unselected or selected shape body, and swimlane header | Open hand (closed hand during slot move or lane reorder) |
| Connection point, connector end handle, connect mode (`C` / `Ctrl+3`), and connector drawing or gluing | Crosshair |
| Selected connector segment midpoint handle (and segment drag) | Vertical resize (horizontal segment) / Horizontal resize (vertical segment) |
| `AutoConnect` arrow, `AutoConnect` mini-menu shape, connector line, and header logo | Pointing hand |
| Flowchart header title, header code, and document callout shape | I-beam (click to edit inline) |
| Column gap corridor and print page-break line / `Page N` pill | Horizontal resize (drag to adjust; double-click gap to reset) |
| Row / lane bottom gap corridor | Vertical resize (drag to adjust; double-click gap to reset) |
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
