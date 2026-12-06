---- MODULE MultiLaneGrid ----
EXTENDS FiniteSets, Naturals, Sequences

CONSTANTS LaneIds, StepIds, MaxCol, MaxTrack

VARIABLES
    laneSeq,
    steps,
    stepLane,
    stepTrack,
    stepEndLane,
    stepEndTrack,
    stepCol,
    rowGaps

vars == <<laneSeq, steps, stepLane, stepTrack, stepEndLane, stepEndTrack, stepCol, rowGaps>>

None == "none"
NoPos == 99
Cols == 0..MaxCol
Tracks == 0..MaxTrack

LaneSet(seq) == {seq[i] : i \in 1..Len(seq)}

LaneIdx(seq, l) == CHOOSE i \in 1..Len(seq) : seq[i] = l

\* Closed vertical interval comparison on (laneIdx, track) pairs.
PairLe(r1, t1, r2, t2) == (r1 < r2) \/ (r1 = r2 /\ t1 <= t2)

IntervalOverlaps(seq, l1, t1, el1, et1, l2, t2, el2, et2) ==
    LET r1Lo == LaneIdx(seq, l1)
        r1Hi == LaneIdx(seq, el1)
        r2Lo == LaneIdx(seq, l2)
        r2Hi == LaneIdx(seq, el2)
    IN PairLe(r1Lo, t1, r2Hi, et2) /\ PairLe(r2Lo, t2, r1Hi, et1)

\* True iff track t in lane l is occupied by some step in nextSteps
\* (matches crates/flow-core/src/model/invariants.rs & edits/lanes.rs).
LaneUsesTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, l, t) ==
    \E u \in nextSteps :
        \/ (sEndLane[u] = sLane[u] /\ sLane[u] = l /\ t >= sTrack[u] /\ t <= sEndTrack[u])
        \/ (sEndLane[u] /= sLane[u] /\ sLane[u] = l /\ sTrack[u] = t)
        \/ (sEndLane[u] /= sLane[u] /\ sEndLane[u] = l /\ t <= sEndTrack[u])

\* Max occupied track in lane l (0 if lane has no occupied tracks).
MaxLaneTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, l) ==
    LET used == {t \in Tracks : LaneUsesTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, l, t)}
    IN IF used = {} THEN 0 ELSE CHOOSE m \in used : \A x \in used : x <= m

\* Remap a track index in lane l after compacting empty tracks.
RemapTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, l, rawT) ==
    Cardinality({t \in 0..(rawT - 1) :
        LaneUsesTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, l, t)})

CompactStartTracks(nextSteps, sLane, sTrack, sEndLane, sEndTrack) ==
    [s \in StepIds |->
        IF s \in nextSteps THEN
            RemapTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, sLane[s], sTrack[s])
        ELSE
            NoPos]

CompactEndTracks(nextSteps, sLane, sTrack, sEndLane, sEndTrack) ==
    [s \in StepIds |->
        IF s \in nextSteps THEN
            RemapTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, sEndLane[s], sEndTrack[s])
        ELSE
            NoPos]

PruneRowGaps(seq, nextSteps, sLane, sTrack, sEndLane, sEndTrack, rawGaps) ==
    {pair \in rawGaps :
        /\ pair[1] \in LaneSet(seq)
        /\ pair[2] <= MaxLaneTrack(nextSteps, sLane, sTrack, sEndLane, sEndTrack, pair[1])}

RemapAndPruneRowGaps(seq, nextSteps, sLane, rawTrack, sEndLane, rawEndTrack, rawGaps) ==
    LET remapped == {<<pair[1], RemapTrack(nextSteps, sLane, rawTrack, sEndLane, rawEndTrack, pair[1], pair[2])>> :
            pair \in {p \in rawGaps :
                p[1] \in LaneSet(seq) /\
                LaneUsesTrack(nextSteps, sLane, rawTrack, sEndLane, rawEndTrack, p[1], p[2])}}
        cTrack == CompactStartTracks(nextSteps, sLane, rawTrack, sEndLane, rawEndTrack)
        cEndTrack == CompactEndTracks(nextSteps, sLane, rawTrack, sEndLane, rawEndTrack)
    IN PruneRowGaps(seq, nextSteps, sLane, cTrack, sEndLane, cEndTrack, remapped)

