---- MODULE FlowDocument ----
EXTENDS FiniteSets, Naturals

CONSTANTS LaneIds, StepIds, LineIds, MaxCol

VARIABLES
    lanes,
    steps,
    stepLane,
    stepCol,
    lines,
    lineFrom,
    lineTo

vars == <<lanes, steps, stepLane, stepCol, lines, lineFrom, lineTo>>

None == "none"
NoCol == 99
Cols == 0..MaxCol

Init ==
    /\ lanes = {"l1", "l2"}
    /\ steps = {"s1", "s2"}
    /\ stepLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE IF s = "s2" THEN "l2" ELSE None]
    /\ stepCol = [s \in StepIds |-> IF s = "s1" THEN 0 ELSE IF s = "s2" THEN 1 ELSE NoCol]
    /\ lines = {"e1"}
    /\ lineFrom = [e \in LineIds |-> IF e = "e1" THEN "s1" ELSE None]
    /\ lineTo = [e \in LineIds |-> IF e = "e1" THEN "s2" ELSE None]

SlotFree(l, c) ==
    ~\E s \in steps : stepLane[s] = l /\ stepCol[s] = c

\* edits::place_step - places a new step only into an unoccupied grid slot
PlaceStep(s, l, c) ==
    /\ s \in StepIds \ steps
    /\ l \in lanes
    /\ c \in Cols
    /\ SlotFree(l, c)
    /\ steps' = steps \cup {s}
    /\ stepLane' = [stepLane EXCEPT ![s] = l]
    /\ stepCol' = [stepCol EXCEPT ![s] = c]
    /\ UNCHANGED <<lanes, lines, lineFrom, lineTo>>

\* edits::move_step_to_slot - moves to an empty slot or swaps with the occupying step
MoveOrSwapStep(s, l, c) ==
    /\ s \in steps
    /\ l \in lanes
    /\ c \in Cols
    /\ (stepLane[s] /= l \/ stepCol[s] /= c)
    /\ IF SlotFree(l, c) THEN
           /\ stepLane' = [stepLane EXCEPT ![s] = l]
           /\ stepCol' = [stepCol EXCEPT ![s] = c]
       ELSE
           /\ LET other == CHOOSE u \in steps : stepLane[u] = l /\ stepCol[u] = c IN
              /\ stepLane' = [stepLane EXCEPT ![s] = l, ![other] = stepLane[s]]
              /\ stepCol' = [stepCol EXCEPT ![s] = c, ![other] = stepCol[s]]
    /\ UNCHANGED <<lanes, steps, lines, lineFrom, lineTo>>

\* edits::insert_column - shifts all steps at col >= c right by 1 when within MaxCol
InsertColumn(c) ==
    /\ c \in Cols
    /\ \A s \in steps : stepCol[s] < MaxCol \/ stepCol[s] < c
    /\ stepCol' = [s \in StepIds |->
           IF s \in steps /\ stepCol[s] >= c THEN stepCol[s] + 1 ELSE stepCol[s]]
    /\ UNCHANGED <<lanes, steps, stepLane, lines, lineFrom, lineTo>>

\* edits::delete_column - removes steps in col c (and attached lines) and shifts > c left by 1
DeleteColumn(c) ==
    /\ c \in Cols
    /\ LET goneSteps == {s \in steps : stepCol[s] = c}
           goneLines == {e \in lines : lineFrom[e] \in goneSteps \/ lineTo[e] \in goneSteps}
       IN
       /\ steps' = steps \ goneSteps
       /\ stepLane' = [s \in StepIds |-> IF s \in goneSteps THEN None ELSE stepLane[s]]
       /\ stepCol' = [s \in StepIds |->
              IF s \in goneSteps THEN NoCol
              ELSE IF s \in steps /\ stepCol[s] > c THEN stepCol[s] - 1
              ELSE stepCol[s]]
       /\ lines' = lines \ goneLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineTo[e]]
       /\ UNCHANGED <<lanes>>

\* edits::add_line - guards u /= v and no duplicate directed (u, v)
AddLine(e, u, v) ==
    /\ e \in LineIds \ lines
    /\ u \in steps /\ v \in steps
    /\ u /= v
    /\ ~\E existing \in lines : lineFrom[existing] = u /\ lineTo[existing] = v
    /\ lines' = lines \cup {e}
    /\ lineFrom' = [lineFrom EXCEPT ![e] = u]
    /\ lineTo' = [lineTo EXCEPT ![e] = v]
    /\ UNCHANGED <<lanes, steps, stepLane, stepCol>>

