---- MODULE FlowDocument ----
EXTENDS FiniteSets, Naturals

CONSTANTS LaneIds, StepIds, LineIds, MaxCol, MaxTrack

VARIABLES
    lanes,
    steps,
    stepLane,
    stepEndLane,
    stepTrack,
    stepCol,
    lines,
    lineFrom,
    lineTo,
    lineHasVia

vars == <<lanes, steps, stepLane, stepEndLane, stepTrack, stepCol, lines, lineFrom, lineTo, lineHasVia>>

None == "none"
NoPos == 99
Cols == 0..MaxCol
Tracks == 0..MaxTrack

LaneRank(l) == IF l = "l1" THEN 1 ELSE 2

IntervalOverlaps(l1, e1, t1, l2, e2, t2) ==
    LET r1Lo == LaneRank(l1)
        r1Hi == IF e1 = None THEN r1Lo ELSE LaneRank(e1)
        t1Hi == IF e1 = None THEN t1 ELSE 0
        r2Lo == LaneRank(l2)
        r2Hi == IF e2 = None THEN r2Lo ELSE LaneRank(e2)
        t2Hi == IF e2 = None THEN t2 ELSE 0
        le1 == (r1Lo < r2Hi) \/ (r1Lo = r2Hi /\ t1 <= t2Hi)
        le2 == (r2Lo < r1Hi) \/ (r2Lo = r1Hi /\ t2 <= t1Hi)
    IN le1 /\ le2

Init ==
    /\ lanes = {"l1", "l2"}
    /\ steps = {"s1", "s2"}
    /\ stepLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE IF s = "s2" THEN "l2" ELSE None]
    /\ stepEndLane = [s \in StepIds |-> None]
    /\ stepTrack = [s \in StepIds |-> IF s \in {"s1", "s2"} THEN 0 ELSE NoPos]
    /\ stepCol = [s \in StepIds |-> IF s = "s1" THEN 0 ELSE IF s = "s2" THEN 1 ELSE NoPos]
    /\ lines = {"e1"}
    /\ lineFrom = [e \in LineIds |-> IF e = "e1" THEN "s1" ELSE None]
    /\ lineTo = [e \in LineIds |-> IF e = "e1" THEN "s2" ELSE None]
    /\ lineHasVia = [e \in LineIds |-> FALSE]

SpanFree(l, endL, t, c, ignore) ==
    ~\E u \in steps \ ignore :
        stepCol[u] = c /\ IntervalOverlaps(l, endL, t, stepLane[u], stepEndLane[u], stepTrack[u])

SlotFree(l, t, c) ==
    SpanFree(l, None, t, c, {})

\* Pure model of edits::compact_lane_tracks: compresses occupied tracks per lane to 0..k-1
\* (including track 0 of end_lane occupied by cross-lane steps).
LaneUsesTrack(nextSteps, nextLane, nextEnd, rawTrack, l, t) ==
    \E u \in nextSteps :
        (nextLane[u] = l /\ rawTrack[u] = t) \/ (nextEnd[u] = l /\ t = 0)

CompactTracks(nextSteps, nextLane, nextEnd, rawTrack) ==
    [s \in StepIds |->
        IF s \in nextSteps THEN
            Cardinality({t \in 0..(rawTrack[s] - 1) :
                LaneUsesTrack(nextSteps, nextLane, nextEnd, rawTrack, nextLane[s], t)})
        ELSE
            NoPos]

\* Pure model of edits::reconcile_line_vias: keeps manual bends only on rigid endpoint shifts
RigidEndpointShift(e, nextLane, nextEndLane, nextTrack, nextCol) ==
    LET u == lineFrom[e]
        v == lineTo[e]
    IN
    /\ nextLane[u] = stepLane[u]
    /\ nextLane[v] = stepLane[v]
    /\ nextEndLane[u] = stepEndLane[u]
    /\ nextEndLane[v] = stepEndLane[v]
    /\ nextTrack[u] + stepTrack[v] = nextTrack[v] + stepTrack[u]
    /\ nextCol[u] + stepCol[v] = nextCol[v] + stepCol[u]

ReconcileVia(keptLines, nextLane, nextEndLane, nextTrack, nextCol) ==
    [e \in LineIds |->
        IF e \in keptLines /\ lineHasVia[e] /\ RigidEndpointShift(e, nextLane, nextEndLane, nextTrack, nextCol)
        THEN TRUE
        ELSE FALSE]