SpanFree(seq, st, sLane, sTrack, sEndLane, sEndTrack, sCol, l, t, el, et, c, ignore) ==
    /\ l \in LaneSet(seq)
    /\ el \in LaneSet(seq)
    /\ PairLe(LaneIdx(seq, l), t, LaneIdx(seq, el), et)
    /\ ~\E u \in st \ ignore :
           sCol[u] = c /\ IntervalOverlaps(seq, l, t, el, et, sLane[u], sTrack[u], sEndLane[u], sEndTrack[u])

\* Sequence helpers for lane insert/remove/reorder.
RemoveAt(seq, pos) ==
    [i \in 1..(Len(seq) - 1) |-> IF i < pos THEN seq[i] ELSE seq[i + 1]]

InsertAt(seq, pos, elem) ==
    [i \in 1..(Len(seq) + 1) |->
        IF i < pos THEN seq[i]
        ELSE IF i = pos THEN elem
        ELSE seq[i - 1]]

MoveLaneTo(seq, fromPos, toPos) ==
    InsertAt(RemoveAt(seq, fromPos), toPos, seq[fromPos])

Init ==
    /\ laneSeq = <<"l1", "l2">>
    /\ steps = {"s1"}
    /\ stepLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE None]
    /\ stepTrack = [s \in StepIds |-> IF s = "s1" THEN 0 ELSE NoPos]
    /\ stepEndLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE None]
    /\ stepEndTrack = [s \in StepIds |-> IF s = "s1" THEN 0 ELSE NoPos]
    /\ stepCol = [s \in StepIds |-> IF s = "s1" THEN 0 ELSE NoPos]
    /\ rowGaps = {}

\* 1. PlaceStep(s, l, t, c)
PlaceStep(s, l, t, c) ==
    /\ s \in StepIds \ steps
    /\ l \in LaneSet(laneSeq)
    /\ t \in Tracks
    /\ c \in Cols
    /\ SpanFree(laneSeq, steps, stepLane, stepTrack, stepEndLane, stepEndTrack, stepCol, l, t, l, t, c, {})
    /\ LET nextSteps == steps \cup {s}
           nextLane == [stepLane EXCEPT ![s] = l]
           nextEndLane == [stepEndLane EXCEPT ![s] = l]
           rawTrack == [stepTrack EXCEPT ![s] = t]
           rawEndTrack == [stepEndTrack EXCEPT ![s] = t]
           nextCol == [stepCol EXCEPT ![s] = c]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEndLane
       /\ stepTrack' = CompactStartTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepEndTrack' = CompactEndTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepCol' = nextCol
       /\ rowGaps' = RemapAndPruneRowGaps(laneSeq, nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack, rowGaps)
       /\ UNCHANGED <<laneSeq>>