\* edits::reconnect_line - guards u /= v and no duplicate directed (u, v) on another line
ReconnectLine(e, u, v) ==
    /\ e \in lines
    /\ u \in steps /\ v \in steps
    /\ u /= v
    /\ ~\E existing \in lines : existing /= e /\ lineFrom[existing] = u /\ lineTo[existing] = v
    /\ lineFrom' = [lineFrom EXCEPT ![e] = u]
    /\ lineTo' = [lineTo EXCEPT ![e] = v]
    /\ UNCHANGED <<lanes, steps, stepLane, stepCol, lines>>

\* edits::remove_items on a step - cascades to attached lines
RemoveStep(s) ==
    /\ s \in steps
    /\ LET removedLines == {e \in lines : lineFrom[e] = s \/ lineTo[e] = s} IN
       /\ steps' = steps \ {s}
       /\ stepLane' = [stepLane EXCEPT ![s] = None]
       /\ stepCol' = [stepCol EXCEPT ![s] = NoCol]
       /\ lines' = lines \ removedLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineTo[e]]
       /\ UNCHANGED <<lanes>>

\* edits::add_lane
AddLane(l) ==
    /\ l \in LaneIds \ lanes
    /\ lanes' = lanes \cup {l}
    /\ UNCHANGED <<steps, stepLane, stepCol, lines, lineFrom, lineTo>>

\* edits::remove_lane - guarded by Cardinality(lanes) > 1, cascades to lane steps and lines
RemoveLane(l) ==
    /\ l \in lanes
    /\ Cardinality(lanes) > 1
    /\ LET goneSteps == {s \in steps : stepLane[s] = l}
           goneLines == {e \in lines : lineFrom[e] \in goneSteps \/ lineTo[e] \in goneSteps}
       IN
       /\ lanes' = lanes \ {l}
       /\ steps' = steps \ goneSteps
       /\ stepLane' = [s \in StepIds |-> IF s \in goneSteps THEN None ELSE stepLane[s]]
       /\ stepCol' = [s \in StepIds |-> IF s \in goneSteps THEN NoCol ELSE stepCol[s]]
       /\ lines' = lines \ goneLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineTo[e]]

Next ==
    \/ \E s \in StepIds, l \in LaneIds, c \in Cols : PlaceStep(s, l, c)
    \/ \E s \in StepIds, l \in LaneIds, c \in Cols : MoveOrSwapStep(s, l, c)
    \/ \E c \in Cols : InsertColumn(c)
    \/ \E c \in Cols : DeleteColumn(c)
    \/ \E e \in LineIds, u, v \in StepIds : AddLine(e, u, v)
    \/ \E e \in LineIds, u, v \in StepIds : ReconnectLine(e, u, v)
    \/ \E s \in StepIds : RemoveStep(s)
    \/ \E l \in LaneIds : AddLane(l)
    \/ \E l \in LaneIds : RemoveLane(l)

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

TypeOK ==
    /\ lanes \subseteq LaneIds
    /\ steps \subseteq StepIds
    /\ lines \subseteq LineIds
    /\ stepLane \in [StepIds -> LaneIds \cup {None}]
    /\ stepCol \in [StepIds -> Cols \cup {NoCol}]
    /\ lineFrom \in [LineIds -> StepIds \cup {None}]
    /\ lineTo \in [LineIds -> StepIds \cup {None}]

AtLeastOneLane ==
    Cardinality(lanes) >= 1

ValidStepLanes ==
    \A s \in steps : stepLane[s] \in lanes /\ stepCol[s] \in Cols

UniqueOccupiedSlot ==
    \A s1, s2 \in steps :
        s1 /= s2 => ~(stepLane[s1] = stepLane[s2] /\ stepCol[s1] = stepCol[s2])

ValidLineEndpoints ==
    \A e \in lines : lineFrom[e] \in steps /\ lineTo[e] \in steps

NoSelfLoops ==
    \A e \in lines : lineFrom[e] /= lineTo[e]

NoDuplicateDirectedLines ==
    \A e1, e2 \in lines :
        e1 /= e2 => ~(lineFrom[e1] = lineFrom[e2] /\ lineTo[e1] = lineTo[e2])
====
