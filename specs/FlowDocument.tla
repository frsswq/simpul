---- MODULE FlowDocument ----
EXTENDS FiniteSets, Naturals

CONSTANTS LaneIds, StepIds, LineIds, MaxCol, MaxTrack

VARIABLES
    lanes,
    steps,
    stepLane,
    stepTrack,
    stepCol,
    lines,
    lineFrom,
    lineTo,
    lineHasVia

vars == <<lanes, steps, stepLane, stepTrack, stepCol, lines, lineFrom, lineTo, lineHasVia>>

None == "none"
NoPos == 99
Cols == 0..MaxCol
Tracks == 0..MaxTrack

Init ==
    /\ lanes = {"l1", "l2"}
    /\ steps = {"s1", "s2"}
    /\ stepLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE IF s = "s2" THEN "l2" ELSE None]
    /\ stepTrack = [s \in StepIds |-> IF s \in {"s1", "s2"} THEN 0 ELSE NoPos]
    /\ stepCol = [s \in StepIds |-> IF s = "s1" THEN 0 ELSE IF s = "s2" THEN 1 ELSE NoPos]
    /\ lines = {"e1"}
    /\ lineFrom = [e \in LineIds |-> IF e = "e1" THEN "s1" ELSE None]
    /\ lineTo = [e \in LineIds |-> IF e = "e1" THEN "s2" ELSE None]
    /\ lineHasVia = [e \in LineIds |-> FALSE]

SlotFree(l, t, c) ==
    ~\E s \in steps : stepLane[s] = l /\ stepTrack[s] = t /\ stepCol[s] = c

\* Pure model of edits::compact_lane_tracks: compresses occupied tracks per lane to 0..k-1
CompactTracks(nextSteps, nextLane, rawTrack) ==
    [s \in StepIds |->
        IF s \in nextSteps THEN
            Cardinality({t \in 0..(rawTrack[s] - 1) :
                \E u \in nextSteps : nextLane[u] = nextLane[s] /\ rawTrack[u] = t})
        ELSE
            NoPos]

\* Pure model of edits::reconcile_line_vias: keeps manual bends only on rigid endpoint shifts
RigidEndpointShift(e, nextLane, nextTrack, nextCol) ==
    LET u == lineFrom[e]
        v == lineTo[e]
    IN
    /\ nextLane[u] = stepLane[u]
    /\ nextLane[v] = stepLane[v]
    /\ nextTrack[u] + stepTrack[v] = nextTrack[v] + stepTrack[u]
    /\ nextCol[u] + stepCol[v] = nextCol[v] + stepCol[u]

ReconcileVia(keptLines, nextLane, nextTrack, nextCol) ==
    [e \in LineIds |->
        IF e \in keptLines /\ lineHasVia[e] /\ RigidEndpointShift(e, nextLane, nextTrack, nextCol)
        THEN TRUE
        ELSE FALSE]

\* edits::place_step - places a new step only into an unoccupied grid slot, with disjoint ID
PlaceStep(s, l, t, c) ==
    /\ s \in StepIds \ (steps \cup lines)
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ SlotFree(l, t, c)
    /\ LET nextSteps == steps \cup {s}
           nextLane == [stepLane EXCEPT ![s] = l]
           rawTrack == [stepTrack EXCEPT ![s] = t]
           nextTrack == CompactTracks(nextSteps, nextLane, rawTrack)
           nextCol == [stepCol EXCEPT ![s] = c]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lineHasVia' = ReconcileVia(lines, nextLane, nextTrack, nextCol)
       /\ UNCHANGED <<lanes, lines, lineFrom, lineTo>>

\* edits::place_step_in_new_track - opens insert_track inside lane (when tracks fit in MaxTrack)
PlaceStepInNewTrack(s, l, t, c) ==
    /\ s \in StepIds \ (steps \cup lines)
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ \A u \in steps : (stepLane[u] = l /\ stepTrack[u] >= t) => stepTrack[u] < MaxTrack
    /\ LET nextSteps == steps \cup {s}
           nextLane == [stepLane EXCEPT ![s] = l]
           rawTrack == [u \in StepIds |->
               IF u = s THEN t
               ELSE IF u \in steps /\ stepLane[u] = l /\ stepTrack[u] >= t THEN stepTrack[u] + 1
               ELSE stepTrack[u]]
           nextTrack == CompactTracks(nextSteps, nextLane, rawTrack)
           nextCol == [stepCol EXCEPT ![s] = c]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lineHasVia' = ReconcileVia(lines, nextLane, nextTrack, nextCol)
       /\ UNCHANGED <<lanes, lines, lineFrom, lineTo>>

