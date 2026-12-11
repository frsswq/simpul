<p align="left">
  <img src="apps/desktop/assets/icons/simpul.svg" width="56" height="56" alt="Simpul app icon" />
</p>

# Simpul

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Simpul is a native desktop swimlane flowchart editor written in Rust with GPUI (`gpui-pre`, `gpui-pre-platform`, and `gpui-component`).
It provides Visio-style direct manipulation and exports to `.vsdx`, `.drawio`, `.pdf`, `.svg`, and `.png` with matching layout and styles.

## Architecture

The Cargo workspace contains three crates:

- `crates/flow-core`: Pure Rust domain crate with zero UI dependencies.
  It defines the flowchart and multi-sheet workbook data model (`Workbook`, `Sheet`, `Flow`, `Lane`, `Step`, `StepKind`, `Line`, `End`, `Side`, `Point`, `Rect`, `Template`, `FlowLogo`), layout frame calculations, per-column and per-row spacing overrides, orthogonal connector routing, line crossing jump arcs (`hops`), flow-order auto-numbering, undo/redo history, multi-page `.drawio` XML import/export, vector `.svg` / `.png` / multi-page `.pdf` rendering, and multi-page `.vsdx` Visio archive import/export with an embedded clean `starter.vsdx` template.
- `crates/simpul-kernel`: Zero-dependency shell kernel crate providing explicit state-machine fencing tokens (`Seq`, `Token`), stack-inline effect lists (`Effects`), typed per-window `StateSlots`, and `CommandRegistry`.
- `apps/desktop` (`simpul-desktop`, binary `simpul`): Native desktop GUI built on GPUI and `gpui-component`, structured as a shared library (`src/lib.rs`) with a thin native entrypoint (`src/main.rs`).
  It renders the two-row top ribbon, slim left stencil rail, custom `canvas()` viewport with explicit world-to-screen camera, Visio-style bottom sheet tabs, and status bar.

### Rendering and Core Details

- Every step lives at a unique discrete grid slot `(lane, track, col)` with canonical shape sizes (`120x80` for `Process`, `Decision`, `Subprocess`; `80x30` for `Start` and `End`).
- Deterministic layout projection (`layout_flow`) computes all column positions, automatic swimlane heights, document callouts (single or stacked multi-document), and obstacle-avoiding orthogonal connector paths.
- Connectors are always glued to two valid distinct steps, pick clean orthogonal ports automatically with optional per-end side overrides, and render 8 px semicircular crossing jump arcs (`arc_to`).
- External freeform `.drawio` and `.vsdx` files automatically quantize onto the strict swimlane-column grid on load.
- Shapes (`Process`, `Decision`, `Subprocess`, `Start`, `End`, and `Document` overlays) are drawn with GPUI `PathBuilder`.
- Dashed grey lane dividers use `PathBuilder::dash_array`.
- Bottom-to-top vertical lane headers render through `Window::paint_svg` with `TransformationMatrix::rotate`.
- Ribbon numeric edits coalesce within a 1.2 second window into single undo steps.
- Both `.drawio` and `.vsdx` exporters parse and generate XML structurally with `quick-xml`.
- Editor interaction, `AutoConnect` hover timers, and async file open use explicit finite state machines (`EditorMode`, `HoverState`, `OpenFileState`, and `SaveFileState`) in `apps/desktop/src/editor/state/`.
- `docs/statechart.md` shows each state machine as a Mermaid diagram and a transition table.
  The `simpul-statechart` tool (`tools/statechart`) makes it from the source code, and `./scripts/guardrails.sh` fails when it is stale.
  Run `cargo run -p simpul-statechart` to update it, or enable the pre-commit hook with `git config core.hooksPath .githooks`.
- Formal safety invariants (`UniqueOccupiedSlot`, `ValidStepLanes`, `ValidLineEndpoints`, `SelectionExistsInFlow`, `ModeTargetExistsInFlow`, and more) are checked with `everystate` over bounded TLA+ models in `specs/` (see `specs/README.md` and `AGENTS.md`).

## Prerequisites

### Rust Toolchain

Install a current stable Rust toolchain that supports Rust 2024 edition (`rustc 1.85` or newer).

### Linux System Libraries (Ubuntu / Debian)

Install the native development packages required by GPUI on Linux:

```bash
sudo apt-get update
sudo apt-get install -y \
  pkg-config \
  libfontconfig1-dev \
  libfreetype-dev \
  libxkbcommon-dev \
  libxkbcommon-x11-dev \
  libxcb1-dev \
  libwayland-dev \
  libvulkan-dev
```

## Build, Run, and Verify

Run the desktop editor:

```bash
cargo run -p simpul-desktop --bin simpul
```

Or use the fast local iteration alias (skips debug symbols and maximizes parallel codegen):

```bash
cargo dev-fast
```

Export and validate the built-in non-confidential sample flowchart to `.drawio`, `.vsdx`, `.png`, and `.pdf`:

```bash
cargo run -p flow-core --example export_sample -- ./out
```

Run the full verification suite (static guardrails, `everystate` formal checks, `cargo fmt --check`, `cargo clippy`, and live `flow-core` export, artifact, routing, hops, and layout checks):

```bash
./scripts/guardrails.sh
```

Run the same verification suite plus Microsoft Visio COM checks on Windows/WSL (and optionally export rendered Visio PNG images):

```bash
./scripts/guardrails.sh --visio --visio-out ./out/visio
```

This repository follows a no-test policy (see `AGENTS.md`).
Correctness is checked through `everystate` formal models in `specs/`, debug-mode runtime invariant assertions, strict compiler and clippy lints, static guardrails in `scripts/guardrails.sh`, live CLI export and core verification (`verify_core`), and real desktop and Visio COM verification.

