# Formal Specifications (`everystate`)

This directory contains bounded TLA+ specifications checked by `everystate` (TLC).
Each specification models the state transitions of a core subsystem in this repository and proves its safety invariants exhaustively within the declared finite bounds.

## Specifications

### `FlowDocument.tla`

Models the strict-grid document mutations in `crates/flow-core/src/edits/` and `crates/flow-core/src/parse.rs`.

- Bounds: 2 lane IDs, 3 step IDs, 2 line IDs (with an overlapping candidate ID `"x1"` across step and line namespaces), `MaxCol = 2`, `MaxTrack = 1`.
- Mapped actions: `place_step`, `place_step_in_new_track`, `set_step_end_lane`, `move_step_to_slot`, `move_step_to_new_track`, `insert_column`, `delete_column`, `add_line`, `reconnect_line`, `set_line_via`, `reset_line_via`, `remove_items`, `add_lane`, and `remove_lane`.
- Invariants: `TypeOK`, `AtLeastOneLane`, `DisjointStepLineIds`, `ValidStepLanes`, `ValidStepEndLanes`, `UniqueOccupiedSlot`, `NoCrossLaneColumnCollision`, `CompactLaneTracks`, `ValidLineEndpoints`, `NoSelfLoops`, `NoDuplicateDirectedLines`, and `ValidLineVia`.

### `MultiLaneGrid.tla`

Models exact row-level multi-row and partial cross-lane spans, track insertion, ordered lane insertion/reordering/removal, column edits, and row-gap pruning in `crates/flow-core/src/edits/`.

- Bounds: 3 ordered lane IDs (`"l1"`, `"l2"`, `"l3"`), 2 step IDs (`"s1"`, `"s2"`), `MaxCol = 1`, `MaxTrack = 1`.
- Mapped actions: `place_step`, `place_step_in_new_track`, `set_step_row_span`, `move_step_to_slot`, `move_step_to_new_track`, `insert_lane_at`, `reorder_lane`, `remove_lane`, `insert_column`, `delete_column`, `remove_items`, and `set_row_gap`.
- Invariants: `TypeOK`, `AtLeastOneLane`, `UniqueLaneSequence`, `ValidStepLanes`, `ValidStepSpans`, `UniqueOccupiedSlot`, `NoRowSpanCollision`, `CompactLaneTracks`, and `ValidRowGapTracks`.

### `StepPolicy.tla`

Models step kind, document callout, stacked document style, and step numbering rules in `crates/flow-core/src/edits/mod.rs`.

- Bounds: all 5 `StepKind` variants (`process`, `decision`, `subprocess`, `start`, `end`).
- Mapped actions: `update_step_kind`, `set_document`, `set_document_style`, `update_step_number`, `toggle_step_number`, `renumber`, and `set_step_end_lane`.
- Invariants: `TypeOK`, `TerminalNoDocument`, `TerminalNoNumber`, `SpanRequiresSpanKind` (only Process, Decision, and Subprocess span rows or lanes), and `DocumentStyleRequiresDocument`.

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
- Mapped actions: `EditDoc`, `SyncSave`, `ActionNew`, `StartOpen`, `CompleteOpen`, `CancelOpen`, `StartSaveAs`, `CompleteSaveAs`, `CancelSaveAs`, `StartDiscardPrompt`, `ConfirmDiscard`, `ConfirmSaveAsThenProceed`, and `CancelDiscard`.
- Invariants: `TypeOK`, `CurrentFileBelongsToCurrentDoc`, `ActiveDraftBelongsToCurrentDoc`, `NoStaleAsyncOpenOverwrite`, `NoStaleAsyncSaveOverwrite`, and `NoStaleDiscardOverwrite`.

### `DraftAutosave.tla`

Models the debounced background draft autosave state machine in `apps/desktop/src/editor/state/draft_machine.rs`.

- Bounds: `MaxGen = 3`, `MaxToken = 4`.
- Mapped actions: `EditAndMarkDirty`, `DebounceExpires`, `WriteFinishes`, and `CancelAutosave`.
- Invariants: `TypeOK`, `TokenConsistency`, `NoStaleDraftWriteStarted`, and `NoStaleDraftWriteFinished`.