\* edits::move_step_to_slot - moves to an empty slot or swaps with the occupying step
MoveOrSwapStep(s, l, t, c) ==
    /\ s \in steps
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ (stepLane[s] /= l \/ stepTrack[s] /= t \/ stepCol[s] /= c)
    /\ LET nextLane ==
               IF SlotFree(l, t, c) THEN
                   [stepLane EXCEPT ![s] = l]
               ELSE
                   LET other == CHOOSE u \in steps : stepLane[u] = l /\ stepTrack[u] = t /\ stepCol[u] = c IN
                   [stepLane EXCEPT ![s] = l, ![other] = stepLane[s]]
           rawTrack ==
               IF SlotFree(l, t, c) THEN
                   [stepTrack EXCEPT ![s] = t]
               ELSE
                   LET other == CHOOSE u \in steps : stepLane[u] = l /\ stepTrack[u] = t /\ stepCol[u] = c IN
                   [stepTrack EXCEPT ![s] = t, ![other] = stepTrack[s]]
           nextCol ==
               IF SlotFree(l, t, c) THEN
                   [stepCol EXCEPT ![s] = c]
               ELSE
                   LET other == CHOOSE u \in steps : stepLane[u] = l /\ stepTrack[u] = t /\ stepCol[u] = c IN
                   [stepCol EXCEPT ![s] = c, ![other] = stepCol[s]]
           nextTrack == CompactTracks(steps, nextLane, rawTrack)
       IN
       /\ stepLane' = nextLane
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lineHasVia' = ReconcileVia(lines, nextLane, nextTrack, nextCol)
       /\ UNCHANGED <<lanes, steps, lines, lineFrom, lineTo>>

\* edits::move_step_to_new_track - opens insert_track for other steps in lane, places s, compacts
MoveStepToNewTrack(s, l, t, c) ==
    /\ s \in steps
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ \A u \in steps : (u /= s /\ stepLane[u] = l /\ stepTrack[u] >= t) => stepTrack[u] < MaxTrack
    /\ LET nextLane == [stepLane EXCEPT ![s] = l]
           rawTrack == [u \in StepIds |->
               IF u = s THEN t
               ELSE IF u \in steps /\ stepLane[u] = l /\ stepTrack[u] >= t THEN stepTrack[u] + 1
               ELSE stepTrack[u]]
           nextTrack == CompactTracks(steps, nextLane, rawTrack)
           nextCol == [stepCol EXCEPT ![s] = c]
       IN
       /\ stepLane' = nextLane
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lineHasVia' = ReconcileVia(lines, nextLane, nextTrack, nextCol)
       /\ UNCHANGED <<lanes, steps, lines, lineFrom, lineTo>>

\* edits::insert_column - shifts all steps at col >= c right by 1 (guarded against MaxCol overflow)
InsertColumn(c) ==
    /\ c \in Cols
    /\ \A s \in steps : stepCol[s] >= c => stepCol[s] < MaxCol
    /\ LET nextCol == [s \in StepIds |->
               IF s \in steps /\ stepCol[s] >= c THEN stepCol[s] + 1 ELSE stepCol[s]]
       IN
       /\ stepCol' = nextCol
       /\ lineHasVia' = ReconcileVia(lines, stepLane, stepTrack, nextCol)
       /\ UNCHANGED <<lanes, steps, stepLane, stepTrack, lines, lineFrom, lineTo>>

\* edits::delete_column - removes steps in col c (and attached lines), shifts > c left, compacts tracks
DeleteColumn(c) ==
    /\ c \in Cols
    /\ LET goneSteps == {s \in steps : stepCol[s] = c}
           nextSteps == steps \ goneSteps
           goneLines == {e \in lines : lineFrom[e] \in goneSteps \/ lineTo[e] \in goneSteps}
           keptLines == lines \ goneLines
           nextLane == [s \in StepIds |-> IF s \in goneSteps THEN None ELSE stepLane[s]]
           nextTrack == CompactTracks(nextSteps, nextLane, stepTrack)
           nextCol == [s \in StepIds |->
               IF s \in goneSteps THEN NoPos
               ELSE IF s \in steps /\ stepCol[s] > c THEN stepCol[s] - 1
               ELSE stepCol[s]]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lines' = keptLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineTo[e]]
       /\ lineHasVia' = ReconcileVia(keptLines, nextLane, nextTrack, nextCol)
       /\ UNCHANGED <<lanes>>

\* edits::add_line - guards u /= v, disjoint ID from steps, and no duplicate directed (u, v)
AddLine(e, u, v) ==
    /\ e \in LineIds \ (lines \cup steps)
    /\ u \in steps /\ v \in steps
    /\ u /= v
    /\ ~\E existing \in lines : lineFrom[existing] = u /\ lineTo[existing] = v
    /\ lines' = lines \cup {e}
    /\ lineFrom' = [lineFrom EXCEPT ![e] = u]
    /\ lineTo' = [lineTo EXCEPT ![e] = v]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane, stepTrack, stepCol>>

\* edits::reconnect_line - guards u /= v, no duplicate directed (u, v), and clears manual bends
ReconnectLine(e, u, v) ==
    /\ e \in lines
    /\ u \in steps /\ v \in steps
    /\ u /= v
    /\ ~\E existing \in lines : existing /= e /\ lineFrom[existing] = u /\ lineTo[existing] = v
    /\ lineFrom' = [lineFrom EXCEPT ![e] = u]
    /\ lineTo' = [lineTo EXCEPT ![e] = v]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane, stepTrack, stepCol, lines>>

