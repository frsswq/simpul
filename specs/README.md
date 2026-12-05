# Formal Specifications (`everystate`)

This directory contains bounded TLA+ specifications checked by `everystate` (TLC).
Each specification models the state transitions of a core subsystem in this repository and proves its safety invariants exhaustively within the declared finite bounds.

## Specifications

### `FlowDocument.tla`

Models the document graph mutations in `crates/flow-core/src/edits.rs` and `crates/flow-core/src/parse.rs`.

- Bounds: 3 lane IDs, 3 step IDs, 2 line IDs.
- Mapped actions: `add_step`, `move_step`, `add_line`, `reconnect_line`, `set_bends`, `unpin`, `remove_items`, `add_lane`, `remove_lane`, and `set_lanes`.
- Invariants: `TypeOK`, `AtLeastOneLane`, `ValidStepLanes`, `ValidLineEndpoints`, `NoSelfLoops`, `NoDuplicateDirectedLines`, `PinnedImpliesHasVia`, and `HasViaImpliesPinned`.

### `UndoHistory.tla`

Models the coalesced undo and redo stack in `crates/flow-core/src/history.rs`.

- Bounds: 3 abstract document values, 2 coalesce groups, `MaxDepth = 3`, `MaxTime = 2`, `CoalesceWindow = 1`.
- Mapped actions: `History::push`, `History::push_coalesced`, `History::undo`, `History::redo`, `History::reset`, and clock advance.
- Invariants: `TypeOK`, `BoundedPast`, `NoAdjacentDuplicatePast`, `NoAdjacentDuplicateFuture`, `UndoRedoAlwaysChangesPresent`, and `CoalesceRequiresNonEmptyPast`.

### `EditorStateMachine.tla`

Models the explicit editor state machines in `apps/desktop/src/editor/state.rs`, `apps/desktop/src/editor/mod.rs`, `apps/desktop/src/editor/actions.rs`, `apps/desktop/src/editor/pointer.rs`, and `apps/desktop/src/editor/io.rs`.

- Bounds: 2 lane IDs, 2 step IDs, 1 line ID, `MaxGen = 3`, `MaxToken = 2`, `MaxOpenReq = 2`.
- Mapped state machines: `EditorMode` (step edits, connector bend drag, connector reconnect, and canvas gestures), `HoverState`, `OpenFileState`, and `reconcile_editor_state`.
- Invariants: `TypeOK`, `SelectionExistsInFlow`, `ModeExclusivity`, `ModeTargetExistsInFlow`, `HoverConsistency`, `HoverTargetExistsInFlow`, `NoStaleGraceHide`, and `NoStaleAsyncOpenOverwrite`.

## How to Run

Run all specifications through the repository guardrail script:

```bash
./scripts/guardrails.sh
```

Run a single specification directly with `everystate`:

```bash
npx --yes everystate specs/FlowDocument.tla -config specs/FlowDocument.cfg
npx --yes everystate specs/UndoHistory.tla -config specs/UndoHistory.cfg
npx --yes everystate specs/EditorStateMachine.tla -config specs/EditorStateMachine.cfg
```

## Updating Specifications

Whenever you change a state transition in `flow-core`, `simpul-kernel`, or `simpul-desktop`, update the corresponding `.tla` file in the same change so the formal model stays aligned with the Rust code.
When you add a new invariant, temporarily mutate the action that enforces it to confirm that `everystate` catches the violation with exit code `12`, then restore the fix.
