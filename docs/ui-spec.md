# Simpul Desktop UI Specification (`flow-app`)

This document defines the visual system, component catalog, and copy rules for the GPUI desktop editor.
Follow these rules for every UI change in `crates/flow-app`.

## Design Baseline

The desktop shell follows the Microsoft Visio Professional (Office Fluent light) workspace layout.
Maximize diagram canvas area and keep chrome calm, crisp, and predictable.

## Semantic Tokens (`crates/flow-app/src/theme.rs`)

Do not add raw hex color literals or duplicate layout constants inside editor chrome modules.
Import semantic tokens and shared primitives from `crate::theme`:

| Token | Role |
| --- | --- |
| `ACCENT`, `ACCENT_HOVER`, `ACCENT_BORDER`, `ACCENT_SOFT` | Primary action button, active tab underline, and active tool selection. |
| `BRAND_NAVY` | vector brand mark in the header and flowchart template. |
| `CHROME_BG`, `PANE_BG`, `CARD_BG` | Ribbon strip, side panes, and elevated command card surfaces. |
| `PASTEBOARD_BG`, `PAGE_BORDER`, `GRID_MAJOR`, `GRID_MINOR` | Neutral canvas pasteboard, elevated diagram sheet edge, and page-clipped gridlines. |
| `BORDER_SUBTLE`, `BORDER_STRONG` | Internal separators and structural pane borders. |
| `TEXT_PRIMARY`, `TEXT_MUTED`, `TEXT_DISABLED` | Three-step text hierarchy for commands, group captions, and disabled actions. |
| `HOVER_BG`, `DANGER`, `SLIDER_TRACK`, `RULER_BG`, `RULER_TICK` | Interactive hover states, error text, zoom track, and inch rulers. |

## Workspace Shell Catalog

Keep the window structure fixed to six clear regions:

1. **Quick-Access Header (`QAT_HEIGHT` = 34 px):** vector brand mark, Quick Access icon buttons (`Save`, `Undo`, `Redo`), document name without file extension, `Properties` pane toggle, and primary `Export .vsdx` action.
2. **Tabbed Ribbon (`TAB_BAR_HEIGHT` = 28 px, `RIBBON_CARD_HEIGHT` = 74 px):** `Home`, `Insert`, `Design`, and `View` tabs over a rounded command card with thin vertical dividers and bottom group captions.
3. **Collapsible `Shapes` Stencil Pane (`SHAPES_PANE_WIDTH` = 212 px / `SHAPES_RAIL_WIDTH` = 34 px):** Visio-blue `Shapes` header, collapse chevron, `Basic Flowchart Shapes` section header, and compact draggable stencil rows.
4. **Canvas Viewport:** Neutral pasteboard, drop-shadowed white diagram sheet with optional inch/quarter-inch gridlines, optional top/left inch rulers (`RULER_THICKNESS` = 20 px), and floating Pan & Zoom minimap when enabled.
5. **Collapsible `Properties` Task Pane (`PROPERTIES_PANE_WIDTH` = 272 px):** Collapsed by default so the diagram opens at maximum width.
   Opens from the header `Properties` toggle or the `View` tab to edit the selected shape or connector, document metadata, and swimlanes.
6. **Bottom Page Strip and Status Bar (`PAGE_TAB_HEIGHT` = 26 px, `STATUS_BAR_HEIGHT` = 24 px):** Active `Flowchart` page tab, status notifications, page and item counts, Pan & Zoom toggle, Fit Page button, and zoom slider with click-to-reset percentage.

## Copy and Audience Rules

The desktop app is for non-technical business users.

- Never surface `.json`, `JSON`, schema jargon, or internal element IDs in buttons, titles, dialogs, or status messages.
- Use plain Office terms such as `New`, `Open`, `Save`, `Properties`, `Swimlanes`, `Export .vsdx`, and `draw.io`.
- Keep button labels to 1-2 short words and avoid multi-line instructional paragraphs inside tool panes.
- Keep destructive controls calm (neutral ghost icons instead of bright red pills) unless confirming an irreversible action.

## Visual Verification

After any UI layout or styling edit, capture and inspect a live headless screenshot outside the git repository:

```bash
./scripts/capture_ui.sh /tmp/simpul-ui.png
```

Do not commit screenshots to git.
