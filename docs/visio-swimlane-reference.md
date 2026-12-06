# Microsoft Visio Swimlane Reference and Simpul Gap Audit

This document records verified UI behavior and geometry from Microsoft Visio Professional (`16.0`, `CFF_HORIZONTAL_U.VSTX`).
We captured these behaviors directly from the installed desktop application using automated pointer actions, window screenshots, and Visio COM state diffs.
Use this document as the production reference for upgrading `simpul` swimlane interactions and canvas UI.

## 1. Visio Swimlane Structure and Geometry Defaults

Visio models a horizontal Cross-Functional Flowchart as a nested container hierarchy.
The root `CFF Container` owns a `Swimlane List` (`List`) and a `Phase List` (`List`).
Each `Swimlane` is a `Container` member of `Swimlane List` with zero gap between adjacent lanes (`User.msvSDListSpacing = 0 in`).

| Parameter | Visio Value (`CFF_HORIZONTAL_U.VSTX`) | Approximate 96 DPI Pixels |
| --- | --- | --- |
| Page size (Letter Landscape) | `11.0 x 8.5 in` (`AutoSize = True`) | `1056 x 816 px` |
| CFF Title bar height | `0.50 in` | `48 px` |
| Swimlane default height | `1.25 in` | `120 px` |
| Swimlane header width | `0.50 in` | `48 px` |
| Swimlane inner margin (`User.visMargins`) | `0.25 in` | `24 px` |
| Spacing between swimlanes | `0.00 in` | `0 px` |
| `Process` / `Decision` default size | `1.00 x 0.75 in` | `96 x 72 px` |
| `Start/End` default size | `1.00 x 0.375 in` | `96 x 36 px` |
| Connector routing (`RouteStyle`) | `6` (right-angle flowchart) | Orthogonal |
| Line crossings (`LineJumpCode` / `Style`) | `1` / `0` | Arc jump hops |

## 2. Verified Visio Interactions and Visual Affordances

### 2.1 Swimlane Selection, Editing, Resizing, Reordering, and Deletion

- Clicking a swimlane header selects the full swimlane and draws a bold grey border (`~2.5 px`) around the entire lane.
- Clicking empty space inside a swimlane body does not select the swimlane, so marquee selection and deselection remain unobstructed.
- Double-clicking a vertical swimlane header opens a horizontal white inline text box centered over the header with existing text selected.
- Committing the inline edit restores the rotated vertical header text cleanly.
- Right-clicking a swimlane header opens a context menu (`Edit Text`, `Cut`, `Copy`, `Paste`, `Container`, `Format Shape`) and a floating formatting mini-toolbar.
- Reordering a swimlane in `Swimlane List` moves every member shape inside that lane by the same vertical offset and shifts displaced lanes cleanly without changing their heights.
- Deleting a swimlane removes the lane, shifts lower swimlanes and their shapes upward to close the gap, shrinks the outer container height, and restores the full diagram on `Ctrl+Z`.

### 2.2 Container-Membership Highlight and Dragging Shapes Across Lanes

- Selecting any shape inside a swimlane highlights its owning swimlane with a crisp green outer border (`~2 px`).
- `CFF Container` and `Swimlane List` suppress hover highlights (`msvSDContainerNoHighlight = TRUE`), while individual `Swimlane` containers show highlights (`msvSDContainerNoHighlight = FALSE`).
- While a user drags a shape from one swimlane into another, the target swimlane immediately switches to the green border before mouse release.
- During the drag, Visio shows a translucent blue-outlined ghost preview and projects live blue dashed edge and center ticks onto the top and left rulers.
- On drop, Visio transfers the shape and its internal connectors to the target swimlane's member list.

### 2.3 Dynamic Glue and Connector Behavior

- Standard connectors glue dynamically to shapes (`PinX`/`PinY`) rather than staying locked to one static side.
- When a connected shape moves from one side of its neighbor to another (for example, moving `Process` from right of `Start` down into `Function 2` below `Start`), Visio automatically switches the attachment sides (`Right -> Left` becomes `Bottom -> Top`, and `Bottom -> Top` becomes `Right -> Top`) to keep routes short and untangled.
- Selecting a connector highlights glued endpoints with green circles containing a center dot, shows small blue midpoint dots on straight segments for bend dragging, and displays a yellow circular handle on the connector label.
- Right-clicking a connector opens a context menu with `Edit Text`, connector style toggles (`Right-Angle`, `Straight`, `Curved`), and `Reset Connector`.

