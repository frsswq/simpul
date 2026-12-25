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
   Use `shadow_popover()` for all floating overlays (`Export` menu, Font Family and Size popovers, Connector Ports popover, canvas context menus, Command Palette modal, and inline text editor).

## Workspace Shell Regions

Keep the window structure fixed to four regions so the flowchart canvas always gets maximum width:

1. **Two-Row Top Ribbon (`TOOLBAR_HEIGHT` + `FORMAT_BAR_HEIGHT`):**
   - Row 1 (Primary Toolbar): Simpul app icon, icon-only action buttons with hover tooltips (`New`, `Open`, `Save`, `Undo`, `Redo`, `Number Shapes`, `Alignment Guides`, `Compact Grid`, optional `Page Splitting` toggle which defaults to Off), `Outline` right-sidebar toggle (`Ctrl+Shift+O`), `Command Palette` (`Ctrl+K`), and the primary `Export` dropdown (`Visio .vsdx`, `draw.io .drawio`, `PDF .pdf`, `SVG .svg`, `PNG .png`).
   - Row 2 (Figma-Style Format & Layout Ribbon): When text is selected, a searchable installed system Font Family dropdown (with `Mixed` readout), Bold toggle, compact editable Font Size combobox with preset dropdown (`8`-`36` px) that formats selected shapes, connectors, swimlanes, or header `Title` / `Code`, context-aware Horizontal and Vertical Spacing numeric inputs with an explicit scope indicator (`All` for global, `Col N` / `Col N · R#` for a selected shape, or `All` + `Lane` for a selected swimlane), accent highlights when overrides exist, a reliable Reset button (resetting all spacing and custom overrides to defaults in global mode, or resetting the selected column/row back to global in local mode), and contextual selection controls (`Change Shape` 4-icon strip, Shape Number toggle + input, Connector `Yes` / `No` / `None` / `Custom...` (opens the inline label editor) + `Ports` popover + `Reset Routing`, Swimlane `Rename`, or Header `Edit Text`).
   The native window titlebar displays `<Document Name> - Simpul`.
2. **Fixed Slim Left Stencil Rail (`SHAPES_RAIL_WIDTH`):**
   Always displays a compact icon rail with draggable `Process`, `Decision`, `Subprocess`, `Start/End`, `Document`, and `Swimlane` items.
   Clicking `Document` with a selected `Process`, `Decision`, or `Subprocess` attaches and edits its document callout.
3. **Strict Grid Canvas Viewport:**
   Neutral pasteboard, elevated diagram sheet with wrapped header `Title` and `Code` (click to select, click again to edit) (whose font family, size, and bold weight edit from the top ribbon and whose header height grows automatically to fit wrapped lines), an empty top-left `Logo` box by default with a subtle dashed `Add logo` cue on canvas (left-click to upload when empty, or open the logo menu with size controls `-` / `100%` / `+` / `Reset Size`, `Replace Logo Image...`, and `Remove Logo` once a custom logo is added; exports leave the box cleanly blank when empty), directly selectable document shapes on canvas (single-click to select, `Delete`/`Backspace` to remove, double-click/`F2`/`Enter` to edit inline, right-click for `Single`/`Multiple` style or `Delete`), hoverable and draggable column and row gap corridors (double-click to reset to the global gap), optional faint alignment guides, optional draggable vertical dashed print page-break guides (off by default; enabled via toolbar toggle or right-click insert), live spatial drop guides during drags, 2-row Top/Bottom `AutoConnect` menus, right-click context menus (shapes, document shapes, connectors, swimlane headers, header title and code, page breaks, sheet tabs, empty canvas), flow-direction Off-Page Connector pentagon badges in single-page preview, and an optional Pan & Zoom minimap.
   Mouse wheel scrolls vertically, `Shift` + wheel scrolls horizontally, and `Ctrl`/`Cmd` + wheel zooms around the pointer.
   An optional collapsible, resizable right `Outline` sidebar (default 380 px wide, toggled from the top toolbar or `Ctrl+Shift+O`) lists the active sheet's steps from `Start` to `End` in logical execution order with live two-way sync against the canvas (`#`, `Type`, `Activity`, `Role`, `Next`, and `Documents`, plus a bottom `Disconnected` group for unreachable steps).
4. **Visio-Style Bottom Sheet Tab Strip and Status Bar (`PAGE_TAB_HEIGHT` and `STATUS_BAR_HEIGHT`):**
   Multi-sheet tabs (`Sheet 1`, `Sheet 2`, ...) with `+` to add a sheet, click to switch, horizontal drag to reorder (showing a vertical drop marker between tabs, auto-scrolling near the strip edges, and cancelling on `Escape` or release outside the strip), double-click inline tab rename, and right-click menu (`Rename`, `Duplicate`, `Move Left`, `Move Right`, `Delete`).
   Use "sheet" for workbook tabs and "page" only for print pages.
   The active sheet tab always scrolls into view, and a truncated tab name shows in full in its tooltip.
   An empty rename keeps the old name and closes the rename box.
   When page splitting is on, the status bar shows `Print pages` with `All` / `1` / `2` ... preview chips on the left.
   The active chip is the only print-page indicator, so the canvas has no print preview banner.
   The status bar also shows live status messages on the left.
   It shows the Pan & Zoom toggle, the Fit to Window button, the zoom slider (`25%`-`250%`), and the zoom controls with click-to-reset percentage on the right.
   Do not show item counts, sheet counts, or the app version in the status bar.
   The tooltip of the top-left app icon shows the app version.

## Canvas Pointer Cursors

One hit classifier (`apps/desktop/src/editor/pointer/hit.rs`) controls both the mouse-down action and the hover cursor so they always agree.