\* edits::place_step - places a new single-lane step only into an unoccupied grid slot
PlaceStep(s, l, t, c) ==
    /\ s \in StepIds \ (steps \cup lines)
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ SlotFree(l, t, c)
    /\ LET nextSteps == steps \cup {s}
           nextLane == [stepLane EXCEPT ![s] = l]
           nextEnd == [stepEndLane EXCEPT ![s] = None]
           rawTrack == [stepTrack EXCEPT ![s] = t]
           nextTrack == CompactTracks(nextSteps, nextLane, nextEnd, rawTrack)
           nextCol == [stepCol EXCEPT ![s] = c]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEnd
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lineHasVia' = ReconcileVia(lines, nextLane, nextEnd, nextTrack, nextCol)
       /\ UNCHANGED <<lanes, lines, lineFrom, lineTo>>

\* edits::place_step_in_new_track - opens insert_track inside lane (when tracks fit and no span conflict)
PlaceStepInNewTrack(s, l, t, c) ==
    /\ s \in StepIds \ (steps \cup lines)
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ \A u \in steps : (stepLane[u] = l /\ stepTrack[u] >= t) => stepTrack[u] < MaxTrack
    /\ LET shiftedTrack == [u \in StepIds |->
               IF u \in steps /\ stepLane[u] = l /\ stepTrack[u] >= t THEN stepTrack[u] + 1
               ELSE stepTrack[u]]
       IN
       /\ ~\E u \in steps :
              stepCol[u] = c /\ IntervalOverlaps(l, None, t, stepLane[u], stepEndLane[u], shiftedTrack[u])
       /\ LET nextSteps == steps \cup {s}
              nextLane == [stepLane EXCEPT ![s] = l]
              nextEnd == [stepEndLane EXCEPT ![s] = None]
              rawTrack == [shiftedTrack EXCEPT ![s] = t]
              nextTrack == CompactTracks(nextSteps, nextLane, nextEnd, rawTrack)
              nextCol == [stepCol EXCEPT ![s] = c]
          IN
          /\ steps' = nextSteps
          /\ stepLane' = nextLane
          /\ stepEndLane' = nextEnd
          /\ stepTrack' = nextTrack
          /\ stepCol' = nextCol
          /\ lineHasVia' = ReconcileVia(lines, nextLane, nextEnd, nextTrack, nextCol)
          /\ UNCHANGED <<lanes, lines, lineFrom, lineTo>>

\* edits::set_step_end_lane - expands or collapses a step's downward contiguous lane span
SetStepEndLane(s, endL) ==
    /\ s \in steps
    /\ endL \in lanes \cup {None}
    /\ stepEndLane[s] /= endL
    /\ (endL /= None => LaneRank(endL) > LaneRank(stepLane[s]))
    /\ SpanFree(stepLane[s], endL, stepTrack[s], stepCol[s], {s})
    /\ LET nextEnd == [stepEndLane EXCEPT ![s] = endL]
           nextTrack == CompactTracks(steps, stepLane, nextEnd, stepTrack)
       IN
       /\ stepEndLane' = nextEnd
       /\ stepTrack' = nextTrack
       /\ lineHasVia' = ReconcileVia(lines, stepLane, nextEnd, nextTrack, stepCol)
       /\ UNCHANGED <<lanes, steps, stepLane, stepCol, lines, lineFrom, lineTo>>

\* edits::move_step_to_slot - moves (preserving or clamping span) or swaps two single-lane steps
MoveOrSwapStep(s, l, t, c) ==
    /\ s \in steps
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ (stepLane[s] /= l \/ stepTrack[s] /= t \/ stepCol[s] /= c)
    /\ LET exactSingleOcc == {u \in steps \ {s} :
               stepLane[u] = l /\ stepTrack[u] = t /\ stepCol[u] = c /\ stepEndLane[u] = None}
           isSwap == stepEndLane[s] = None /\ exactSingleOcc /= {}
           targetEnd == IF stepEndLane[s] /= None /\ l = "l1" /\ "l2" \in lanes THEN "l2" ELSE None
       IN
       /\ (isSwap \/ SpanFree(l, targetEnd, t, c, {s}))
       /\ LET nextLane ==
                  IF ~isSwap THEN
                      [stepLane EXCEPT ![s] = l]
                  ELSE
                      LET other == CHOOSE u \in exactSingleOcc : TRUE IN
                      [stepLane EXCEPT ![s] = l, ![other] = stepLane[s]]
              nextEnd ==
                  IF ~isSwap THEN
                      [stepEndLane EXCEPT ![s] = targetEnd]
                  ELSE
                      stepEndLane
              rawTrack ==
                  IF ~isSwap THEN
                      [stepTrack EXCEPT ![s] = t]
                  ELSE
                      LET other == CHOOSE u \in exactSingleOcc : TRUE IN
                      [stepTrack EXCEPT ![s] = t, ![other] = stepTrack[s]]
              nextCol ==
                  IF ~isSwap THEN
                      [stepCol EXCEPT ![s] = c]
                  ELSE
                      LET other == CHOOSE u \in exactSingleOcc : TRUE IN
                      [stepCol EXCEPT ![s] = c, ![other] = stepCol[s]]
              nextTrack == CompactTracks(steps, nextLane, nextEnd, rawTrack)
          IN
          /\ stepLane' = nextLane
          /\ stepEndLane' = nextEnd
          /\ stepTrack' = nextTrack
          /\ stepCol' = nextCol
          /\ lineHasVia' = ReconcileVia(lines, nextLane, nextEnd, nextTrack, nextCol)
          /\ UNCHANGED <<lanes, steps, lines, lineFrom, lineTo>>