### 2.4 AutoConnect Hover Arrows

- Hovering a shape shows pale blue directional triangles only on sides that are available for new connections (updating immediately when connectors attach or switch sides).
- Hovering directly over a triangle turns it solid dark blue.
- Selection handles (8 white circles with grey strokes) stay cleanly separated from hover triangles.

## 3. Simpul Parity Status Against Visio Reference

Simpul uses a strict swimlane-column grid, so manual lane-height divider dragging and pixel ruler ticks are intentionally replaced by automatic lane-height sizing and spatial grid drop guides.

| Priority | Capability | Status | Current Simpul Behavior | Code Locations |
| --- | --- | --- | --- | --- |
| P0 | Direct canvas swimlane interaction | Implemented | Click a lane header to select the lane, double-click for horizontal inline rename, drag the header to reorder, and press `Delete` to remove it. Lane height adjusts automatically to fit tracks. | `apps/desktop/src/editor/pointer/`, `apps/desktop/src/editor/state.rs`, `apps/desktop/src/editor/inspector.rs` |
| P0 | Owning and target swimlane highlight | Implemented | Paints an owning-lane highlight border for selected steps and switches live to the target swimlane while dragging a shape or stencil item across lanes. | `apps/desktop/src/paint/frame.rs`, `apps/desktop/src/paint/mod.rs`, `apps/desktop/src/editor/pointer/` |
| P0 | Dynamic connector port switching | Implemented | Connectors default to automatic orthogonal port selection (`side: None`) and re-evaluate sides automatically when endpoints move, with optional per-end side overrides in `Properties`. | `crates/flow-core/src/model.rs`, `crates/flow-core/src/edits/ports.rs`, `crates/flow-core/src/route.rs` |
| P1 | Draggable `Swimlane` in `Shapes` stencil | Implemented | The collapsible left `Shapes` rail and expanded stencil pane include a draggable `Swimlane` item with a live insertion indicator between or after lanes. | `apps/desktop/src/editor/panels/mod.rs`, `crates/flow-core/src/edits/lanes.rs` |
| P1 | Canvas context menus (right-click) | Open | Right-click is ignored (`if event.button != MouseButton::Left { return; }`). No context popovers exist yet for swimlane headers, shapes, connectors, or empty canvas. | `apps/desktop/src/editor/pointer/mod.rs`, `apps/desktop/src/editor/mod.rs` |
| P1 | Connector inline label editing | Implemented | Double-clicking a connector (or pressing `F2` / `Enter` with a connector selected) opens inline label editing directly on the canvas. | `apps/desktop/src/editor/pointer/mod.rs`, `apps/desktop/src/editor/actions.rs`, `apps/desktop/src/editor/state.rs` |
| P2 | Live drag feedback (guides and lane sizing) | Implemented (strict grid) | Shows toggleable alignment guides and live spatial drop guides during drags (column insertion bars, same-lane row insertion bars, and swap indicators), with automatic lane sizing. | `apps/desktop/src/paint/rulers.rs`, `apps/desktop/src/paint/mod.rs`, `apps/desktop/src/editor/pointer/drag.rs` |
| P2 | Smart AutoConnect arrow filtering and edge behavior | Implemented | Filters out occupied sides (`is_side_occupied`) and provides 2-row Top/Bottom `AutoConnect` menus for adjacent-lane or same-lane chaining even at outer lanes. | `apps/desktop/src/canvas_geom.rs`, `apps/desktop/src/paint/shapes.rs`, `crates/flow-core/src/edits/grid.rs` |

## 4. Remaining Parity Work

1. **Canvas Right-Click Context Menus (`P1`)**: Add native GPUI context popovers for swimlane headers (`Edit Text`, `Insert Swimlane Above/Below`, `Delete`), shapes (`Edit Text`, `Change Shape`, `Delete`), connectors (`Edit Text`, `Reset Sides`, `Delete`), and empty canvas.