| Target or interaction | Cursor |
| --- | --- |
| Empty canvas, pasteboard, Pan & Zoom minimap, and area selection | Arrow |
| Unselected or selected shape body, and swimlane header | Open hand (closed hand during slot move or lane reorder) |
| Connection point, connector end handle, connect mode (`C` / `Ctrl+3`), and connector drawing or gluing | Crosshair |
| Selected connector segment midpoint handle (and segment drag) | Vertical resize (horizontal segment) / Horizontal resize (vertical segment) |
| `AutoConnect` arrow, `AutoConnect` mini-menu shape, connector line, document shape, and header logo | Pointing hand |
| Flowchart header title and header code | I-beam (click to select, click again to edit inline) |
| Column gap corridor and print page-break line / `Page N` pill | Horizontal resize (drag to adjust; double-click gap to reset) |
| Row / lane bottom gap corridor | Vertical resize (drag to adjust; double-click gap to reset) |
| Corner row-span handle of a selected `Process` or `Subprocess` | Vertical resize |
| Space held, or pan in progress | Open hand, then closed hand |
| Stencil shape or swimlane dragged over the page | Copy |
| Stencil shape or swimlane dragged outside the page | Not allowed |

## Inline Text Editing

- Double-click and `F2` open the same inline editor with the same focus, so typing replaces the selected text in both cases.
- The editor text sits exactly on the painted canvas text for shapes, document callouts, connector labels, and the header.

## Decisions

- A new Decision shape starts unnumbered by default, and users can turn numbering on from the ribbon when needed.
- A Decision can span rows and lanes like `Process` and `Subprocess`, while `Start` and `End` stay one row.
- draw.io import keeps Yes/No labels whether the file stores them as the connector value or as separate label cells.

## Paste, Duplicate, and Labels

- `Ctrl+V` pastes at the grid cell under the pointer when the pointer is over the canvas, otherwise at the cell nearest the view center.
  The view moves to show the pasted shapes.
- `Ctrl+D` inserts empty columns right after the selection and puts the copy there, in the same lanes and rows.
- Pasted and duplicated numbered shapes get the next free step numbers, so numbers never repeat.
- Connector labels default beside the first connector segment (above horizontal segments and to the right of vertical segments) with no white background so the connector line stays unbroken.
  A tight white backing pill renders automatically only when a label overlaps the connector stroke.
  Users can drag any connector label directly on the canvas to reposition it (round-tripped in `.vsdx` and `.drawio` files) or use `Reset Label Position` in the connector context menu to restore default placement.
- Connector labels wrap at 120 px on the canvas and in SVG and PDF exports, and a wrapped label grows away from its source shape.
  Visio and draw.io files keep the label text unchanged.

## Errors and Dialogs

- Errors appear in a banner at the top of the canvas until the user dismisses them or a new message replaces them.
- File-open errors name the file only (no path or parser terms), for example: `"bad.drawio" can't be opened. It may be damaged, or it is not a Simpul, Visio, or draw.io flowchart.`
- On Linux, confirmation dialogs use an in-window card that wraps its text (`Enter` chooses the first button, `Escape` the last).
  Windows and macOS use their native dialogs.

## Readable Swimlane Names

- At low zoom, the canvas draws vertical swimlane names at no less than 9 px on screen, fitted to the lane header.
  Exports are not affected.

## Header Title and Code

- The first click on the header title or code selects it, so the top ribbon can format it.
- A second click on the selected field, a double-click, `F2`, or `Enter` starts inline editing.
- Right-click on the title or code opens a menu with `Edit Text`.
- The inline editor uses the same box, font, size, weight, alignment, and line height as the painted header text, so the text does not move when editing starts.
  A visible frame around the box shows the editing state.
- The code box grows wider (up to 280 px) so a long document code stays on one line, while the title keeps at least 240 px.

## Selection, Resize, and Connection Points

Each canvas aid has one job and one look, as in Microsoft Visio.

- A selected shape shows a blue outline.
- A single selected `Process` or `Subprocess` also shows four small square handles on its corners.
  Drag a top handle or a bottom handle to change the row span of the shape.
- To move a shape, drag its body.
- Connection points are not visible on a selected shape.
  When the pointer is on a connection point, Simpul shows that one point as a filled dot.
  While you draw or glue a connector, Simpul shows all connection points of the shapes.
- The green swimlane border shows only while you drag a shape, and it marks the drop lane.
- Hover arrows (`AutoConnect`) and corner handles do not show during a drag.

During a drag, the cursor stays locked across the window until button release.
Simpul uses grab/grabbing cursors for canvas panning and move/resize/crosshair cursors for direct manipulation.

## Copy and Audience Rules

Simpul is for non-technical business users.

- Never surface `.json`, `JSON`, schema jargon, or internal element IDs in buttons, titles, dialogs, or status messages.
- Use standard Microsoft Visio terminology across controls and messages: `Process`, `Decision`, `Subprocess`, `Start/End`, `Connector`, `Swimlane`, `Change Shape`, `Number Shapes`, `Fit to Window`, `Pan & Zoom`, `Properties`, `Export`, and `draw.io`.
- Prefer crisp vector icons with hover tooltips over text abbreviations.
- Keep destructive controls calm (neutral ghost icons instead of bright red pills) unless confirming an irreversible action.

## Visual Verification

After any UI layout or styling edit, capture and inspect a deterministic headless Rune screenshot and element tree outside the git repository:

```bash
./scripts/capture_ui.sh --tree /tmp/simpul-tree.json /tmp/simpul-ui.png
```

Do not commit screenshots to git.
