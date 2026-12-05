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

## 3. Simpul Gap Audit Against Visio Reference

| Priority | Capability | Visio Reference Behavior | Current Simpul Behavior | Code Locations |
| --- | --- | --- | --- | --- |
| P0 | Direct canvas swimlane interaction | Click header to select lane, double-click header for horizontal inline rename, drag divider to resize height, drag header to reorder, press `Delete` to remove lane. | Swimlanes are not hit-tested on the canvas at all; renaming, reordering, and deleting exist only in the collapsed `Properties` sidebar, and manual lane height resize has no UI. | `apps/desktop/src/editor/pointer.rs`, `apps/desktop/src/editor/state.rs`, `apps/desktop/src/editor/inspector.rs` |
| P0 | Owning and target swimlane highlight | Green border on the selected shape's owning swimlane, switching live to the target swimlane while dragging a shape or stencil item across lanes. | No swimlane selection border, no owning-lane highlight, and no drag-over target-lane highlight. | `apps/desktop/src/paint/mod.rs`, `apps/desktop/src/editor/pointer.rs` |
| P0 | Dynamic connector port switching | Moving a shape across lanes or around a neighbor automatically selects the cleanest orthogonal attachment sides unless explicitly pinned. | Connectors store fixed `from.side` and `to.side` values and stay glued to stale sides, causing wrap-around loops after moving shapes. | `crates/flow-core/src/model.rs`, `crates/flow-core/src/edits.rs`, `crates/flow-core/src/route.rs` |
| P1 | Draggable `Swimlane` in `Shapes` stencil | Left `Shapes` pane includes a `Cross-Functional Flowchart Shapes` section with draggable `Swimlane` insertion directly between or after lanes. | Left `Shapes` pane shows only 4 flowchart shapes; inserting a lane requires the ribbon or sidebar button and always appends to the bottom. | `apps/desktop/src/editor/panels.rs`, `crates/flow-core/src/edits.rs` |
| P1 | Canvas context menus (right-click) | Right-clicking a swimlane header, shape, or connector opens a focused action menu (`Edit Text`, `Insert Swimlane Above/Below`, `Delete`, `Change Shape`, `Reset Connector`). | Right-click is ignored (`if event.button != MouseButton::Left { return; }`). | `apps/desktop/src/editor/pointer.rs`, `apps/desktop/src/editor/mod.rs` |
| P1 | Connector inline label editing | Double-clicking a connector opens inline text editing directly on the canvas so users can type `Yes`/`No` without opening the sidebar. | Double-clicking a connector does nothing; connector labels require opening `Properties`. | `apps/desktop/src/editor/pointer.rs`, `apps/desktop/src/editor/state.rs` |
| P2 | Live drag feedback (alignment guides, ruler ticks, live lane growth) | Dragging shows live alignment snap guides, blue ruler ticks, and predictable lane bounds. | No alignment guides, no ruler drag ticks, and lane expansion happens only on mouse-up instead of previewing smoothly during drag. | `apps/desktop/src/paint/rulers.rs`, `apps/desktop/src/paint/mod.rs`, `apps/desktop/src/editor/pointer.rs` |
| P2 | Smart AutoConnect arrow filtering and edge behavior | AutoConnect arrows reflect occupied sides and remain usable at diagram edges. | Shows all 4 arrows even on occupied sides; clicking `Top`/`Bottom` on an outer lane silently does nothing instead of placing or expanding cleanly. | `apps/desktop/src/paint/shapes.rs`, `crates/flow-core/src/edits.rs` |

## 4. Recommended Implementation Order

1. **Direct Swimlane Manipulation (`P0`)**: Add swimlane hit-testing (header, divider border, and lane body), lane selection state, horizontal inline lane-header editing, divider drag-to-resize (pushing lower lanes and steps), header drag-to-reorder with insertion indicator, and `Delete` support (updating `specs/EditorStateMachine.tla`).
2. **Swimlane Visual Feedback and Stencil Insertion (`P0`/`P1`)**: Paint the owning/target swimlane highlight border during selection and drag, show live lane expansion during drag, and add a draggable `Swimlane` item to the `Shapes` pane with an insertion bar preview.
3. **Dynamic Connector Port Selection and Inline Label Editing (`P0`/`P1`)**: Re-evaluate unpinned connector sides automatically when endpoints move across lanes or relative quadrants, and allow double-clicking a connector to edit its label inline.
4. **Right-Click Context Menus and Alignment Guides (`P1`/`P2`)**: Add native GPUI context popovers for swimlane headers, shapes, connectors, and empty canvas, plus smart alignment guides, ruler ticks, and occupied-side AutoConnect filtering.
