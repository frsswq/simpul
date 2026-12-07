---- MODULE WorkbookSheets ----
EXTENDS FiniteSets, Naturals, Sequences

CONSTANTS MaxSheets, MaxGen

VARIABLES
    sheets,        \* Sequence of unique integer sheet IDs (1-indexed in TLA+)
    active,        \* 1-based active sheet index in 1..Len(sheets)
    nextId,        \* Next monotonically allocated sheet ID
    docGen,        \* Monotonic document generation counter for LayoutCache / DraftAutosave
    editingTab,    \* 0 when not renaming a sheet tab, else 1..Len(sheets)
    draggingTab,   \* 0 when not dragging a sheet tab, else 1..Len(sheets)
    transientDirty \* TRUE when selection, hover, context menu, or single-page view is open

vars == <<sheets, active, nextId, docGen, editingTab, draggingTab, transientDirty>>

SeqSet(s) == {s[i] : i \in 1..Len(s)}

RemoveAt(s, idx) ==
    [i \in 1..(Len(s) - 1) |-> IF i < idx THEN s[i] ELSE s[i + 1]]

InsertAt(s, idx, val) ==
    [i \in 1..(Len(s) + 1) |->
        IF i < idx THEN s[i]
        ELSE IF i = idx THEN val
        ELSE s[i - 1]]

MoveElem(s, fromIdx, toIdx) ==
    InsertAt(RemoveAt(s, fromIdx), toIdx, s[fromIdx])

Init ==
    /\ sheets = <<1>>
    /\ active = 1
    /\ nextId = 2
    /\ docGen = 0
    /\ editingTab = 0
    /\ draggingTab = 0
    /\ transientDirty = FALSE

\* User interacts with canvas (selects item, hovers, opens context menu, or enters page view)
TouchTransient ==
    /\ editingTab = 0
    /\ draggingTab = 0
    /\ ~transientDirty
    /\ transientDirty' = TRUE
    /\ UNCHANGED <<sheets, active, nextId, docGen, editingTab, draggingTab>>

\* User starts inline rename on tab index idx
BeginTabEdit(idx) ==
    /\ idx \in 1..Len(sheets)
    /\ editingTab = 0
    /\ draggingTab = 0
    /\ editingTab' = idx
    /\ transientDirty' = FALSE
    /\ UNCHANGED <<sheets, active, nextId, docGen, draggingTab>>

\* Commit inline sheet rename (bumps docGen for autosave/cache)
CommitTabEdit ==
    /\ editingTab \in 1..Len(sheets)
    /\ editingTab' = 0
    /\ docGen' = docGen + 1
    /\ UNCHANGED <<sheets, active, nextId, draggingTab, transientDirty>>

\* Press on a sheet tab when 2+ sheets exist: activate that sheet and begin drag mode
BeginTabDrag(idx) ==
    /\ Len(sheets) >= 2
    /\ idx \in 1..Len(sheets)
    /\ draggingTab = 0
    /\ active' = idx
    /\ editingTab' = 0
    /\ draggingTab' = idx
    /\ transientDirty' = FALSE
    /\ UNCHANGED <<sheets, nextId, docGen>>

\* Cancel active sheet tab drag (Escape, release outside strip, or plain click below threshold)
CancelTabDrag ==
    /\ draggingTab \in 1..Len(sheets)
    /\ draggingTab' = 0
    /\ UNCHANGED <<sheets, active, nextId, docGen, editingTab, transientDirty>>

\* Drop dragged sheet tab at target position toIdx (preserves active sheet ID)
DropTabDrag(toIdx) ==
    /\ draggingTab \in 1..Len(sheets)
    /\ toIdx \in 1..Len(sheets)
    /\ IF toIdx = draggingTab THEN
           /\ draggingTab' = 0
           /\ UNCHANGED <<sheets, active, nextId, docGen, editingTab, transientDirty>>
       ELSE
           LET nextSheets == MoveElem(sheets, draggingTab, toIdx)
               activeId == sheets[active]
           IN
           /\ sheets' = nextSheets
           /\ active' = CHOOSE k \in 1..Len(nextSheets) : nextSheets[k] = activeId
           /\ docGen' = docGen + 1
           /\ editingTab' = 0
           /\ draggingTab' = 0
           /\ transientDirty' = FALSE
           /\ UNCHANGED nextId

