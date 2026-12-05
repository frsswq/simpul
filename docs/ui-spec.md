# Simpul Desktop UI Specification (`simpul-desktop`)

This document defines the design token system, typography rhythm, geometry scales, and UI contract for Simpul.
The token architecture adapts the `shadcn/ui` theming and `typeset` conventions to a Microsoft Visio Professional desktop shell in GPUI.
Keep every color, radius, spacing step, font feature, control height, and shadow tier in `apps/desktop/src/theme.rs`.

## Design Baseline

Simpul combines the familiar Microsoft Visio (Office Fluent light) desktop workspace with `shadcn/ui` token discipline.
Maximize diagram canvas area and keep chrome calm, crisp, and predictable.

## 1. Paired Semantic Color Tokens (`apps/desktop/src/theme.rs`)

Follow the `shadcn/ui` surface-and-foreground pairing rule: every surface token has a matching foreground token for text and icons that sit on that surface.
Do not write raw hex literals inside editor chrome modules.

| Surface Token | Foreground / Companion | Role |
| --- | --- | --- |
| `BACKGROUND` (`#F3F2F1`) | `FOREGROUND` (`#1F1E1D`) | Window chrome shell, ribbon strip, and bottom bars. |
| `CARD` (`#FFFFFF`) | `CARD_FOREGROUND` (`#1F1E1D`) | Floating ribbon command card, active page tab, and inline editor. |
| `SIDEBAR` (`#FAFAFA`) | `SIDEBAR_FOREGROUND`, `SIDEBAR_HEADER`, `SIDEBAR_BORDER` | Collapsible `Shapes` and `Properties` task panes. |
| `PRIMARY` (`#2B579A`) | `PRIMARY_FOREGROUND` (`#FFFFFF`), `PRIMARY_HOVER` (`#22467E`) | Primary action (`Export .vsdx`), active tab underline, and pane titles. |
| `ACCENT` (`#E6F0FA`) | `ACCENT_FOREGROUND` (`#1D427A`), `ACCENT_BORDER` (`#9BC3E8`) | Selected tool, active stencil item, and active toggle buttons. |
| `MUTED` (`#F3F2F1`) | `MUTED_FOREGROUND` (`#605E5C`), `DISABLED_FOREGROUND` (`#A19F9D`) | Subdued surfaces, group captions, field labels, and disabled commands. |
| `HOVER` (`#EBE9E7`) | `FOREGROUND` | Neutral hover wash on ghost buttons and list items. |
| `BORDER` (`#D2D0CE`) | `BORDER_SUBTLE` (`#E4E2E0`), `INPUT_BORDER` (`#C8C6C4`), `RING` (`#2B579A`) | Structural dividers, internal hairlines, input frames, and focus rings. |
| `DESTRUCTIVE` (`#C42B1C`) | `CARD` | Error notices and validation feedback. |
| `BRAND_NAVY` (`#1D3863`) | - | vector brand mark in the flowchart document template. |
| `PASTEBOARD` (`#E6E6E6`) | `PAGE_BORDER`, `GRID_MAJOR`, `GRID_MINOR`, `RULER_BG`, `RULER_TICK` | Canvas pasteboard, elevated diagram sheet, page gridlines, and inch rulers. |

## 2. Single-Root Derived Radius Scale

Define one base corner radius (`RADIUS_BASE = 6.0` px) and derive all other corner radii from it:

| Token | Formula | Value | Used By |
| --- | --- | --- | --- |
| `RADIUS_NONE` | `0` | `0 px` | Diagram page sheet, ruler corner. |
| `RADIUS_XS` | `RADIUS_BASE * 0.5` | `3 px` | Small ribbon buttons, stencil rows, status icons, shape-kind chips. |
| `RADIUS_SM` | `RADIUS_BASE * 0.67` | `4 px` | Quick-access buttons, header pills, large ribbon buttons, inline editor. |
| `RADIUS_MD` | `RADIUS_BASE` | `6 px` | Floating ribbon command card, overlays. |
| `RADIUS_LG` | `RADIUS_BASE * 1.33` | `8 px` | Dialogs and larger floating containers. |

## 3. Spacing Rhythm Ladder (4 px Grid)

Use only named spacing tokens from `crate::theme` for flex gaps and padding:

| Token | Value | Typical Use |
| --- | --- | --- |
| `SPACE_0_5` | `2 px` | Stacked 2-row ribbon buttons, stencil item list gap. |
| `SPACE_1` | `4 px` | Tight sibling gaps (QAT icons, tabs, chip rows, divider margin). |
| `SPACE_1_5` | `6 px` | Icon-to-label gap, compact button horizontal padding, ribbon group padding. |
| `SPACE_2` | `8 px` | Ribbon card outer gutter, field stack gap, footer padding. |
| `SPACE_2_5` | `10 px` | Standard header button padding, stencil row horizontal padding. |
| `SPACE_3` | `12 px` | Pane header horizontal inset, inspector padding, section bottom padding. |
| `SPACE_3_5` | `14 px` | Major vertical rhythm between inspector sections and status items. |

## 4. Typeset Typography, Line Height, and OpenType Kerning

Bundle `Inter` v4.1 (SIL OFL 1.1: Regular, Medium, SemiBold, and Bold static TTFs under `apps/desktop/assets/fonts/`) and register it as `UI_FONT_FAMILY` at startup so chrome typography stays identical across Linux, Windows, and macOS.
Keep flowchart diagram template fonts (`Georgia`, `Calibri`, `Arial Narrow` in `crates/flow-core/src/style.rs`) separate from app chrome.
Model typography through named `TypeStyle` tokens (`size`, `line_height`, `weight`, `color`, `tabular_nums`) rendered with `theme::typeset(...)`.
Enable OpenType kerning and standard ligatures (`kern = 1`, `liga = 1`) on the root chrome container via `font_features_ui()`.
Enable OpenType kerning and tabular lining numerals (`kern = 1`, `tnum = 1`) via `font_features_tabular()` on every numeric indicator (zoom percentage, page and item counts, and inch ruler ticks) so numbers align cleanly and never jitter.

| Token | Size / Leading | Weight | OpenType | Role |
| --- | --- | --- | --- | --- |
| `TYPE_PANE_TITLE` | `15 px / 20 px` | Semibold | `kern, liga` | `Shapes` and `Properties` task pane titles. |
| `TYPE_DOC_TITLE` | `12 px / 16 px` | Medium | `kern, liga` | Header document title (`<Title> - Simpul`). |
| `TYPE_SECTION` | `11.5 px / 16 px` | Semibold | `kern, liga` | Stencil banner and inspector section headings. |
| `TYPE_CONTROL` | `12 px / 16 px` | Normal / Medium | `kern, liga` | Ribbon tabs, stencil items, header buttons. |
| `TYPE_RIBBON_ITEM` | `11 px / 14 px` | Normal | `kern, liga` | Ribbon command labels, page tab, status text. |
| `TYPE_LABEL` | `11 px / 15 px` | Normal | `kern, liga` | Inspector field labels. |
| `TYPE_CAPTION` | `10 px / 13 px` | Normal | `kern, liga` | Ribbon group captions and pane footers. |
| `TYPE_NUMERIC` | `11 px / 14 px` | Normal | `kern, tnum` | Zoom percentage, page number, and counts. |
| `TYPE_RULER_SIZE` | `9 px / 11 px` | Normal | `kern, tnum` | Inch ruler numerals. |

## 5. Control Heights, Icon Scale, and Elevation

Keep interactive controls aligned to a compact desktop height scale (`CTRL_XS` = 20 px, `CTRL_RIBBON_SM` = 22 px, `CTRL_SM` = 24 px, `CTRL_MD` = 34 px, `CTRL_RIBBON_LG` = 48 px) and a closed icon scale (`ICON_SM` = 13 px, `ICON_MD` = 14 px, `ICON_LG` = 18 px, `ICON_APP` = 22 px, `ICON_STENCIL` = 22 px).

Use two elevation tiers for chrome surfaces:
- `shadow_ribbon_card()`: subtle 2-layer elevation lifting the white ribbon command card off `BACKGROUND`.
- `shadow_popover()`: soft drop shadow on floating overlays such as the inline text editor.

## 6. Workspace Shell Regions

Keep the window structure fixed to six clear regions:

1. **Quick-Access Header (`QAT_HEIGHT` = 36 px):** Simpul app icon (`apps/desktop/assets/icons/simpul-64.png`, rendered at `ICON_APP` = 22 px), Quick Access icon buttons (`Save`, `Undo`, `Redo`), document name without file extension, `Properties` pane toggle, and primary `Export .vsdx` action.
2. **Tabbed Ribbon (`TAB_BAR_HEIGHT` = 28 px, `RIBBON_CARD_HEIGHT` = 76 px):** `Home`, `Design`, and `View` tabs over an elevated rounded command card with `ribbon_divider()` separators and `TYPE_CAPTION` group labels.
   Undo and Redo stay in the Quick-Access Header instead of repeating inside the `Home` tab.
3. **Collapsible `Shapes` Stencil Pane (`SHAPES_RAIL_WIDTH` = 48 px default / `SHAPES_PANE_WIDTH` = 216 px expanded):** Opens collapsed by default as a slim Visio-style icon rail with an expand chevron and directly draggable icons for the four flowchart shapes (`Process`, `Decision`, `Subprocess`, `Start/End`) plus `Swimlane`, and expands to a labeled 2-column stencil grid when needed.
4. **Canvas Viewport:** Neutral pasteboard, drop-shadowed white diagram sheet with optional inch/quarter-inch gridlines, optional top/left inch rulers (`RULER_THICKNESS` = 20 px), and floating Pan & Zoom minimap when enabled.
5. **Collapsible `Properties` Task Pane (`PROPERTIES_PANE_WIDTH` = 276 px):** Collapsed by default so the diagram opens at maximum width, using icon-first controls (`Change Shape` 4-icon strip, header icon actions for `Reset Position` / `Reset Connector` / `Delete Shape`, and icon buttons for Swimlane reorder/delete/insert) with hover tooltips.
6. **Bottom Page Strip and Status Bar (`PAGE_TAB_HEIGHT` = 26 px, `STATUS_BAR_HEIGHT` = 24 px):** Active `Flowchart` page tab, status notifications, tabular page and swimlane/shape/connector counts, Pan & Zoom toggle, Fit to Window button, and icon zoom controls with click-to-reset percentage.

### Canvas Pointer Cursors

The canvas cursor shows the action that a press starts at the pointer position.
One hit classifier (`apps/desktop/src/editor/pointer/hit.rs`) controls the mouse-down action and the cursor.
Thus, the cursor and the click result always agree.

| Target or interaction | Cursor |
| --- | --- |
| Empty page, pasteboard, Pan & Zoom minimap, and area selection | Arrow |
| Unselected or selected shape body, and swimlane header | Open hand (closed hand during the move) |
| Shape selection handle | Directional resize arrow for that handle |
| Swimlane bottom divider | Row resize |
| Connector middle segment grip | Left-right arrow on a vertical segment, up-down arrow on a horizontal segment |
| Connection point, connector end handle, and connector drawing or gluing | Crosshair |
| `AutoConnect` arrow, `AutoConnect` mini-menu shape, and connector line | Pointing hand |
| Space held, or pan in progress | Open hand, then closed hand |
| Stencil shape or swimlane dragged over the page | Copy |
| Stencil shape or swimlane dragged outside the page | Not allowed |

During a drag, the cursor stays the same in all of the window until you release the button.
Visio and draw.io use a four-headed move cursor on shapes.
GPUI does not have this cursor, so Simpul uses the open and closed hand.
On Windows, GPUI shows the open hand, closed hand, and copy cursors as the standard arrow.

## 7. Copy and Audience Rules

Simpul is for non-technical business users.

- Never surface `.json`, `JSON`, schema jargon, or internal element IDs in buttons, titles, dialogs, or status messages.
- Use standard Microsoft Visio terminology across all controls and messages: `Process`, `Decision`, `Subprocess`, `Start/End`, `Connector`, `Swimlane`, `Change Shape`, `Number Shapes`, `Fit to Window`, `Pan & Zoom`, `Properties`, `Export .vsdx`, and `draw.io`.
- Prioritize crisp vector icons with hover tooltips over text abbreviations (never use text abbreviations such as `Up` or `Dn`, or text-only shape pickers).
- Keep destructive controls calm (neutral ghost icons instead of bright red pills) unless confirming an irreversible action.

## 8. Visual Verification

After any UI layout or styling edit, capture and inspect a live headless screenshot outside the git repository:

```bash
./scripts/capture_ui.sh /tmp/simpul-ui.png
```

Do not commit screenshots to git.
