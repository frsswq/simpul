---- MODULE FlowDocument ----
EXTENDS FiniteSets, Naturals

CONSTANTS LaneIds, StepIds, LineIds

VARIABLES
    lanes,
    steps,
    stepLane,
    lines,
    lineFrom,
    lineTo,
    linePinned,
    lineHasVia

vars == <<lanes, steps, stepLane, lines, lineFrom, lineTo, linePinned, lineHasVia>>

None == "none"

Init ==
    /\ lanes = {"l1", "l2"}
    /\ steps = {"s1", "s2"}
    /\ stepLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE IF s = "s2" THEN "l2" ELSE None]
    /\ lines = {"e1"}
    /\ lineFrom = [e \in LineIds |-> IF e = "e1" THEN "s1" ELSE None]
    /\ lineTo = [e \in LineIds |-> IF e = "e1" THEN "s2" ELSE None]
    /\ linePinned = [e \in LineIds |-> FALSE]
    /\ lineHasVia = [e \in LineIds |-> FALSE]

\* edits::add_step - assigns lane_at or first lane
AddStep(s, l) ==
    /\ s \in StepIds \ steps
    /\ l \in lanes
    /\ steps' = steps \cup {s}
    /\ stepLane' = [stepLane EXCEPT ![s] = l]
    /\ UNCHANGED <<lanes, lines, lineFrom, lineTo, linePinned, lineHasVia>>

\* edits::move_step - assigns lane_at (always in lanes)
MoveStep(s, l) ==
    /\ s \in steps
    /\ l \in lanes
    /\ stepLane' = [stepLane EXCEPT ![s] = l]
    /\ UNCHANGED <<lanes, steps, lines, lineFrom, lineTo, linePinned, lineHasVia>>

\* edits::add_line - guards u /= v and no duplicate directed (u, v)
AddLine(e, u, v) ==
    /\ e \in LineIds \ lines
    /\ u \in steps /\ v \in steps
    /\ u /= v
    /\ ~\E existing \in lines : lineFrom[existing] = u /\ lineTo[existing] = v
    /\ lines' = lines \cup {e}
    /\ lineFrom' = [lineFrom EXCEPT ![e] = u]
    /\ lineTo' = [lineTo EXCEPT ![e] = v]
    /\ linePinned' = [linePinned EXCEPT ![e] = FALSE]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane>>

\* edits::reconnect_line - guards u /= v and no duplicate directed (u, v) on another line
ReconnectLine(e, u, v) ==
    /\ e \in lines
    /\ u \in steps /\ v \in steps
    /\ u /= v
    /\ ~\E existing \in lines : existing /= e /\ lineFrom[existing] = u /\ lineTo[existing] = v
    /\ lineFrom' = [lineFrom EXCEPT ![e] = u]
    /\ lineTo' = [lineTo EXCEPT ![e] = v]
    /\ linePinned' = [linePinned EXCEPT ![e] = FALSE]
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane, lines>>

\* edits::set_bends - pinned iff via is non-empty
SetBends(e, hasVia) ==
    /\ e \in lines
    /\ hasVia \in BOOLEAN
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = hasVia]
    /\ linePinned' = [linePinned EXCEPT ![e] = hasVia]
    /\ UNCHANGED <<lanes, steps, stepLane, lines, lineFrom, lineTo>>

\* edits::unpin
UnpinLine(e) ==
    /\ e \in lines
    /\ lineHasVia' = [lineHasVia EXCEPT ![e] = FALSE]
    /\ linePinned' = [linePinned EXCEPT ![e] = FALSE]
    /\ UNCHANGED <<lanes, steps, stepLane, lines, lineFrom, lineTo>>

\* edits::remove_items on a step - cascades to attached lines
RemoveStep(s) ==
    /\ s \in steps
    /\ LET removedLines == {e \in lines : lineFrom[e] = s \/ lineTo[e] = s} IN
       /\ steps' = steps \ {s}
       /\ stepLane' = [stepLane EXCEPT ![s] = None]
       /\ lines' = lines \ removedLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in removedLines THEN None ELSE lineTo[e]]
       /\ linePinned' = [e \in LineIds |-> IF e \in removedLines THEN FALSE ELSE linePinned[e]]
       /\ lineHasVia' = [e \in LineIds |-> IF e \in removedLines THEN FALSE ELSE lineHasVia[e]]
       /\ UNCHANGED <<lanes>>