\* Switch to another sheet tab: commits/clears edit and resets transient state
SwitchSheet(idx) ==
    /\ idx \in 1..Len(sheets)
    /\ idx /= active
    /\ active' = idx
    /\ editingTab' = 0
    /\ draggingTab' = 0
    /\ transientDirty' = FALSE
    /\ UNCHANGED <<sheets, nextId, docGen>>

\* Append a fresh sheet and activate it
AddSheet ==
    /\ Len(sheets) < MaxSheets
    /\ sheets' = Append(sheets, nextId)
    /\ active' = Len(sheets) + 1
    /\ nextId' = nextId + 1
    /\ docGen' = docGen + 1
    /\ editingTab' = 0
    /\ draggingTab' = 0
    /\ transientDirty' = FALSE

\* Duplicate sheet at idx immediately after idx and activate the copy
DuplicateSheet(idx) ==
    /\ idx \in 1..Len(sheets)
    /\ Len(sheets) < MaxSheets
    /\ sheets' = InsertAt(sheets, idx + 1, nextId)
    /\ active' = idx + 1
    /\ nextId' = nextId + 1
    /\ docGen' = docGen + 1
    /\ editingTab' = 0
    /\ draggingTab' = 0
    /\ transientDirty' = FALSE

\* Delete sheet at idx when at least 2 sheets exist; keep active in bounds
DeleteSheet(idx) ==
    /\ Len(sheets) > 1
    /\ idx \in 1..Len(sheets)
    /\ sheets' = RemoveAt(sheets, idx)
    /\ active' = IF active > Len(sheets) - 1 THEN Len(sheets) - 1
                 ELSE IF idx < active THEN active - 1
                 ELSE active
    /\ docGen' = docGen + 1
    /\ editingTab' = 0
    /\ draggingTab' = 0
    /\ transientDirty' = FALSE
    /\ UNCHANGED nextId

\* Reorder sheet fromIdx to toIdx while preserving the active sheet ID and clearing tab edit/drag
MoveSheet(fromIdx, toIdx) ==
    /\ fromIdx \in 1..Len(sheets)
    /\ toIdx \in 1..Len(sheets)
    /\ fromIdx /= toIdx
    /\ LET nextSheets == MoveElem(sheets, fromIdx, toIdx)
           activeId == sheets[active]
       IN
       /\ sheets' = nextSheets
       /\ active' = CHOOSE k \in 1..Len(nextSheets) : nextSheets[k] = activeId
       /\ docGen' = docGen + 1
       /\ editingTab' = 0
       /\ draggingTab' = 0
       /\ transientDirty' = FALSE
       /\ UNCHANGED nextId

Next ==
    \/ TouchTransient
    \/ \E idx \in 1..Len(sheets) : BeginTabEdit(idx)
    \/ CommitTabEdit
    \/ \E idx \in 1..Len(sheets) : BeginTabDrag(idx)
    \/ CancelTabDrag
    \/ \E t \in 1..Len(sheets) : DropTabDrag(t)
    \/ \E idx \in 1..Len(sheets) : SwitchSheet(idx)
    \/ AddSheet
    \/ \E idx \in 1..Len(sheets) : DuplicateSheet(idx)
    \/ \E idx \in 1..Len(sheets) : DeleteSheet(idx)
    \/ \E f \in 1..Len(sheets), t \in 1..Len(sheets) : MoveSheet(f, t)

Spec == Init /\ [][Next]_vars

StateBound ==
    /\ Len(sheets) <= MaxSheets
    /\ docGen <= MaxGen

\* --- Invariants ---

TypeOK ==
    /\ active \in Nat
    /\ nextId \in Nat
    /\ docGen \in Nat
    /\ editingTab \in Nat
    /\ draggingTab \in Nat
    /\ transientDirty \in BOOLEAN

AtLeastOneSheet ==
    Len(sheets) >= 1

ActiveInBounds ==
    active >= 1 /\ active <= Len(sheets)

UniqueSheetIds ==
    Cardinality(SeqSet(sheets)) = Len(sheets)

EditingTabInBounds ==
    editingTab = 0 \/ (editingTab >= 1 /\ editingTab <= Len(sheets))

DraggingTabInBounds ==
    draggingTab = 0 \/ (draggingTab >= 1 /\ draggingTab <= Len(sheets))

TabDragRequiresMultipleSheets ==
    (draggingTab /= 0) => Len(sheets) >= 2

TabEditAndDragExclusive ==
    ~(editingTab /= 0 /\ draggingTab /= 0)

NoTransientWhileTabEditing ==
    (editingTab /= 0 \/ draggingTab /= 0) => ~transientDirty
====
