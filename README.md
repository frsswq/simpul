<p align="left">
  <img src="apps/desktop/assets/icons/simpul.svg" width="56" height="56" alt="Simpul app icon" />
</p>

# Simpul

Simpul is a native desktop swimlane flowchart editor written in Rust with GPUI (`gpui-pre`, `gpui-pre-platform`, and `gpui-component`).
It provides Visio-style direct manipulation and exports to `.vsdx`, `.drawio`, `.pdf`, `.png`, and `.json` with matching layout and styles.

## Architecture

The Cargo workspace contains three crates:

- `crates/flow-core`: Pure Rust domain crate with zero UI dependencies.
  It defines the flowchart data model (`Flow`, `Lane`, `Step`, `StepKind`, `Line`, `End`, `Side`, `Point`, `Rect`, `Template`, `Logo`), layout frame calculations, orthogonal connector routing, line crossing jump arcs (`hops`), flow-order auto-numbering, undo/redo history, JSON schema validation, `.drawio` XML export, and `.vsdx` Visio archive export with an embedded clean `starter.vsdx` template.
- `crates/simpul-kernel`: Zero-dependency shell kernel crate providing explicit state-machine fencing tokens (`Seq`, `Token`), stack-inline effect lists (`Effects`), typed per-window `StateSlots`, and `CommandRegistry`.
- `apps/desktop` (`simpul-desktop`, binary `simpul`): Native desktop GUI built on GPUI and `gpui-component`, structured as a shared library (`src/lib.rs`) with a thin native entrypoint (`src/main.rs`).
  It renders the toolbar, left stencil palette, custom `canvas()` viewport with explicit world-to-screen camera, right inspector panel, and status bar.

### Rendering and Core Details

- Every step lives at a unique discrete grid slot `(lane, track, col)` with canonical shape sizes (`120x80` for `Process`, `Decision`, `Subprocess`; `80x30` for `Start` and `End`).
- Deterministic layout projection (`layout_flow`) computes all column positions, automatic swimlane heights, document callouts (single or stacked multi-document), and obstacle-avoiding orthogonal connector paths.
- Connectors are always glued to two valid distinct steps, pick clean orthogonal ports automatically with optional per-end side overrides, and render 8 px semicircular crossing jump arcs (`arc_to`).
- Legacy freeform `.drawio`, `.vsdx`, and `.json` files automatically quantize onto the strict swimlane-column grid on load.
- Shapes (`Process`, `Decision`, `Subprocess`, `Start`, `End`, and `Document` overlays) are drawn with GPUI `PathBuilder`.
- Dashed grey lane dividers use `PathBuilder::dash_array`.
- Bottom-to-top vertical lane headers and the vector template logo render through `Window::paint_svg` with `TransformationMatrix::rotate`.
- Inspector text edits coalesce within a 1.2 second window into single undo steps.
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

Export and validate the built-in non-confidential sample flowchart to `.json`, `.drawio`, and `.vsdx`:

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
| Open flowchart (`.vsdx`, `.drawio`, or `.json`) | `Ctrl+O` / `Cmd+O` |
| Save flowchart (defaults to `.vsdx`) | `Ctrl+S` / `Cmd+S` |
| Save flowchart as a new file | `Ctrl+Shift+S` / `Cmd+Shift+S` |
| Open Command Palette | `Ctrl+K` / `Cmd+K` or `Ctrl+Shift+P` / `Cmd+Shift+P` |
| Undo | `Ctrl+Z` / `Cmd+Z` |
| Redo | `Ctrl+Y` / `Ctrl+Shift+Z` / `Cmd+Shift+Z` |
| Select all shapes and connectors | `Ctrl+A` / `Cmd+A` |
| Copy / Cut / Paste / Duplicate shapes | `Ctrl+C` / `Ctrl+X` / `Ctrl+V` / `Ctrl+D` (`Cmd+...` on macOS) |
| Delete selected items or swimlane | `Delete` / `Backspace` |
| Open canvas context menu | Right-click a shape, connector, swimlane header, or empty canvas |
| Edit selected step, swimlane, or connector text in place | Double-click item or `F2` |
| Edit flowchart title or code | Click title or code directly in the top header bar |
| Replace, reset, or hide top-left flowchart logo | Click the top-left logo box (supports PNG, JPG, WebP, or SVG) |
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
| Zoom around cursor | Mouse wheel or `Ctrl`/`Cmd` + trackpad pinch/scroll |
| Zoom in / out / fit view | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` (`Cmd+=` / `Cmd+-` / `Cmd+0` on macOS, or `Ctrl+Shift+W` / `Cmd+Shift+W` for Fit) |
| Pan viewport | Two-finger trackpad scroll, middle-drag, or `Space` + left-drag |
| Open file by drag-and-drop | Drag a `.vsdx`, `.drawio`, or `.json` file onto the window |
| Quit Simpul | `Ctrl+Q` / `Cmd+Q` |
| Multi-select steps | `Shift` + click or drag marquee box |
| Quick add or connect (`AutoConnect`) | Hover a step, click a blue arrow or pick from the mini menu (Top and Bottom arrows offer both `Next lane`/`Prev lane` and `Same lane` rows) |
| Drag stencil onto canvas or arrow | Drag a shape from the left stencil palette onto any cell, column gap/edge, same-lane row strip, or `AutoConnect` arrow |

## Additional Capabilities

- Automatic multi-page print splitting divides wide flowcharts at column boundaries (`DEFAULT_MAX_COLS_PER_PAGE = 6`) during vector PDF/SVG export and in the bottom page tab strip, generating paired Off-Page Connectors (`A`, `p. 2` <-> `A`, `p. 1`).
- Local draft persistence automatically saves edits in the background into a deduplicated, auto-pruned Draft Library (`DraftStore`) accessible from the top toolbar or Command Palette, and restores the most recent draft on launch (pass `--sample` to start with the built-in sample).

## Planned Follow-Ups

- Additional templates beyond the SOP swimlane template and exposure of the header `version` field in `Properties`.
