# Formal Specifications (`everystate`)

This directory contains bounded TLA+ specifications checked by `everystate` (TLC).
Each specification models the state transitions of a core subsystem in this repository and proves its safety invariants exhaustively within the declared finite bounds.

## Specifications

### `FlowDocument.tla`

Models the strict-grid document mutations in `crates/flow-core/src/edits/` and `crates/flow-core/src/parse.rs`.

- Bounds: 2 lane IDs, 3 step IDs, 2 line IDs (with an overlapping candidate ID `"x1"` across step and line namespaces), `MaxCol = 2`, `MaxTrack = 1`.
- Mapped actions: `place_step`, `place_step_in_new_track`, `move_step_to_slot`, `move_step_to_new_track`, `insert_column`, `delete_column`, `add_line`, `reconnect_line`, `set_line_via`, `reset_line_via`, `remove_items`, `add_lane`, and `remove_lane`.
- Invariants: `TypeOK`, `AtLeastOneLane`, `DisjointStepLineIds`, `ValidStepLanes`, `UniqueOccupiedSlot`, `CompactLaneTracks`, `ValidLineEndpoints`, `NoSelfLoops`, `NoDuplicateDirectedLines`, and `ValidLineVia`.

### `StepPolicy.tla`

Models step kind, document callout, stacked document style, and step numbering rules in `crates/flow-core/src/edits/mod.rs`.

- Bounds: all 5 `StepKind` variants (`process`, `decision`, `subprocess`, `start`, `end`).
- Mapped actions: `update_step_kind`, `set_document`, `set_document_style`, `update_step_number`, `toggle_step_number`, and `renumber`.
- Invariants: `TypeOK`, `TerminalNoDocument`, `TerminalNoNumber`, and `DocumentStyleRequiresDocument`.

### `UndoHistory.tla`

Models the coalesced undo and redo stack in `crates/flow-core/src/history.rs`.

- Bounds: 3 abstract document values, 2 coalesce groups, `MaxDepth = 3`, `MaxTime = 2`, `CoalesceWindow = 1`.
- Mapped actions: `History::push`, `History::push_coalesced`, `History::undo`, `History::redo`, `History::reset`, and clock advance.
- Invariants: `TypeOK`, `BoundedPast`, `TotalDepthBound`, `NoAdjacentDuplicatePast`, `NoAdjacentDuplicateFuture`, `UndoRedoAlwaysChangesPresent`, `CoalesceRequiresNonEmptyPast`, `CoalesceImpliesEmptyFuture`, and `CoalesceTimeOrdered`.

### `EditorStateMachine.tla`

Models the explicit editor state machines in `apps/desktop/src/editor/state/`, `apps/desktop/src/editor/mod.rs`, `apps/desktop/src/editor/actions.rs`, `apps/desktop/src/editor/pointer/`, and `apps/desktop/src/editor/io.rs`.

- Bounds: 2 lane IDs, 2 step IDs, 1 line ID, `MaxGen = 3`, `MaxToken = 2`, `MaxOpenReq = 2`.
- Mapped state machines: `EditorMode` (inline edits, step slot moves, palette drops, lane reorder, connector creation, connector reconnect, connector segment drag, and canvas gestures), `HoverState`, `OpenFileState`, and `reconcile_editor_state`.
- Invariants: `TypeOK`, `SelectionExistsInFlow`, `ModeExclusivity`, `ModeTargetExistsInFlow`, `ReconnectingLineValidEndpoint`, `HoverConsistency`, `HoverTargetExistsInFlow`, `HoverHiddenDuringExclusiveModes`, `NoStaleGraceHide`, and `NoStaleAsyncOpenOverwrite`.

### `DocumentIo.tla`

Models concurrent async file open, Save As, and unsaved-changes discard prompts interleaved with document edits, sync saves, draft ownership, and `New` in `apps/desktop/src/editor/state/io_machine.rs`, `apps/desktop/src/editor/discard.rs`, and `apps/desktop/src/editor/io.rs`.

- Bounds: `MaxGen = 3`, `MaxOpenReq = 2`, `MaxSaveReq = 2`, `MaxDiscardReq = 1`.
- Mapped actions: `EditDoc`, `SyncSave`, `ActionNew`, `StartOpen`, `CompleteOpen`, `CancelOpen`, `StartSaveAs`, `CompleteSaveAs`, `CancelSaveAs`, `StartDiscardPrompt`, `ConfirmDiscard`, and `CancelDiscard`.
- Invariants: `TypeOK`, `CurrentFileBelongsToCurrentDoc`, `ActiveDraftBelongsToCurrentDoc`, `NoStaleAsyncOpenOverwrite`, `NoStaleAsyncSaveOverwrite`, and `NoStaleDiscardOverwrite`.

## How to Run

Run all specifications through the repository guardrail script:

```bash
./scripts/guardrails.sh
```

Run a single specification directly with `everystate`:

```bash
npx --yes everystate specs/FlowDocument.tla -config specs/FlowDocument.cfg
npx --yes everystate specs/StepPolicy.tla -config specs/StepPolicy.cfg
npx --yes everystate specs/UndoHistory.tla -config specs/UndoHistory.cfg
npx --yes everystate specs/EditorStateMachine.tla -config specs/EditorStateMachine.cfg
npx --yes everystate specs/DocumentIo.tla -config specs/DocumentIo.cfg
```

## Updating Specifications

Whenever you change a state transition in `flow-core`, `simpul-kernel`, or `simpul-desktop`, update the corresponding `.tla` file in the same change so the formal model stays aligned with the Rust code.
When you add a new invariant, temporarily mutate the action that enforces it to confirm that `everystate` catches the violation with exit code `12`, then restore the fix.
