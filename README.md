<p align="left">
  <img src="apps/desktop/assets/icons/simpul.svg" width="56" height="56" alt="Simpul app icon" />
</p>

# Simpul

Simpul is a native desktop swimlane flowchart editor written in Rust with GPUI (`gpui-pre`, `gpui-pre-platform`, and `gpui-component`).
It provides Visio-style direct manipulation and exports to `.json`, `.drawio`, and `.vsdx` with matching layout and styles.

## Architecture

The Cargo workspace contains three crates:

- `crates/flow-core`: Pure Rust domain crate with zero UI dependencies.
  It defines the flowchart data model (`Flow`, `Lane`, `Step`, `StepKind`, `Line`, `End`, `Side`, `Point`, `Rect`, `Template`, `Logo`), layout frame calculations, orthogonal connector routing, line crossing jump arcs (`hops`), flow-order auto-numbering, undo/redo history, JSON schema validation, `.drawio` XML export, and `.vsdx` Visio archive export with an embedded clean `starter.vsdx` template.
- `crates/simpul-kernel`: Zero-dependency shell kernel crate providing explicit state-machine fencing tokens (`Seq`, `Token`), stack-inline effect lists (`Effects`), typed per-window `StateSlots`, and `CommandRegistry`.
- `apps/desktop` (`simpul-desktop`, binary `simpul`): Native desktop GUI built on GPUI and `gpui-component`, structured as a shared library (`src/lib.rs`) with a thin native entrypoint (`src/main.rs`).
  It renders the toolbar, left stencil palette, custom `canvas()` viewport with explicit world-to-screen camera, right inspector panel, and status bar.

### Rendering and Core Details

- Shapes (`Process`, `Decision`, `Subprocess`, `Start`, `End`, and `Document` overlays) are drawn with GPUI `PathBuilder`.
- Connectors use obstacle-aware A* orthogonal channel routing with shared-track separation, orthogonal-preserving manual bends, open V-shaped arrowheads, 8 px semicircular crossing jump arcs (`arc_to`), first-segment labels, and draggable middle-segment grips.
- Dashed grey lane dividers use `PathBuilder::dash_array`.
- Bottom-to-top vertical lane headers and the vector template logo render through `Window::paint_svg` with `TransformationMatrix::rotate`.
- Step moves, resizes, and quick-adds clamp steps inside the lane body and automatically grow lane height when a step reaches the bottom edge.
- Inspector text edits coalesce within a 1.2 second window into single undo steps.
- Both `.drawio` and `.vsdx` exporters parse and generate XML structurally with `quick-xml`.
- Editor interaction, `AutoConnect` hover timers, and async file open use explicit finite state machines (`EditorMode`, `HoverState`, and `OpenFileState`) in `apps/desktop/src/editor/state.rs`.
- Formal safety invariants are checked with `everystate` over bounded TLA+ models in `specs/` (see `specs/README.md` and `AGENTS.md`).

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
| Open `.json` file | `Ctrl+O` / `Cmd+O` |
| Save `.json` file | `Ctrl+S` / `Cmd+S` |
| Undo | `Ctrl+Z` / `Cmd+Z` |
| Redo | `Ctrl+Y` / `Ctrl+Shift+Z` / `Cmd+Shift+Z` |
| Delete selected items | `Delete` / `Backspace` |
| Edit selected step text in place | Double-click step, `F2`, or `Enter` |
| Save inline step text | `Enter` or click outside |
| Insert newline in inline step text | `Shift+Enter` |
| Cancel edit or clear selection | `Escape` |
| Zoom around cursor | Mouse wheel |
| Zoom in / out / fit view | `Ctrl+=` / `Ctrl+-` / `Ctrl+0` |
| Pan viewport | Middle-drag or `Space` + left-drag |
| Multi-select steps | `Shift` + click or drag marquee box on empty canvas |
| Quick add or connect (`AutoConnect`) | Hover a step, click a blue arrow or pick from the 4-shape mini menu |
| Drag stencil onto arrow | Drag a shape from the left stencil palette onto a blue `AutoConnect` arrow |

## Known Gaps

The following behaviors from the specification are not implemented yet:

- Automatic layout ("Tidy") that rearranges unpinned steps while preserving pinned steps (Rule B7).
- PDF export (Rule G5).
- Dropping a shape directly onto an existing connector to split the connector into two lines.
- Dynamic alignment guides and snapping to neighbor step centers and edges during drag.
- `Ctrl` + drag to duplicate steps and arrow-key nudging of selected steps.
- Automatic persistence of unsaved drafts or a multi-flow document library (Rules H1 and H3).