\* edits::set_line_via - records user-adjusted manual bends on an existing line
SetLineVia(e) ==
    /\ e \in lines
    /\ ~lineHasVia[e]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = TRUE]
    /\ UNCHANGED <<lanes, steps, stepLane, stepTrack, stepCol, lines, lineFrom, lineTo>>

\* edits::reset_line_via / reset_line_routing - clears manual bends on an existing line
ResetLineVia(e) ==
    /\ e \in lines
    /\ lineHasVia[e]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane, stepTrack, stepCol, lines, lineFrom, lineTo>>

\* edits::remove_items on a step - cascades to attached lines and compacts lane tracks
RemoveStep(s) ==
    /\ s \in steps
    /\ LET nextSteps == steps \ {s}
           removedLines == {e \in lines : lineFrom[e] = s \/ lineTo[e] = s}
           keptLines == lines \ removedLines
           nextLane == [stepLane EXCEPT ![s] = None]
           nextTrack == CompactTracks(nextSteps, nextLane, stepTrack)
           nextCol == [stepCol EXCEPT ![s] = NoPos]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lines' = keptLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineTo[e]]
       /\ lineHasVia' = ReconcileVia(keptLines, nextLane, nextTrack, nextCol)
       /\ UNCHANGED <<lanes>>

\* edits::add_lane
AddLane(l) ==
    /\ l \in LaneIds \ lanes
    /\ lanes' = lanes \cup {l}
    /\ UNCHANGED <<steps, stepLane, stepTrack, stepCol, lines, lineFrom, lineTo, lineHasVia>>

\* edits::remove_lane - guarded by Cardinality(lanes) > 1, cascades to lane steps and lines
RemoveLane(l) ==
    /\ l \in lanes
    /\ Cardinality(lanes) > 1
    /\ LET goneSteps == {s \in steps : stepLane[s] = l}
           nextSteps == steps \ goneSteps
           goneLines == {e \in lines : lineFrom[e] \in goneSteps \/ lineTo[e] \in goneSteps}
           keptLines == lines \ goneLines
           nextLane == [s \in StepIds |-> IF s \in goneSteps THEN None ELSE stepLane[s]]
           nextTrack == CompactTracks(nextSteps, nextLane, stepTrack)
           nextCol == [s \in StepIds |-> IF s \in goneSteps THEN NoPos ELSE stepCol[s]]
       IN
       /\ lanes' = lanes \ {l}
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lines' = keptLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineTo[e]]
       /\ lineHasVia' = ReconcileVia(keptLines, nextLane, nextTrack, nextCol)

Next ==
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : PlaceStep(s, l, t, c)
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : PlaceStepInNewTrack(s, l, t, c)
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : MoveOrSwapStep(s, l, t, c)
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : MoveStepToNewTrack(s, l, t, c)
    \/ \E c \in Cols : InsertColumn(c)
    \/ \E c \in Cols : DeleteColumn(c)
    \/ \E e \in LineIds, u, v \in StepIds : AddLine(e, u, v)
    \/ \E e \in LineIds, u, v \in StepIds : ReconnectLine(e, u, v)
    \/ \E e \in LineIds : SetLineVia(e)
    \/ \E e \in LineIds : ResetLineVia(e)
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
    /\ stepTrack \in [StepIds -> Tracks \cup {NoPos}]
    /\ stepCol \in [StepIds -> Cols \cup {NoPos}]
    /\ lineFrom \in [LineIds -> StepIds \cup {None}]
    /\ lineTo \in [LineIds -> StepIds \cup {None}]
    /\ lineHasVia \in [LineIds -> BOOLEAN]

AtLeastOneLane ==
    Cardinality(lanes) >= 1

DisjointStepLineIds ==
    steps \cap lines = {}

ValidStepLanes ==
    \A s \in steps : stepLane[s] \in lanes /\ stepTrack[s] \in Tracks /\ stepCol[s] \in Cols

UniqueOccupiedSlot ==
    \A s1, s2 \in steps :
        s1 /= s2 => ~(stepLane[s1] = stepLane[s2] /\ stepTrack[s1] = stepTrack[s2] /\ stepCol[s1] = stepCol[s2])

CompactLaneTracks ==
    \A s \in steps :
        stepTrack[s] > 0 =>
            \E u \in steps : stepLane[u] = stepLane[s] /\ stepTrack[u] = stepTrack[s] - 1

ValidLineEndpoints ==
    \A e \in lines : lineFrom[e] \in steps /\ lineTo[e] \in steps

NoSelfLoops ==
    \A e \in lines : lineFrom[e] /= lineTo[e]

NoDuplicateDirectedLines ==
    \A e1, e2 \in lines :
        e1 /= e2 => ~(lineFrom[e1] = lineFrom[e2] /\ lineTo[e1] = lineTo[e2])

ValidLineVia ==
    \A e \in LineIds : lineHasVia[e] => e \in lines
====
