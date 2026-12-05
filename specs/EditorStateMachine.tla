---- MODULE EditorStateMachine ----
EXTENDS FiniteSets, Naturals

CONSTANTS StepIds, LaneIds, LineIds, MaxGen, MaxToken, MaxOpenReq

VARIABLES
    lanes,
    steps,
    stepLane,
    lines,
    selection,
    mode,
    modeTarget,
    modeLine,
    hoverKind,
    hoverStep,
    hoverToken,
    nextHoverToken,
    pendingTimers,
    openState,
    activeOpenReq,
    activeOpenGen,
    nextOpenReq,
    pendingOpens,
    docGen,
    staleGraceHide,
    staleOpenApplied

vars == <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
          hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
          openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
          docGen, staleGraceHide, staleOpenApplied>>

None == "none"

\* Fixed endpoints for the single modeled connector "e1" (s1 -> s2)
LineFrom(e) == "s1"
LineTo(e) == "s2"

StepTargetModes == {"inline_editing", "drag", "resize", "connect"}
TargetFreeModes == {"idle", "pan", "marquee"}

Init ==
    /\ lanes = {"l1", "l2"}
    /\ steps = {"s1", "s2"}
    /\ stepLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE "l2"]
    /\ lines = {"e1"}
    /\ selection = {}
    /\ mode = "idle"
    /\ modeTarget = None
    /\ modeLine = None
    /\ hoverKind = "hidden"
    /\ hoverStep = None
    /\ hoverToken = 0
    /\ nextHoverToken = 0
    /\ pendingTimers = {}
    /\ openState = "idle"
    /\ activeOpenReq = 0
    /\ activeOpenGen = 0
    /\ nextOpenReq = 0
    /\ pendingOpens = {}
    /\ docGen = 0
    /\ staleGraceHide = FALSE
    /\ staleOpenApplied = FALSE

\* Helper: editor/state.rs::reconcile_editor_state
Reconcile(nextSteps, nextLines) ==
    /\ selection' = selection \cap (nextSteps \cup nextLines)
    /\ LET targetMissing ==
               \/ (modeTarget /= None /\ modeTarget \notin nextSteps)
               \/ (modeLine /= None /\ modeLine \notin nextLines)
       IN
       IF targetMissing THEN
           /\ mode' = "idle"
           /\ modeTarget' = None
           /\ modeLine' = None
       ELSE
           UNCHANGED <<mode, modeTarget, modeLine>>
    /\ IF hoverKind /= "hidden" /\ hoverStep \notin nextSteps THEN
           /\ hoverKind' = "hidden"
           /\ hoverStep' = None
           /\ hoverToken' = 0
       ELSE
           UNCHANGED <<hoverKind, hoverStep, hoverToken>>

\* User clicks a step on canvas -> updates selection
SelectStep(s) ==
    /\ s \in steps
    /\ mode = "idle"
    /\ selection' = {s}
    /\ UNCHANGED <<lanes, steps, stepLane, lines, mode, modeTarget, modeLine,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* User clicks a connector line on canvas -> updates selection
SelectLine(e) ==
    /\ e \in lines
    /\ mode = "idle"
    /\ selection' = {e}
    /\ UNCHANGED <<lanes, steps, stepLane, lines, mode, modeTarget, modeLine,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/mod.rs::begin_inline_edit
BeginInlineEdit(s) ==
    /\ s \in steps
    /\ mode = "idle"
    /\ selection' = {s}
    /\ mode' = "inline_editing"
    /\ modeTarget' = s
    /\ modeLine' = None
    /\ hoverKind' = "hidden"
    /\ hoverStep' = None
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/mod.rs::commit_inline_edit (Enter / Blur / Escape)
CommitInlineEdit ==
    /\ mode = "inline_editing"
    /\ modeTarget \in steps
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLine' = None
    /\ docGen' = docGen + 1
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs::on_canvas_mouse_down starts DraggingSteps / ResizingStep / ConnectingLine
StartStepInteraction(m, s) ==
    /\ mode = "idle"
    /\ s \in steps
    /\ m \in {"drag", "resize", "connect"}
    /\ mode' = m
    /\ modeTarget' = s
    /\ modeLine' = None
    /\ selection' = {s}
    /\ UNCHANGED <<lanes, steps, stepLane, lines,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs::on_canvas_mouse_down starts DraggingBend
