<p align="center">
  <img src="apps/desktop/assets/icons/simpul.svg" width="88" height="88" alt="" />
</p>
<h1 align="center">Simpul</h1>
<p align="center">A native desktop editor for swimlane flowcharts.</p>
<p align="center">
  <a href="https://github.com/frsswq/simpul/actions/workflows/verify.yml"><img src="https://github.com/frsswq/simpul/actions/workflows/verify.yml/badge.svg?branch=main" alt="Verify" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2B579A?style=flat-square" alt="MIT license" /></a>
</p>
<p align="center">
  <a href="#get-started">Get started</a> ·
  <a href="#file-formats">File formats</a> ·
  <a href="#keyboard-shortcuts">Keyboard shortcuts</a> ·
  <a href="#development">Development</a>
</p>

![Simpul showing the Request Review flowchart across the Requester, Reviewer, and Approver lanes](.github/assets/simpul-editor.png)

Give each team a lane and connect the steps that pass work from one team to the next.
Move a step to another lane and the connectors follow it.
Keep the chart editable in Visio or draw.io, or export a PDF for review.

## Get started

Install the current stable [Rust toolchain](https://rustup.rs/).
On Linux, also install the [development libraries](#linux-dependencies).
Then run the built-in **Request Review** example.

```bash
git clone https://github.com/frsswq/simpul.git
cd simpul
cargo dev-fast -- --sample
```

Follow the **No** branch from **Complete?** back to **Prepare request**.
Drag **Review request** to the Requester lane to see how the connectors move.
Use **Undo** to restore the original layout.

To start your own chart, choose **New** or drag a Visio or draw.io file into the window.
If you have a packaged build, follow the [installation guide](docs/install.md) for Windows, macOS, or Linux.

## Build a workflow

- **Add a handoff** - Select a step and press `Shift+Down` to continue in the next lane.
- **Branch at a decision** - Select a decision and press `Y` or `N` to add a Yes or No branch.
- **Attach a form** - Drag **Document** onto a step and double-click the callout to name it.
- **Organize related procedures** - Use the sheet tabs to keep several charts in one workbook.
  Each sheet has its own undo history.
- **Print a wide chart** - Split the chart at column boundaries.
  Matching labels show where the flow continues on the next page.

## File formats

| Format | What you can do |
| --- | --- |
| Visio (`.vsdx`) and draw.io (`.drawio`) | Open a diagram or export an editable workbook with all sheets. |
| PDF (`.pdf`) | Export the entire workbook for review or printing. |
| SVG (`.svg`) and PNG (`.png`) | Export the active sheet for a document or presentation. |

Simpul aligns imported shapes to its swimlane grid.
The layout of a freeform diagram can change, so use **Save As** to keep the original file.

## Keyboard shortcuts

Open the command palette with `Ctrl+K` on Windows and Linux or `Cmd+K` on macOS.

<details>
<summary>All shortcuts and mouse controls</summary>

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

</details>

## Development

Simpul uses Rust and Rune.
The [desktop app](apps/desktop) handles drawing, input, and file dialogs.
The [flow core](crates/flow-core) handles layout, routing, undo history, and file formats.
The [kernel](crates/simpul-kernel) provides shared state and command tools.

### Linux dependencies

Rune uses pure-Rust Wayland, X11, Vulkan, and text shaping crates, so no X11, Wayland, or font C `-dev` headers are required to build on Linux.
At runtime, Simpul uses your Wayland or X11 display server and a Vulkan driver (falling back to software rendering when needed).

### Run locally

On Linux, use Bazel 8.5.0 or Bazelisk to build and run the desktop app.
The first build downloads Rust and the dependencies from the Cargo lockfile.

```bash
bazel build //:simpul
bazel run //:simpul
```

Use `bazel build //:simpul-bench` for the benchmark tool.
Use `bazel build //:statechart //:verify_kernel //:verify_core //:verify_desktop` for the statechart and verification tools.
The [Rune patch](bazel/rune.patch) lets all Rune crates use one Git checkout.
Check the patch when you update `rules_rust`.
Keep the desktop version in `BUILD.bazel` in sync with `Cargo.toml`.

Simpul and Jalur share the local action cache at `~/.cache/bazel/rust-actions`.
Bazel removes old entries when the cache exceeds 2 GiB and the server is idle.
This limit excludes workspace outputs, toolchains, and downloaded sources.
Use `bazel clean` to remove build outputs for this workspace.

Use Cargo for Windows packaging and the existing verification scripts (`scripts/guardrails.sh`, `scripts/capture_ui.sh`).

Simpul saves a local draft in the background and restores it on startup.
Use `cargo dev-fast` for a faster development build.

### Verification

Export and check the sample files without starting the desktop app.

```bash
cargo run -p flow-core --example export_sample -- ./out
```

Run the repository checks for formatting, linting, formal models, and live exports.

```bash
./scripts/guardrails.sh
```

To include Microsoft Visio checks on Windows with WSL, run the following command.

```bash
./scripts/guardrails.sh --visio --visio-out ./out/visio
```

See the [engineering rules](AGENTS.md), [formal models](specs/README.md), and [editor statecharts](docs/statechart.md).
Run `cargo run -p simpul-statechart` to update the statecharts after a change.

## License

Simpul is licensed under the [MIT License](LICENSE).
The bundled Inter fonts in `apps/desktop/assets/fonts/` are licensed under the SIL Open Font License 1.1 (see [`LICENSE.txt`](apps/desktop/assets/fonts/LICENSE.txt)).
