---- MODULE UndoHistory ----
EXTENDS Sequences, Naturals

CONSTANTS Values, Groups, MaxDepth, MaxTime, CoalesceWindow

VARIABLES
    past,
    present,
    future,
    lastGroup,
    lastTime,
    time,
    lastOpNoOp

vars == <<past, present, future, lastGroup, lastTime, time, lastOpNoOp>>

None == "none"

TrimPast(seq) ==
    IF Len(seq) > MaxDepth THEN SubSeq(seq, 2, Len(seq)) ELSE seq

Init ==
    /\ past = <<>>
    /\ present = 1
    /\ future = <<>>
    /\ lastGroup = None
    /\ lastTime = 0
    /\ time = 0
    /\ lastOpNoOp = FALSE

\* History::push
Push(v) ==
    /\ v \in Values
    /\ v /= present
    /\ past' = TrimPast(Append(past, present))
    /\ present' = v
    /\ future' = <<>>
    /\ lastGroup' = None
    /\ lastTime' = 0
    /\ lastOpNoOp' = FALSE
    /\ UNCHANGED <<time>>

\* History::push_coalesced - drops the pending coalesced entry if present returns to past.back()
PushCoalesced(g, v) ==
    /\ g \in Groups
    /\ v \in Values
    /\ v /= present
    /\ LET canMerge == lastGroup = g /\ (time - lastTime) <= CoalesceWindow /\ Len(past) > 0 IN
       IF canMerge THEN
           IF v = past[Len(past)] THEN
               /\ past' = SubSeq(past, 1, Len(past) - 1)
               /\ present' = v
               /\ future' = <<>>
               /\ lastGroup' = None
               /\ lastTime' = 0
               /\ lastOpNoOp' = FALSE
               /\ UNCHANGED <<time>>
           ELSE
               /\ present' = v
               /\ future' = <<>>
               /\ lastGroup' = g
               /\ lastTime' = time
               /\ lastOpNoOp' = FALSE
               /\ UNCHANGED <<past, time>>
       ELSE
           /\ past' = TrimPast(Append(past, present))
           /\ present' = v
           /\ future' = <<>>
           /\ lastGroup' = g
           /\ lastTime' = time
           /\ lastOpNoOp' = FALSE
           /\ UNCHANGED <<time>>

\* History::undo
Undo ==
    /\ Len(past) > 0
    /\ LET prev == past[Len(past)] IN
       /\ past' = SubSeq(past, 1, Len(past) - 1)
       /\ future' = Append(future, present)
       /\ present' = prev
       /\ lastGroup' = None
       /\ lastTime' = 0
       /\ lastOpNoOp' = (prev = present)
       /\ UNCHANGED <<time>>

\* History::redo
Redo ==
    /\ Len(future) > 0
    /\ LET next == future[Len(future)] IN
       /\ future' = SubSeq(future, 1, Len(future) - 1)
       /\ past' = Append(past, present)
       /\ present' = next
       /\ lastGroup' = None
       /\ lastTime' = 0
       /\ lastOpNoOp' = (next = present)
       /\ UNCHANGED <<time>>

\* History::reset
Reset(v) ==
    /\ v \in Values
    /\ past' = <<>>
    /\ future' = <<>>
    /\ present' = v
    /\ lastGroup' = None
    /\ lastTime' = 0
    /\ lastOpNoOp' = FALSE
    /\ UNCHANGED <<time>>

Tick ==
    /\ time < MaxTime
    /\ time' = time + 1
    /\ UNCHANGED <<past, present, future, lastGroup, lastTime, lastOpNoOp>>

Next ==
    \/ \E v \in Values : Push(v)
    \/ \E g \in Groups, v \in Values : PushCoalesced(g, v)
    \/ Undo
    \/ Redo
    \/ \E v \in Values : Reset(v)
    \/ Tick

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

TypeOK ==
    /\ present \in Values
    /\ past \in Seq(Values)
    /\ future \in Seq(Values)
    /\ lastGroup \in Groups \cup {None}
    /\ time \in 0..MaxTime
    /\ lastTime \in 0..MaxTime
    /\ lastOpNoOp \in BOOLEAN

BoundedPast ==
    Len(past) <= MaxDepth

TotalDepthBound ==
    Len(past) + Len(future) <= MaxDepth

NoAdjacentDuplicatePast ==
    /\ (Len(past) > 0 => past[Len(past)] /= present)
    /\ \A i \in 1..Len(past) : (i < Len(past) => past[i] /= past[i + 1])

NoAdjacentDuplicateFuture ==
    /\ (Len(future) > 0 => future[Len(future)] /= present)
    /\ \A i \in 1..Len(future) : (i < Len(future) => future[i] /= future[i + 1])

UndoRedoAlwaysChangesPresent ==
    ~lastOpNoOp

CoalesceRequiresNonEmptyPast ==
    lastGroup /= None => Len(past) > 0

CoalesceImpliesEmptyFuture ==
    lastGroup /= None => Len(future) = 0

CoalesceTimeOrdered ==
    lastGroup /= None => lastTime <= time
====