\* 2. PlaceStepInNewTrack(s, l, t, c) - shifts start and end tracks in lane l (matching edits/grid.rs)
PlaceStepInNewTrack(s, l, t, c) ==
    /\ s \in StepIds \ steps
    /\ l \in LaneSet(laneSeq)
    /\ t \in Tracks
    /\ c \in Cols
    /\ \A u \in steps :
           ((stepLane[u] = l /\ stepTrack[u] >= t) => stepTrack[u] < MaxTrack)
        /\ ((stepEndLane[u] = l /\ stepEndTrack[u] >= t) => stepEndTrack[u] < MaxTrack)
    /\ LET shTrack == [u \in StepIds |->
               IF u \in steps /\ stepLane[u] = l /\ stepTrack[u] >= t THEN stepTrack[u] + 1
               ELSE stepTrack[u]]
           shEndTrack == [u \in StepIds |->
               IF u \in steps /\ stepEndLane[u] = l /\ stepEndTrack[u] >= t THEN stepEndTrack[u] + 1
               ELSE stepEndTrack[u]]
       IN
       /\ SpanFree(laneSeq, steps, stepLane, shTrack, stepEndLane, shEndTrack, stepCol, l, t, l, t, c, {})
       /\ LET nextSteps == steps \cup {s}
              nextLane == [stepLane EXCEPT ![s] = l]
              nextEndLane == [stepEndLane EXCEPT ![s] = l]
              rawTrack == [shTrack EXCEPT ![s] = t]
              rawEndTrack == [shEndTrack EXCEPT ![s] = t]
              nextCol == [stepCol EXCEPT ![s] = c]
              shGaps == {IF p[1] = l /\ p[2] >= t THEN <<p[1], p[2] + 1>> ELSE p :
                  p \in {g \in rowGaps : ~(g[1] = l /\ g[2] >= t /\ g[2] = MaxTrack)}}
          IN
          /\ steps' = nextSteps
          /\ stepLane' = nextLane
          /\ stepEndLane' = nextEndLane
          /\ stepTrack' = CompactStartTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
          /\ stepEndTrack' = CompactEndTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
          /\ stepCol' = nextCol
          /\ rowGaps' = RemapAndPruneRowGaps(laneSeq, nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack, shGaps)
          /\ UNCHANGED <<laneSeq>>