\* edits::add_lane
AddLane(l) ==
    /\ l \in LaneIds \ lanes
    /\ lanes' = lanes \cup {l}
    /\ UNCHANGED <<steps, stepLane, lines, lineFrom, lineTo, linePinned, lineHasVia>>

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
       /\ lines' = lines \ goneLines
       /\ lineFrom' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineFrom[e]]
       /\ lineTo' = [e \in LineIds |-> IF e \in goneLines THEN None ELSE lineTo[e]]
       /\ linePinned' = [e \in LineIds |-> IF e \in goneLines THEN FALSE ELSE linePinned[e]]
       /\ lineHasVia' = [e \in LineIds |-> IF e \in goneLines THEN FALSE ELSE lineHasVia[e]]

\* edits::set_lanes - rejects empty newLanes; reassigns orphaned steps to a fallback lane;
\* resets bends on cross-lane lines when lane order changes.
SetLanes(newLanes, fallback) ==
    /\ newLanes \subseteq LaneIds
    /\ IF newLanes = {} THEN
           UNCHANGED vars
       ELSE
           /\ fallback \in newLanes
           /\ lanes' = newLanes
           /\ stepLane' = [s \in StepIds |->
                 IF s \in steps THEN
                     IF stepLane[s] \in newLanes THEN stepLane[s] ELSE fallback
                 ELSE None]
           /\ LET crossLines == {e \in lines : stepLane[lineFrom[e]] /= stepLane[lineTo[e]]} IN
              /\ linePinned' = [e \in LineIds |-> IF e \in crossLines THEN FALSE ELSE linePinned[e]]
              /\ lineHasVia' = [e \in LineIds |-> IF e \in crossLines THEN FALSE ELSE lineHasVia[e]]
           /\ UNCHANGED <<steps, lines, lineFrom, lineTo>>

Next ==
    \/ \E s \in StepIds, l \in LaneIds : AddStep(s, l)
    \/ \E s \in StepIds, l \in LaneIds : MoveStep(s, l)
    \/ \E e \in LineIds, u, v \in StepIds : AddLine(e, u, v)
    \/ \E e \in LineIds, u, v \in StepIds : ReconnectLine(e, u, v)
    \/ \E e \in LineIds, b \in BOOLEAN : SetBends(e, b)
    \/ \E e \in LineIds : UnpinLine(e)
    \/ \E s \in StepIds : RemoveStep(s)
    \/ \E l \in LaneIds : AddLane(l)
    \/ \E l \in LaneIds : RemoveLane(l)
    \/ \E newLanes \in SUBSET LaneIds, fb \in LaneIds : SetLanes(newLanes, fb)

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

TypeOK ==
    /\ lanes \subseteq LaneIds
    /\ steps \subseteq StepIds
    /\ lines \subseteq LineIds
    /\ stepLane \in [StepIds -> LaneIds \cup {None}]
    /\ lineFrom \in [LineIds -> StepIds \cup {None}]
    /\ lineTo \in [LineIds -> StepIds \cup {None}]
    /\ linePinned \in [LineIds -> BOOLEAN]
    /\ lineHasVia \in [LineIds -> BOOLEAN]

AtLeastOneLane ==
    Cardinality(lanes) >= 1

ValidStepLanes ==
    \A s \in steps : stepLane[s] \in lanes

ValidLineEndpoints ==
    \A e \in lines : lineFrom[e] \in steps /\ lineTo[e] \in steps

NoSelfLoops ==
    \A e \in lines : lineFrom[e] /= lineTo[e]

NoDuplicateDirectedLines ==
    \A e1, e2 \in lines :
        e1 /= e2 => ~(lineFrom[e1] = lineFrom[e2] /\ lineTo[e1] = lineTo[e2])

PinnedImpliesHasVia ==
    \A e \in lines : linePinned[e] => lineHasVia[e]

HasViaImpliesPinned ==
    \A e \in lines : lineHasVia[e] => linePinned[e]
====