StartBendInteraction(e) ==
    /\ mode = "idle"
    /\ e \in lines
    /\ mode' = "bend"
    /\ modeTarget' = None
    /\ modeLine' = e
    /\ selection' = {e}
    /\ UNCHANGED <<lanes, steps, stepLane, lines,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs::on_canvas_mouse_down starts ReconnectingLine (tracks line and fixed step)
StartReconnectInteraction(e, fixedStep) ==
    /\ mode = "idle"
    /\ e \in lines
    /\ fixedStep \in {LineFrom(e), LineTo(e)}
    /\ fixedStep \in steps
    /\ mode' = "reconnect"
    /\ modeTarget' = fixedStep
    /\ modeLine' = e
    /\ selection' = {e}
    /\ UNCHANGED <<lanes, steps, stepLane, lines,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs starts target-free viewport gesture (Panning / MarqueeSelect / Palette / Minimap)
StartCanvasGesture(m) ==
    /\ mode = "idle"
    /\ m \in {"pan", "marquee"}
    /\ mode' = m
    /\ modeTarget' = None
    /\ modeLine' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs::on_global_mouse_up completes drag / resize / connect / bend / reconnect
FinishEditInteraction ==
    /\ mode \in {"drag", "resize", "connect", "bend", "reconnect"}
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLine' = None
    /\ docGen' = docGen + 1
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs::on_global_mouse_up completes pan / marquee without mutating the document
FinishCanvasGesture ==
    /\ mode \in {"pan", "marquee"}
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLine' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/state.rs::HoverState::enter_step
HoverEnterStep(s) ==
    /\ s \in steps
    /\ mode /= "inline_editing"
    /\ hoverKind' = "on_step"
    /\ hoverStep' = s
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
                   nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/state.rs::HoverState::begin_grace_hide
HoverLeave ==
    /\ hoverKind \in {"on_step", "on_arrow"}
    /\ LET tok == nextHoverToken + 1 IN
       /\ nextHoverToken' = tok
       /\ hoverKind' = "grace_hiding"
       /\ hoverToken' = tok
       /\ pendingTimers' = pendingTimers \cup {tok}
       /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
                      hoverStep,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      docGen, staleGraceHide, staleOpenApplied>>

\* editor/state.rs::HoverState::finish_grace_hide
GraceTimerFires(tok) ==
    /\ tok \in pendingTimers
    /\ pendingTimers' = pendingTimers \ {tok}
    /\ IF hoverKind = "grace_hiding" /\ hoverToken = tok THEN
           /\ hoverKind' = "hidden"
           /\ hoverStep' = None
           /\ hoverToken' = 0
           /\ staleGraceHide' = (staleGraceHide \/ (tok < nextHoverToken))
       ELSE
           UNCHANGED <<hoverKind, hoverStep, hoverToken, staleGraceHide>>
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
                   nextHoverToken,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleOpenApplied>>

\* editor/mod.rs::action_delete (keyboard Delete / Backspace for selected steps or lines)
KeyDeleteSelected ==
    /\ mode /= "inline_editing"
    /\ selection /= {}
    /\ LET nextSteps == steps \ selection
           nextLines == {e \in lines : e \notin selection /\ LineFrom(e) \in nextSteps /\ LineTo(e) \in nextSteps}
       IN
       /\ steps' = nextSteps
       /\ stepLane' = [s \in StepIds |-> IF s \in nextSteps THEN stepLane[s] ELSE None]
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(nextSteps, nextLines)
       /\ UNCHANGED <<lanes, nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/panels.rs btn-del-step -> apply_edit_and_sync -> reconcile_after_flow_change