\* 3. SetStepRowSpan(s, startL, startT, endL, endT) - exact row-level span (same-lane or partial/full cross-lane)
SetStepRowSpan(s, startL, startT, endL, endT) ==
    /\ s \in steps
    /\ startL \in LaneSet(laneSeq)
    /\ endL \in LaneSet(laneSeq)
    /\ startT \in Tracks
    /\ endT \in Tracks
    /\ startT <= MaxLaneTrack(steps, stepLane, stepTrack, stepEndLane, stepEndTrack, startL)
    /\ endT <= MaxLaneTrack(steps, stepLane, stepTrack, stepEndLane, stepEndTrack, endL)
    /\ (stepLane[s] /= startL \/ stepTrack[s] /= startT \/ stepEndLane[s] /= endL \/ stepEndTrack[s] /= endT)
    /\ SpanFree(laneSeq, steps, stepLane, stepTrack, stepEndLane, stepEndTrack, stepCol, startL, startT, endL, endT, stepCol[s], {s})
    /\ LET nextLane == [stepLane EXCEPT ![s] = startL]
           rawTrack == [stepTrack EXCEPT ![s] = startT]
           nextEndLane == [stepEndLane EXCEPT ![s] = endL]
           rawEndTrack == [stepEndTrack EXCEPT ![s] = endT]
       IN
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEndLane
       /\ stepTrack' = CompactStartTracks(steps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepEndTrack' = CompactEndTracks(steps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ rowGaps' = RemapAndPruneRowGaps(laneSeq, steps, nextLane, rawTrack, nextEndLane, rawEndTrack, rowGaps)
       /\ UNCHANGED <<laneSeq, steps, stepCol>>

\* 4. MoveOrSwapStep(s, l, t, c) - preserves same-lane/cross-lane span or swaps single-row steps
MoveOrSwapStep(s, l, t, c) ==
    /\ s \in steps
    /\ l \in LaneSet(laneSeq)
    /\ t \in Tracks
    /\ c \in Cols
    /\ (stepLane[s] /= l \/ stepTrack[s] /= t \/ stepCol[s] /= c)
    /\ LET isMulti == stepEndLane[s] /= stepLane[s] \/ stepEndTrack[s] /= stepTrack[s]
           exactSingle == {u \in steps \ {s} :
               stepLane[u] = l /\ stepTrack[u] = t /\ stepCol[u] = c
               /\ stepEndLane[u] = stepLane[u] /\ stepEndTrack[u] = stepTrack[u]}
           isSwap == ~isMulti /\ exactSingle /= {}
           srcSpanL == LaneIdx(laneSeq, stepEndLane[s]) - LaneIdx(laneSeq, stepLane[s])
           targetLIdx == LaneIdx(laneSeq, l)
           clampedEndIdx == IF targetLIdx + srcSpanL <= Len(laneSeq) THEN targetLIdx + srcSpanL ELSE Len(laneSeq)
           candEndL == IF srcSpanL > 0 THEN laneSeq[clampedEndIdx] ELSE l
           candEndT ==
               IF srcSpanL > 0 THEN
                   IF candEndL /= l THEN stepEndTrack[s] ELSE t
               ELSE IF stepEndTrack[s] > stepTrack[s] THEN
                   LET d == stepEndTrack[s] - stepTrack[s]
                   IN IF t + d <= MaxTrack THEN t + d ELSE t
               ELSE t
       IN
       /\ (isSwap \/ SpanFree(laneSeq, steps, stepLane, stepTrack, stepEndLane, stepEndTrack, stepCol, l, t, candEndL, candEndT, c, {s}))
       /\ LET nextLane ==
                  IF ~isSwap THEN [stepLane EXCEPT ![s] = l]
                  ELSE LET other == CHOOSE u \in exactSingle : TRUE
                       IN [stepLane EXCEPT ![s] = l, ![other] = stepLane[s]]
              nextEndLane ==
                  IF ~isSwap THEN [stepEndLane EXCEPT ![s] = candEndL]
                  ELSE LET other == CHOOSE u \in exactSingle : TRUE
                       IN [stepEndLane EXCEPT ![s] = l, ![other] = stepLane[s]]
              rawTrack ==
                  IF ~isSwap THEN [stepTrack EXCEPT ![s] = t]
                  ELSE LET other == CHOOSE u \in exactSingle : TRUE
                       IN [stepTrack EXCEPT ![s] = t, ![other] = stepTrack[s]]
              rawEndTrack ==
                  IF ~isSwap THEN [stepEndTrack EXCEPT ![s] = candEndT]
                  ELSE LET other == CHOOSE u \in exactSingle : TRUE
                       IN [stepEndTrack EXCEPT ![s] = t, ![other] = stepTrack[s]]
              nextCol ==
                  IF ~isSwap THEN [stepCol EXCEPT ![s] = c]
                  ELSE LET other == CHOOSE u \in exactSingle : TRUE
                       IN [stepCol EXCEPT ![s] = c, ![other] = stepCol[s]]
          IN
          /\ stepLane' = nextLane
          /\ stepEndLane' = nextEndLane
          /\ stepTrack' = CompactStartTracks(steps, nextLane, rawTrack, nextEndLane, rawEndTrack)
          /\ stepEndTrack' = CompactEndTracks(steps, nextLane, rawTrack, nextEndLane, rawEndTrack)
          /\ stepCol' = nextCol
          /\ rowGaps' = RemapAndPruneRowGaps(laneSeq, steps, nextLane, rawTrack, nextEndLane, rawEndTrack, rowGaps)
          /\ UNCHANGED <<laneSeq, steps>>

\* 5. MoveStepToNewTrack(s, l, t, c)
MoveStepToNewTrack(s, l, t, c) ==
    /\ s \in steps
    /\ l \in LaneSet(laneSeq)
    /\ t \in Tracks
    /\ c \in Cols
    /\ \A u \in steps \ {s} :
           ((stepLane[u] = l /\ stepTrack[u] >= t) => stepTrack[u] < MaxTrack)
        /\ ((stepEndLane[u] = l /\ stepEndTrack[u] >= t) => stepEndTrack[u] < MaxTrack)
    /\ LET shTrack == [u \in StepIds |->
               IF u \in steps \ {s} /\ stepLane[u] = l /\ stepTrack[u] >= t THEN stepTrack[u] + 1
               ELSE stepTrack[u]]
           shEndTrack == [u \in StepIds |->
               IF u \in steps \ {s} /\ stepEndLane[u] = l /\ stepEndTrack[u] >= t THEN stepEndTrack[u] + 1
               ELSE stepEndTrack[u]]
           srcSpanL == LaneIdx(laneSeq, stepEndLane[s]) - LaneIdx(laneSeq, stepLane[s])
           targetLIdx == LaneIdx(laneSeq, l)
           clampedEndIdx == IF targetLIdx + srcSpanL <= Len(laneSeq) THEN targetLIdx + srcSpanL ELSE Len(laneSeq)
           candEndL == IF srcSpanL > 0 THEN laneSeq[clampedEndIdx] ELSE l
           candEndT ==
               IF srcSpanL > 0 THEN
                   IF candEndL /= l THEN stepEndTrack[s] ELSE t
               ELSE IF stepEndTrack[s] > stepTrack[s] THEN
                   LET d == stepEndTrack[s] - stepTrack[s]
                   IN IF t + d <= MaxTrack THEN t + d ELSE t
               ELSE t
           preserveFits ==
               (candEndL /= l \/ candEndT /= t) /\
               SpanFree(laneSeq, steps, stepLane, shTrack, stepEndLane, shEndTrack, stepCol, l, t, candEndL, candEndT, c, {s})
           singleFits ==
               SpanFree(laneSeq, steps, stepLane, shTrack, stepEndLane, shEndTrack, stepCol, l, t, l, t, c, {s})
       IN
       /\ (preserveFits \/ singleFits)
       /\ LET resEndL == IF preserveFits THEN candEndL ELSE l
              resEndT == IF preserveFits THEN candEndT ELSE t
              nextLane == [stepLane EXCEPT ![s] = l]
              nextEndLane == [stepEndLane EXCEPT ![s] = resEndL]
              rawTrack == [shTrack EXCEPT ![s] = t]
              rawEndTrack == [shEndTrack EXCEPT ![s] = resEndT]
              nextCol == [stepCol EXCEPT ![s] = c]
              shGaps == {IF p[1] = l /\ p[2] >= t THEN <<p[1], p[2] + 1>> ELSE p :
                  p \in {g \in rowGaps : ~(g[1] = l /\ g[2] >= t /\ g[2] = MaxTrack)}}
          IN
          /\ stepLane' = nextLane
          /\ stepEndLane' = nextEndLane
          /\ stepTrack' = CompactStartTracks(steps, nextLane, rawTrack, nextEndLane, rawEndTrack)
          /\ stepEndTrack' = CompactEndTracks(steps, nextLane, rawTrack, nextEndLane, rawEndTrack)
          /\ stepCol' = nextCol
          /\ rowGaps' = RemapAndPruneRowGaps(laneSeq, steps, nextLane, rawTrack, nextEndLane, rawEndTrack, shGaps)
          /\ UNCHANGED <<laneSeq, steps>>

\* 6. InsertLaneAt(l, pos) - inserts a new lane anywhere (including inside an existing cross-lane span!)
InsertLaneAt(l, pos) ==
    /\ l \in LaneIds \ LaneSet(laneSeq)
    /\ pos \in 1..(Len(laneSeq) + 1)
    /\ laneSeq' = InsertAt(laneSeq, pos, l)
    /\ UNCHANGED <<steps, stepLane, stepTrack, stepEndLane, stepEndTrack, stepCol, rowGaps>>

\* 7. ReorderLane(l, targetPos) - reorders lanes and collapses inverted or colliding multi-row spans
ReorderLane(l, targetPos) ==
    /\ l \in LaneSet(laneSeq)
    /\ targetPos \in 1..Len(laneSeq)
    /\ LET fromPos == LaneIdx(laneSeq, l)
       IN
       /\ fromPos /= targetPos
       /\ LET nextSeq == MoveLaneTo(laneSeq, fromPos, targetPos)
              \* Collapse any span inverted by reorder.
              endL1 == [u \in StepIds |->
                  IF u \in steps /\ LaneIdx(nextSeq, stepEndLane[u]) < LaneIdx(nextSeq, stepLane[u])
                  THEN stepLane[u] ELSE stepEndLane[u]]
              endT1 == [u \in StepIds |->
                  IF u \in steps /\ LaneIdx(nextSeq, stepEndLane[u]) < LaneIdx(nextSeq, stepLane[u])
                  THEN stepTrack[u] ELSE stepEndTrack[u]]
              \* Collapse any multi-row span that now collides in its column.
              collides(u) ==
                  (endL1[u] /= stepLane[u] \/ endT1[u] /= stepTrack[u]) /\
                  \E v \in steps \ {u} :
                      stepCol[v] = stepCol[u] /\
                      IntervalOverlaps(nextSeq, stepLane[u], stepTrack[u], endL1[u], endT1[u],
                                       stepLane[v], stepTrack[v], endL1[v], endT1[v])
              nextEndLane == [u \in StepIds |-> IF u \in steps /\ collides(u) THEN stepLane[u] ELSE endL1[u]]
              rawEndTrack == [u \in StepIds |-> IF u \in steps /\ collides(u) THEN stepTrack[u] ELSE endT1[u]]
          IN
          /\ laneSeq' = nextSeq
          /\ stepEndLane' = nextEndLane
          /\ stepTrack' = CompactStartTracks(steps, stepLane, stepTrack, nextEndLane, rawEndTrack)
          /\ stepEndTrack' = CompactEndTracks(steps, stepLane, stepTrack, nextEndLane, rawEndTrack)
          /\ rowGaps' = RemapAndPruneRowGaps(nextSeq, steps, stepLane, stepTrack, nextEndLane, rawEndTrack, rowGaps)
          /\ UNCHANGED <<steps, stepLane, stepCol>>

\* 8. RemoveLane(l) - deletes single-lane steps (including same-lane multi-row) in l; shrinks cross-lane steps
RemoveLane(l) ==
    /\ l \in LaneSet(laneSeq)
    /\ Len(laneSeq) > 1
    /\ LET pos == LaneIdx(laneSeq, l)
           nextSeq == RemoveAt(laneSeq, pos)
           goneSteps == {u \in steps : stepLane[u] = l /\ stepEndLane[u] = l}
           nextSteps == steps \ goneSteps
           \* For cross-lane steps whose top lane is removed, move top to next surviving lane (pos in nextSeq) at track 0.
           \* For cross-lane steps whose bottom lane is removed, move bottom to previous surviving lane (pos - 1 in nextSeq) at track 0.
           nextLane == [u \in StepIds |->
               IF u \in goneSteps THEN None
               ELSE IF u \in nextSteps /\ stepLane[u] = l THEN nextSeq[pos]
               ELSE stepLane[u]]
           nextEndLane == [u \in StepIds |->
               IF u \in goneSteps THEN None
               ELSE IF u \in nextSteps /\ stepEndLane[u] = l THEN nextSeq[pos - 1]
               ELSE stepEndLane[u]]
           rawTrack == [u \in StepIds |->
               IF u \in goneSteps THEN NoPos
               ELSE IF u \in nextSteps /\ stepLane[u] = l THEN 0
               ELSE stepTrack[u]]
           rawEndTrack == [u \in StepIds |->
               IF u \in goneSteps THEN NoPos
               ELSE IF u \in nextSteps /\ stepEndLane[u] = l THEN
                   IF nextEndLane[u] = nextLane[u] THEN rawTrack[u] ELSE 0
               ELSE stepEndTrack[u]]
           nextCol == [u \in StepIds |-> IF u \in goneSteps THEN NoPos ELSE stepCol[u]]
           keptGaps == {g \in rowGaps : g[1] /= l}
       IN
       /\ laneSeq' = nextSeq
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEndLane
       /\ stepTrack' = CompactStartTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepEndTrack' = CompactEndTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepCol' = nextCol
       /\ rowGaps' = RemapAndPruneRowGaps(nextSeq, nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack, keptGaps)

\* 9. InsertColumn(c) / DeleteColumn(c)
InsertColumn(c) ==
    /\ c \in Cols
    /\ \A u \in steps : stepCol[u] >= c => stepCol[u] < MaxCol
    /\ stepCol' = [u \in StepIds |->
           IF u \in steps /\ stepCol[u] >= c THEN stepCol[u] + 1 ELSE stepCol[u]]
    /\ UNCHANGED <<laneSeq, steps, stepLane, stepTrack, stepEndLane, stepEndTrack, rowGaps>>