\* edits::move_step_to_new_track - opens insert_track for other steps in lane, places s (single-lane), compacts
MoveStepToNewTrack(s, l, t, c) ==
    /\ s \in steps
    /\ l \in lanes
    /\ t \in Tracks
    /\ c \in Cols
    /\ \A u \in steps : (u /= s /\ stepLane[u] = l /\ stepTrack[u] >= t) => stepTrack[u] < MaxTrack
    /\ LET shiftedTrack == [u \in StepIds |->
               IF u /= s /\ u \in steps /\ stepLane[u] = l /\ stepTrack[u] >= t THEN stepTrack[u] + 1
               ELSE stepTrack[u]]
       IN
       /\ ~\E u \in steps \ {s} :
              stepCol[u] = c /\ IntervalOverlaps(l, None, t, stepLane[u], stepEndLane[u], shiftedTrack[u])
       /\ LET nextLane == [stepLane EXCEPT ![s] = l]
              nextEnd == [stepEndLane EXCEPT ![s] = None]
              rawTrack == [shiftedTrack EXCEPT ![s] = t]
              nextTrack == CompactTracks(steps, nextLane, nextEnd, rawTrack)
              nextCol == [stepCol EXCEPT ![s] = c]
          IN
          /\ stepLane' = nextLane
          /\ stepEndLane' = nextEnd
          /\ stepTrack' = nextTrack
          /\ stepCol' = nextCol
          /\ lineHasVia' = ReconcileVia(lines, nextLane, nextEnd, nextTrack, nextCol)
          /\ UNCHANGED <<lanes, steps, lines, lineFrom, lineTo>>

\* edits::insert_column - shifts all steps at col >= c right by 1 (guarded against MaxCol overflow)
InsertColumn(c) ==
    /\ c \in Cols
    /\ \A s \in steps : stepCol[s] >= c => stepCol[s] < MaxCol
    /\ LET nextCol == [s \in StepIds |->
               IF s \in steps /\ stepCol[s] >= c THEN stepCol[s] + 1 ELSE stepCol[s]]
       IN
       /\ stepCol' = nextCol
       /\ lineHasVia' = ReconcileVia(lines, stepLane, stepEndLane, stepTrack, nextCol)
       /\ UNCHANGED <<lanes, steps, stepLane, stepEndLane, stepTrack, lines, lineFrom, lineTo>>

\* edits::delete_column - removes steps in col c (and attached lines), shifts > c left, compacts tracks
DeleteColumn(c) ==
    /\ c \in Cols
    /\ LET goneSteps == {s \in steps : stepCol[s] = c}
           nextSteps == steps \ goneSteps
           goneLines == {e \in lines : lineFrom[e] \in goneSteps \/ lineTo[e] \in goneSteps}
           keptLines == lines \ goneLines
           nextLane == [s \in StepIds |-> IF s \in goneSteps THEN None ELSE stepLane[s]]
           nextEnd == [s \in StepIds |-> IF s \in goneSteps THEN None ELSE stepEndLane[s]]
           nextTrack == CompactTracks(nextSteps, nextLane, nextEnd, stepTrack)
           nextCol == [s \in StepIds |->
               IF s \in goneSteps THEN NoPos
               ELSE IF s \in steps /\ stepCol[s] > c THEN stepCol[s] - 1
               ELSE stepCol[s]]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEnd
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lines' = keptLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineTo[e]]
       /\ lineHasVia' = ReconcileVia(keptLines, nextLane, nextEnd, nextTrack, nextCol)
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
    /\ UNCHANGED <<lanes, steps, stepLane, stepEndLane, stepTrack, stepCol>>

\* edits::reconnect_line - guards u /= v, no duplicate directed (u, v), and clears manual bends
ReconnectLine(e, u, v) ==
    /\ e \in lines
    /\ u \in steps /\ v \in steps
    /\ u /= v
    /\ ~\E existing \in lines : existing /= e /\ lineFrom[existing] = u /\ lineTo[existing] = v
    /\ lineFrom' = [lineFrom EXCEPT ![e] = u]
    /\ lineTo' = [lineTo EXCEPT ![e] = v]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane, stepEndLane, stepTrack, stepCol, lines>>