InspectorDeleteStep(s) ==
    /\ selection = {s}
    /\ s \in steps
    /\ LET nextSteps == steps \ {s}
           nextLines == {e \in lines : LineFrom(e) \in nextSteps /\ LineTo(e) \in nextSteps}
       IN
       /\ steps' = nextSteps
       /\ stepLane' = [stepLane EXCEPT ![s] = None]
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(nextSteps, nextLines)
       /\ UNCHANGED <<lanes, nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/panels.rs btn-del-line -> apply_edit_and_sync -> reconcile_after_flow_change
InspectorDeleteLine(e) ==
    /\ selection = {e}
    /\ e \in lines
    /\ LET nextLines == lines \ {e} IN
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(steps, nextLines)
       /\ UNCHANGED <<lanes, steps, stepLane, nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/panels.rs lane-rm -> apply_edit_and_sync -> reconcile_after_flow_change
InspectorRemoveLane(l) ==
    /\ l \in lanes
    /\ Cardinality(lanes) > 1
    /\ LET gone == {s \in steps : stepLane[s] = l}
           nextSteps == steps \ gone
           nextLines == {e \in lines : LineFrom(e) \in nextSteps /\ LineTo(e) \in nextSteps}
       IN
       /\ lanes' = lanes \ {l}
       /\ steps' = nextSteps
       /\ stepLane' = [s \in StepIds |-> IF s \in gone THEN None ELSE stepLane[s]]
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(nextSteps, nextLines)
       /\ UNCHANGED <<nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/mod.rs::action_new - resets entire document and all editor state machines
ActionNew ==
    /\ lanes' = {"l1", "l2"}
    /\ steps' = {}
    /\ stepLane' = [s \in StepIds |-> None]
    /\ lines' = {}
    /\ selection' = {}
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLine' = None
    /\ hoverKind' = "hidden"
    /\ hoverStep' = None
    /\ hoverToken' = 0
    /\ docGen' = docGen + 1
    /\ UNCHANGED <<nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   staleGraceHide, staleOpenApplied>>

\* editor/io.rs::action_open -> OpenFileState::begin
StartOpenDialog ==
    /\ LET req == nextOpenReq + 1 IN
       /\ nextOpenReq' = req
       /\ openState' = "pending"
       /\ activeOpenReq' = req
       /\ activeOpenGen' = docGen
       /\ pendingOpens' = pendingOpens \cup {<<req, docGen>>}
       /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
                      hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                      docGen, staleGraceHide, staleOpenApplied>>

\* editor/io.rs::complete_open_flow -> OpenFileState::resolve_loaded
CompleteOpenDialog(pair) ==
    /\ pair \in pendingOpens
    /\ LET req == pair[1]
           capturedGen == pair[2]
       IN
       /\ pendingOpens' = pendingOpens \ {pair}
       /\ IF openState = "pending" /\ activeOpenReq = req THEN
              /\ openState' = "idle"
              /\ activeOpenReq' = 0
              /\ activeOpenGen' = 0
              /\ IF activeOpenGen = docGen THEN
                     /\ lanes' = {"l1", "l2"}
                     /\ steps' = {"s1"}
                     /\ stepLane' = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE None]
                     /\ lines' = {}
                     /\ selection' = {}
                     /\ mode' = "idle"
                     /\ modeTarget' = None
                     /\ modeLine' = None
                     /\ hoverKind' = "hidden"
                     /\ hoverStep' = None
                     /\ hoverToken' = 0
                     /\ docGen' = docGen + 1
                     /\ staleOpenApplied' = (staleOpenApplied \/ (capturedGen < docGen) \/ (req < nextOpenReq))
                 ELSE
                     UNCHANGED <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
                                hoverKind, hoverStep, hoverToken, docGen, staleOpenApplied>>
          ELSE
              UNCHANGED <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
                         hoverKind, hoverStep, hoverToken, openState, activeOpenReq,
                         activeOpenGen, docGen, staleOpenApplied>>
       /\ UNCHANGED <<nextHoverToken, pendingTimers, nextOpenReq, staleGraceHide>>