DeleteColumn(c) ==
    /\ c \in Cols
    /\ LET goneSteps == {u \in steps : stepCol[u] = c}
           nextSteps == steps \ goneSteps
           nextLane == [u \in StepIds |-> IF u \in goneSteps THEN None ELSE stepLane[u]]
           nextEndLane == [u \in StepIds |-> IF u \in goneSteps THEN None ELSE stepEndLane[u]]
           rawTrack == [u \in StepIds |-> IF u \in goneSteps THEN NoPos ELSE stepTrack[u]]
           rawEndTrack == [u \in StepIds |-> IF u \in goneSteps THEN NoPos ELSE stepEndTrack[u]]
           nextCol == [u \in StepIds |->
               IF u \in goneSteps THEN NoPos
               ELSE IF u \in steps /\ stepCol[u] > c THEN stepCol[u] - 1
               ELSE stepCol[u]]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEndLane
       /\ stepTrack' = CompactStartTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepEndTrack' = CompactEndTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepCol' = nextCol
       /\ rowGaps' = RemapAndPruneRowGaps(laneSeq, nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack, rowGaps)
       /\ UNCHANGED <<laneSeq>>

\* 10. RemoveStep(s)
RemoveStep(s) ==
    /\ s \in steps
    /\ LET nextSteps == steps \ {s}
           nextLane == [stepLane EXCEPT ![s] = None]
           nextEndLane == [stepEndLane EXCEPT ![s] = None]
           rawTrack == [stepTrack EXCEPT ![s] = NoPos]
           rawEndTrack == [stepEndTrack EXCEPT ![s] = NoPos]
           nextCol == [stepCol EXCEPT ![s] = NoPos]
       IN
       /\ steps' = nextSteps
       /\ stepLane' = nextLane
       /\ stepEndLane' = nextEndLane
       /\ stepTrack' = CompactStartTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepEndTrack' = CompactEndTracks(nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack)
       /\ stepCol' = nextCol
       /\ rowGaps' = RemapAndPruneRowGaps(laneSeq, nextSteps, nextLane, rawTrack, nextEndLane, rawEndTrack, rowGaps)
       /\ UNCHANGED <<laneSeq>>