### `WorkbookSheets.tla`

Models the multi-sheet workbook tab lifecycle and transient UI reset rules in `crates/flow-core/src/workbook.rs` and `apps/desktop/src/editor/sheets.rs`.

- Bounds: `MaxSheets = 3`, `MaxGen = 4`.
- Mapped actions: `TouchTransient`, `BeginTabEdit`, `CommitTabEdit`, `BeginTabDrag`, `CancelTabDrag`, `DropTabDrag`, `SwitchSheet`, `AddSheet`, `DuplicateSheet`, `DeleteSheet`, and `MoveSheet`.
- Invariants: `TypeOK`, `AtLeastOneSheet`, `ActiveInBounds`, `UniqueSheetIds`, `EditingTabInBounds`, `DraggingTabInBounds`, `TabDragRequiresMultipleSheets`, `TabEditAndDragExclusive`, and `NoTransientWhileTabEditing`.

## How to Run

Run all specifications through the repository guardrail script:

```bash
./scripts/guardrails.sh
```

Run a single specification directly with `everystate`:

```bash
npx --yes everystate specs/FlowDocument.tla -config specs/FlowDocument.cfg
npx --yes everystate specs/MultiLaneGrid.tla -config specs/MultiLaneGrid.cfg
npx --yes everystate specs/StepPolicy.tla -config specs/StepPolicy.cfg
npx --yes everystate specs/UndoHistory.tla -config specs/UndoHistory.cfg
npx --yes everystate specs/EditorStateMachine.tla -config specs/EditorStateMachine.cfg
npx --yes everystate specs/DocumentIo.tla -config specs/DocumentIo.cfg
npx --yes everystate specs/DraftAutosave.tla -config specs/DraftAutosave.cfg
npx --yes everystate specs/WorkbookSheets.tla -config specs/WorkbookSheets.cfg
```

## Model-to-Code Trace Conformance

To prevent silent drift between the TLA+ specifications and the Rust state machines, the live verifiers record real execution traces and validate them with `everystate conform`.

- `crates/flow-core/examples/verify_core/conformance.rs` and `conformance_multilane.rs` exercise the real `flow-core` edit, parse, multi-row grid, step-policy, and undo-history APIs and write `FlowDocument.jsonl`, `MultiLaneGrid.jsonl`, `StepPolicy.jsonl`, and `UndoHistory.jsonl`.
- `apps/desktop/src/editor/state/verify/conformance/` exercises the real `simpul-desktop` state machines (`EditorMode`, `HoverState`, `OpenFileState`, `SaveFileState`, `DiscardPromptState`, `DraftAutosaveState`, `Workbook` sheet lifecycle, and `reconcile_editor_state`) and writes `EditorStateMachine.jsonl`, `DocumentIo.jsonl`, `DraftAutosave.jsonl`, and `WorkbookSheets.jsonl`.
- `./scripts/guardrails.sh` runs both verifiers with `--traces` and checks every `specs/*.tla` specification against its recorded JSON Lines trace via `npx --yes everystate conform -noconstraints -trace <trace> <spec>.tla -config <spec>.cfg`.
- Every `.tla` file in `specs/` must have a matching non-empty `.jsonl` trace, or guardrails fail.

Run trace conformance manually:

```bash
mkdir -p /tmp/simpul-traces
cargo run -p flow-core --example verify_core -- --traces /tmp/simpul-traces
cargo run -p simpul-desktop --example verify_desktop -- --traces /tmp/simpul-traces
for tla in specs/*.tla; do
    name="$(basename "$tla" .tla)"
    npx --yes everystate conform -noconstraints -trace "/tmp/simpul-traces/${name}.jsonl" "$tla" -config "${tla%.tla}.cfg"
done
```

## Updating Specifications

Whenever you change a state transition in `flow-core`, `simpul-kernel`, or `simpul-desktop`, update the corresponding `.tla` file and its conformance recorder in the same change so the formal model stays aligned with the Rust code.
When you add a new invariant, temporarily mutate the action that enforces it to confirm that `everystate` catches the violation with exit code `12` (model checking) or `20` (trace conformance), then restore the fix.