\* editor/io.rs dialog cancel / parse error -> OpenFileState::finish_if_current
CancelOpenDialog(pair) ==
    /\ pair \in pendingOpens
    /\ LET req == pair[1] IN
       /\ pendingOpens' = pendingOpens \ {pair}
       /\ IF openState = "pending" /\ activeOpenReq = req THEN
              /\ openState' = "idle"
              /\ activeOpenReq' = 0
              /\ activeOpenGen' = 0
          ELSE
              UNCHANGED <<openState, activeOpenReq, activeOpenGen>>
       /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, mode, modeTarget, modeLine,
                      hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                      nextOpenReq, docGen, staleGraceHide, staleOpenApplied>>

Next ==
    \/ \E s \in StepIds : SelectStep(s)
    \/ \E e \in LineIds : SelectLine(e)
    \/ \E s \in StepIds : BeginInlineEdit(s)
    \/ CommitInlineEdit
    \/ \E m \in {"drag", "resize", "connect"}, s \in StepIds : StartStepInteraction(m, s)
    \/ \E e \in LineIds : StartBendInteraction(e)
    \/ \E e \in LineIds, s \in StepIds : StartReconnectInteraction(e, s)
    \/ \E m \in {"pan", "marquee"} : StartCanvasGesture(m)
    \/ FinishEditInteraction
    \/ FinishCanvasGesture
    \/ \E s \in StepIds : HoverEnterStep(s)
    \/ HoverLeave
    \/ \E tok \in pendingTimers : GraceTimerFires(tok)
    \/ KeyDeleteSelected
    \/ \E s \in StepIds : InspectorDeleteStep(s)
    \/ \E e \in LineIds : InspectorDeleteLine(e)
    \/ \E l \in LaneIds : InspectorRemoveLane(l)
    \/ ActionNew
    \/ StartOpenDialog
    \/ \E p \in pendingOpens : CompleteOpenDialog(p)
    \/ \E p \in pendingOpens : CancelOpenDialog(p)

Spec == Init /\ [][Next]_vars

\* Finite state-space bound for model checking (preserves monotonicity without counter wraparound)
StateBound ==
    /\ docGen <= MaxGen
    /\ nextHoverToken <= MaxToken
    /\ nextOpenReq <= MaxOpenReq

\* --- Invariants ---

TypeOK ==
    /\ lanes \subseteq LaneIds
    /\ steps \subseteq StepIds
    /\ lines \subseteq LineIds
    /\ selection \subseteq (StepIds \cup LineIds)
    /\ mode \in (TargetFreeModes \cup StepTargetModes \cup {"bend", "reconnect"})
    /\ modeTarget \in StepIds \cup {None}
    /\ modeLine \in LineIds \cup {None}
    /\ hoverKind \in {"hidden", "on_step", "on_arrow", "grace_hiding"}
    /\ hoverStep \in StepIds \cup {None}
    /\ openState \in {"idle", "pending"}
    /\ staleGraceHide \in BOOLEAN
    /\ staleOpenApplied \in BOOLEAN

SelectionExistsInFlow ==
    selection \subseteq (steps \cup lines)

ModeExclusivity ==
    /\ (mode \in TargetFreeModes) => (modeTarget = None /\ modeLine = None)
    /\ (mode \in StepTargetModes) => (modeTarget \in StepIds /\ modeLine = None)
    /\ (mode = "bend") => (modeTarget = None /\ modeLine \in LineIds)
    /\ (mode = "reconnect") => (modeTarget \in StepIds /\ modeLine \in LineIds)

ModeTargetExistsInFlow ==
    /\ (modeTarget /= None) => (modeTarget \in steps)
    /\ (modeLine /= None) => (modeLine \in lines)

HoverConsistency ==
    /\ (hoverKind = "hidden") <=> (hoverStep = None)
    /\ (hoverKind = "grace_hiding") <=> (hoverToken > 0)

HoverTargetExistsInFlow ==
    hoverKind /= "hidden" => hoverStep \in steps

NoStaleGraceHide ==
    ~staleGraceHide

NoStaleAsyncOpenOverwrite ==
    ~staleOpenApplied
====