\* edits::set_line_via - records user-adjusted manual bends on an existing line
SetLineVia(e) ==
    /\ e \in lines
    /\ ~lineHasVia[e]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = TRUE]
    /\ UNCHANGED <<lanes, steps, stepLane, stepEndLane, stepTrack, stepCol, lines, lineFrom, lineTo>>

\* edits::reset_line_via / reset_line_routing - clears manual bends on an existing line
ResetLineVia(e) ==
    /\ e \in lines
    /\ lineHasVia[e]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane, stepEndLane, stepTrack, stepCol, lines, lineFrom, lineTo>>

\* edits::remove_items on a step - cascades to attached lines and compacts lane tracks
RemoveStep(s) ==
    /\ s \in steps
    /\ LET nextSteps == steps \ {s}
           removedLines == {e \in lines : lineFrom[e] = s \/ lineTo[e] = s}
           keptLines == lines \ removedLines
           nextLane == [stepLane EXCEPT ![s] = None]
           nextEnd == [stepEndLane EXCEPT ![s] = None]
           nextTrack == CompactTracks(nextSteps, nextLane, nextEnd, stepTrack)
           nextCol == [stepCol EXCEPT ![s] = NoPos]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEnd
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lines' = keptLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineTo[e]]
       /\ lineHasVia' = ReconcileVia(keptLines, nextLane, nextEnd, nextTrack, nextCol)
       /\ UNCHANGED <<lanes>>

\* edits::add_lane
AddLane(l) ==
    /\ l \in LaneIds \ lanes
    /\ lanes' = lanes \cup {l}
    /\ UNCHANGED <<steps, stepLane, stepEndLane, stepTrack, stepCol, lines, lineFrom, lineTo, lineHasVia>>

\* edits::remove_lane - deletes single-lane steps in l; shrinks multi-lane steps spanning l
RemoveLane(l) ==
    /\ l \in lanes
    /\ Cardinality(lanes) > 1
    /\ LET goneSteps == {s \in steps : stepLane[s] = l /\ stepEndLane[s] = None}
           nextSteps == steps \ goneSteps
           goneLines == {e \in lines : lineFrom[e] \in goneSteps \/ lineTo[e] \in goneSteps}
           keptLines == lines \ goneLines
           nextLane == [s \in StepIds |->
               IF s \in goneSteps THEN None
               ELSE IF s \in steps /\ stepLane[s] = l /\ stepEndLane[s] /= None THEN stepEndLane[s]
               ELSE stepLane[s]]
           nextEnd == [s \in StepIds |->
               IF s \in goneSteps THEN None
               ELSE IF s \in steps /\ (stepLane[s] = l \/ stepEndLane[s] = l) THEN None
               ELSE stepEndLane[s]]
           rawTrack == [s \in StepIds |->
               IF s \in goneSteps THEN NoPos
               ELSE IF s \in steps /\ stepLane[s] = l /\ stepEndLane[s] /= None THEN 0
               ELSE stepTrack[s]]
           nextTrack == CompactTracks(nextSteps, nextLane, nextEnd, rawTrack)
           nextCol == [s \in StepIds |-> IF s \in goneSteps THEN NoPos ELSE stepCol[s]]
       IN
       /\ lanes' = lanes \ {l}
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEnd
       /\ stepTrack' = nextTrack
       /\ stepCol' = nextCol
       /\ lines' = keptLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineTo[e]]
       /\ lineHasVia' = ReconcileVia(keptLines, nextLane, nextEnd, nextTrack, nextCol)

Next ==
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : PlaceStep(s, l, t, c)
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : PlaceStepInNewTrack(s, l, t, c)
    \/ \E s \in StepIds, endL \in LaneIds \cup {None} : SetStepEndLane(s, endL)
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
    /\ stepEndLane \in [StepIds -> LaneIds \cup {None}]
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

ValidStepEndLanes ==
    /\ \A s \in StepIds \ steps : stepEndLane[s] = None
    /\ \A s \in steps :
           stepEndLane[s] /= None =>
               (stepEndLane[s] \in lanes /\ LaneRank(stepEndLane[s]) > LaneRank(stepLane[s]))

UniqueOccupiedSlot ==
    \A s1, s2 \in steps :
        s1 /= s2 => ~(stepLane[s1] = stepLane[s2] /\ stepTrack[s1] = stepTrack[s2] /\ stepCol[s1] = stepCol[s2])

NoCrossLaneColumnCollision ==
    \A s1, s2 \in steps :
        (s1 /= s2 /\ stepCol[s1] = stepCol[s2]) =>
            ~IntervalOverlaps(stepLane[s1], stepEndLane[s1], stepTrack[s1],
                              stepLane[s2], stepEndLane[s2], stepTrack[s2])

CompactLaneTracks ==
    \A s \in steps :
        stepTrack[s] > 0 =>
            LaneUsesTrack(steps, stepLane, stepEndLane, stepTrack, stepLane[s], stepTrack[s] - 1)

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