## Keyboard Shortcuts and Controls

| Action | Shortcut / Gesture |
| --- | --- |
| New SOP flowchart | `Ctrl+N` / `Cmd+N` |
| Open flowchart (`.vsdx` or `.drawio`) | `Ctrl+O` / `Cmd+O` |
| Save flowchart (defaults to `.vsdx`) | `Ctrl+S` / `Cmd+S` |
| Save flowchart as a new file | `Ctrl+Shift+S` / `Cmd+Shift+S` |
| Open Command Palette | `Ctrl+K` / `Cmd+K` or `Ctrl+Shift+P` / `Cmd+Shift+P` |
| Toggle Outline sidebar | `Ctrl+Shift+O` / `Cmd+Shift+O` (or top toolbar `Outline` button) |
| Undo | `Ctrl+Z` / `Cmd+Z` |
| Redo | `Ctrl+Y` / `Ctrl+Shift+Z` / `Cmd+Shift+Z` |
| Select all shapes and connectors | `Ctrl+A` / `Cmd+A` |
| Copy / Cut / Paste / Duplicate shapes | `Ctrl+C` / `Ctrl+X` / `Ctrl+V` / `Ctrl+D` (`Cmd+...` on macOS) |
| Delete selected items or swimlane | `Delete` / `Backspace` |
| Open canvas context menu | Right-click a shape, document callout, connector, swimlane header, sheet tab, or empty canvas |
| Edit selected step, swimlane, connector, or header text in place | Double-click item or `F2` |
| Select, edit, or delete a document shape | Click the document shape to select it, press `Delete`/`Backspace` to remove it, double-click or press `F2`/`Enter` to edit its text, or right-click for `Single`/`Multiple` style (drag `Document` from the left rail onto a step to attach one) |
| Edit flowchart title or code (and format their font) | Click title or code in the top header bar, then edit text or use the top Font Family / Bold / Size controls |
| Add, resize, replace, or remove top-left flowchart logo | Click the top-left logo box (empty by default; supports PNG, JPG, WebP, or SVG) |
| Resize per-column or per-row spacing | Drag a column or row gap corridor on the canvas (double-click to reset), or edit the H/V spacing inputs while a shape or lane is selected |
| Manage multi-sheet pages | Use the bottom sheet tabs (`+` to add, double-click to rename, right-click for Duplicate / Move / Delete) |
| Save inline text | `Enter` or click outside |
| Insert newline in inline text | `Shift+Enter` |
| Move selection to nearest shape in direction | `Arrow` keys |
| Chain next Process right from selected step | `Enter` or `Tab` |
| Chain Process / Decision / Subprocess / Start-End right | `P` / `D` / `S` / `T` (`E`) |
| Quick branch from selected Decision (`Yes` right / `No` down) | `Y` / `N` |
| Cross-lane handoff from selected step | `Shift+Down` / `Shift+Up` |
| Same-lane new top or bottom row from selected step | `Alt+Up` / `Alt+Down` |
| Click-to-connect selected step to another step | `C` or `Ctrl+3` / `Cmd+3`, then click target shape |
| Cancel edit, connect mode, or clear selection | `Escape` |
| Drag shape to move, swap, insert column, or insert row | Drag onto an empty cell to move, an occupied cell to swap, a column gap/edge to insert a column, or a lane's top/bottom/between-row strip to open a new row in that same lane |
| Compact empty columns and rows | `Compact Grid` toolbar button |
| Scroll viewport vertically / horizontally | Mouse wheel (vertical), `Shift` + mouse wheel (horizontal), or two-finger trackpad scroll |
| Zoom around cursor | `Ctrl`/`Cmd` + mouse wheel or `Ctrl`/`Cmd` + trackpad pinch/scroll |
| Zoom in / out / fit view | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` (`Cmd+=` / `Cmd+-` / `Cmd+0` on macOS, or `Ctrl+Shift+W` / `Cmd+Shift+W` for Fit) |
| Pan viewport | Middle-drag, `Space` + left-drag, or two-finger trackpad scroll |
| Open file by drag-and-drop | Drag a `.vsdx` or `.drawio` file onto the window |
| Quit Simpul | `Ctrl+Q` / `Cmd+Q` |
| Multi-select steps | `Shift` + click or drag marquee box |
| Quick add or connect (`AutoConnect`) | Hover a step, click a blue arrow or pick from the mini menu (Top and Bottom arrows offer both `Next lane`/`Prev lane` and `Same lane` rows) |
| Drag stencil onto canvas or arrow | Drag a shape from the left stencil palette onto any cell, column gap/edge, same-lane row strip, or `AutoConnect` arrow |

## Additional Capabilities

- Visio-style multi-sheet workbooks keep multiple flowcharts in one `.vsdx`, `.drawio`, or `.pdf` file with per-sheet undo history.
- Automatic multi-page print splitting divides wide flowcharts at column boundaries (`DEFAULT_MAX_COLS_PER_PAGE = 6`) during vector PDF/SVG export and in the bottom strip, generating paired Off-Page Connectors (`A`, `p. 2` <-> `A`, `p. 1`).
- Background local autosave persists the active workbook into `DraftStore` for crash recovery and restores the most recent workbook on launch (pass `--sample` to start with the built-in sample).

## Planned Follow-Ups

- Additional templates beyond the SOP swimlane template and exposure of the header `version` field in the top header.

## License

Simpul is licensed under the [MIT License](LICENSE).
The bundled Inter fonts in `apps/desktop/assets/fonts/` are licensed under the SIL Open Font License 1.1 (see [`LICENSE.txt`](apps/desktop/assets/fonts/LICENSE.txt)).