\* 11. SetRowGap(l, t) / ClearRowGap(l, t)
\* Bound active row gaps to at most 1 entry so every (lane, track) gap shift/prune is
\* checked exhaustively without 2^6 subset blowup.
SetRowGap(l, t) ==
    /\ Cardinality(rowGaps) = 0
    /\ l \in LaneSet(laneSeq)
    /\ t \in Tracks
    /\ t <= MaxLaneTrack(steps, stepLane, stepTrack, stepEndLane, stepEndTrack, l)
    /\ <<l, t>> \notin rowGaps
    /\ rowGaps' = rowGaps \cup {<<l, t>>}
    /\ UNCHANGED <<laneSeq, steps, stepLane, stepTrack, stepEndLane, stepEndTrack, stepCol>>

ClearRowGap(l, t) ==
    /\ <<l, t>> \in rowGaps
    /\ rowGaps' = rowGaps \ {<<l, t>>}
    /\ UNCHANGED <<laneSeq, steps, stepLane, stepTrack, stepEndLane, stepEndTrack, stepCol>>

Next ==
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : PlaceStep(s, l, t, c)
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : PlaceStepInNewTrack(s, l, t, c)
    \/ \E s \in StepIds, sl, el \in LaneIds, st, et \in Tracks : SetStepRowSpan(s, sl, st, el, et)
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : MoveOrSwapStep(s, l, t, c)
    \/ \E s \in StepIds, l \in LaneIds, t \in Tracks, c \in Cols : MoveStepToNewTrack(s, l, t, c)
    \/ \E l \in LaneIds, pos \in 1..(Cardinality(LaneIds)) : InsertLaneAt(l, pos)
    \/ \E l \in LaneIds, pos \in 1..(Cardinality(LaneIds)) : ReorderLane(l, pos)
    \/ \E l \in LaneIds : RemoveLane(l)
    \/ \E c \in Cols : InsertColumn(c)
    \/ \E c \in Cols : DeleteColumn(c)
    \/ \E s \in StepIds : RemoveStep(s)
    \/ \E l \in LaneIds, t \in Tracks : SetRowGap(l, t)
    \/ \E l \in LaneIds, t \in Tracks : ClearRowGap(l, t)

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

