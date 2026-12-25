# Engineering Rules (`simpul`)

This repository is a native Rust desktop swimlane flowchart editor built with Rune.
Follow these engineering rules for every change in this workspace.

## Architecture and Crate Boundaries

- Keep all domain logic, layout, routing, crossing hops, undo history, format validation, and `.drawio` / `.vsdx` / `.pdf` / `.svg` / `.png` exporters in `crates/flow-core`.
- Keep zero-dependency shell kernel primitives (`Effects`, `Seq`, `Token`, `Slot`, `StateSlots`, `CommandRegistry`) in `crates/simpul-kernel`.
- Keep `crates/flow-core` and `crates/simpul-kernel` free of UI dependencies such as `rune`, `rune-el`, `rune-host`, `gpui`, or `gpui-component`.
- Keep all Rune views, painting, pointer handlers, and file dialogs in `apps/desktop` (`simpul-desktop`).
- Keep `apps/desktop/src/main.rs` as a thin binary entrypoint that delegates to `apps/desktop/src/lib.rs`.
- Keep all UI color tokens, layout dimensions, and shared chrome helpers in `apps/desktop/src/theme.rs` and follow `docs/ui-spec.md`.
- Keep every `.rs` source file at or below 800 lines.
- Split large modules by responsibility when a file approaches 650 lines.

## No Tests Policy

- Do not write unit tests, integration tests, `#[test]`, `#[cfg(test)]`, `tests/`, `*_test.rs`, `*_tests.rs`, or `tests.rs` in this repository.
- Write application code only.
- Verify behavior with four methods instead:
  1. Formal model checking with `everystate` over `specs/*.tla`, paired with debug-mode invariant assertions in `Flow::check_invariants`, `History::check_invariants`, and `check_editor_invariants`.
  2. Static guardrails, formatting, linting, and live verification via `./scripts/guardrails.sh`.
  3. Live CLI export and core verification (`cargo run -p flow-core --example verify_core` and `cargo run -p flow-core --example export_sample -- <dir>`).
  4. Real desktop application inspection (Rune headless `--snap`/`--tree`/`--script` checks via `./scripts/capture_ui.sh` and `./scripts/guardrails.sh --visio` via `scripts/verify_vsdx_visio.ps1`).

## Explicit State Machines

- Do not encode interaction, lifecycle, or async state in combinations of booleans, `Option` fields, or wall-clock `Instant` deadlines.
- Model each stateful subsystem as an explicit `enum` whose variants carry only the data valid in that state.
- Put pure transition and reconciliation functions in a UI-independent state module (such as `apps/desktop/src/editor/state/`) returning `simpul_kernel::Effects`.
- Deliver timer expirations and async completions as explicit events guarded by monotonic `simpul_kernel::Token` values issued by `Seq` or generation numbers.
- Store decoupled feature UI state in `simpul_kernel::StateSlots` rather than growing flat fields on `FlowchartEditor`.
- Reconcile dependent state (`selection`, `EditorMode`, `HoverState`) through one central function on every document change.

## Formal Verification with `everystate`

- Maintain bounded TLA+ models in `specs/` for stateful subsystems:
  - `specs/FlowDocument.tla` for `crates/flow-core/src/edits/` and `crates/flow-core/src/parse.rs`.
  - `specs/MultiLaneGrid.tla` for row-level multi-row and partial cross-lane spans, track insertion, lane insert/reorder/removal, and row-gap pruning in `crates/flow-core/src/edits/`.
  - `specs/UndoHistory.tla` for `crates/flow-core/src/history.rs`.
  - `specs/StepPolicy.tla` for step kind, number, and document callout rules in `crates/flow-core/src/edits/mod.rs`.
  - `specs/EditorStateMachine.tla` for `apps/desktop/src/editor/state/` and editor actions.
  - `specs/DocumentIo.tla` for async open and save fencing in `apps/desktop/src/editor/io.rs`.
  - `specs/DraftAutosave.tla` for debounced background draft autosave in `apps/desktop/src/editor/drafts.rs`.
  - `specs/WorkbookSheets.tla` for multi-sheet workbook tabs in `crates/flow-core/src/workbook.rs` and `apps/desktop/src/editor/sheets.rs`.
- Update the matching TLA+ specification whenever you add or change a state transition or invariant.
- Run `./scripts/guardrails.sh` before every commit.

## Rust Safety and Code Quality

- Keep `unsafe_code = "forbid"` in the root `Cargo.toml`.
- Do not use `.unwrap()`, `.expect()`, `panic!`, `unimplemented!`, or `todo!` in `crates/` or `apps/`.
- Handle errors with typed error enums (`thiserror`) or explicit `Option` / `Result` branches.
- Keep `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` clean.
- Never copy confidential client data into this repository.