TypeOK ==
    /\ Len(laneSeq) >= 1 /\ Len(laneSeq) <= Cardinality(LaneIds)
    /\ LaneSet(laneSeq) \subseteq LaneIds
    /\ steps \subseteq StepIds
    /\ stepLane \in [StepIds -> LaneIds \cup {None}]
    /\ stepTrack \in [StepIds -> Tracks \cup {NoPos}]
    /\ stepEndLane \in [StepIds -> LaneIds \cup {None}]
    /\ stepEndTrack \in [StepIds -> Tracks \cup {NoPos}]
    /\ stepCol \in [StepIds -> Cols \cup {NoPos}]
    /\ rowGaps \subseteq (LaneIds \X Tracks)

AtLeastOneLane ==
    Len(laneSeq) >= 1

UniqueLaneSequence ==
    \A i, j \in 1..Len(laneSeq) : i /= j => laneSeq[i] /= laneSeq[j]

ValidStepLanes ==
    /\ \A s \in steps :
           stepLane[s] \in LaneSet(laneSeq)
        /\ stepEndLane[s] \in LaneSet(laneSeq)
        /\ stepTrack[s] \in Tracks
        /\ stepEndTrack[s] \in Tracks
        /\ stepCol[s] \in Cols
    /\ \A s \in StepIds \ steps :
           stepLane[s] = None /\ stepEndLane[s] = None
        /\ stepTrack[s] = NoPos /\ stepEndTrack[s] = NoPos /\ stepCol[s] = NoPos

ValidStepSpans ==
    \A s \in steps :
        PairLe(LaneIdx(laneSeq, stepLane[s]), stepTrack[s],
               LaneIdx(laneSeq, stepEndLane[s]), stepEndTrack[s])

UniqueOccupiedSlot ==
    \A s1, s2 \in steps :
        s1 /= s2 => ~(stepLane[s1] = stepLane[s2] /\ stepTrack[s1] = stepTrack[s2] /\ stepCol[s1] = stepCol[s2])

NoRowSpanCollision ==
    \A s1, s2 \in steps :
        (s1 /= s2 /\ stepCol[s1] = stepCol[s2]) =>
            ~IntervalOverlaps(laneSeq, stepLane[s1], stepTrack[s1], stepEndLane[s1], stepEndTrack[s1],
                              stepLane[s2], stepTrack[s2], stepEndLane[s2], stepEndTrack[s2])

CompactLaneTracks ==
    \A l \in LaneSet(laneSeq), t \in Tracks :
        (t > 0 /\ LaneUsesTrack(steps, stepLane, stepTrack, stepEndLane, stepEndTrack, l, t)) =>
            LaneUsesTrack(steps, stepLane, stepTrack, stepEndLane, stepEndTrack, l, t - 1)

ValidRowGapTracks ==
    \A g \in rowGaps :
        /\ g[1] \in LaneSet(laneSeq)
        /\ g[2] <= MaxLaneTrack(steps, stepLane, stepTrack, stepEndLane, stepEndTrack, g[1])
====
