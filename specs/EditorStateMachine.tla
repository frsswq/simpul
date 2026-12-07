---- MODULE EditorStateMachine ----
EXTENDS FiniteSets, Naturals

CONSTANTS StepIds, LaneIds, LineIds, MaxGen, MaxToken, MaxOpenReq

VARIABLES
    lanes,
    steps,
    stepLane,
    lines,
    selection,
    selectedLane,
    mode,
    modeTarget,
    modeLane,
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

vars == <<lanes, steps, stepLane, lines, selection, selectedLane, mode, modeTarget,
          modeLane, modeLine, hoverKind, hoverStep, hoverToken, nextHoverToken,
          pendingTimers, openState, activeOpenReq, activeOpenGen, nextOpenReq,
          pendingOpens, docGen, staleGraceHide, staleOpenApplied>>

None == "none"

\* Fixed endpoints for the single modeled connector "e1" (s1 -> s2)
LineFrom(e) == "s1"
LineTo(e) == "s2"

StepTargetModes == {"inline_editing", "edit_doc", "move_steps", "connect", "connect_kb"}
LaneTargetModes == {"edit_lane", "reorder_lane", "palette_shape", "resize_row_gap"}
LineTargetModes == {"edit_line", "drag_segment"}
TargetFreeModes == {"idle", "pan", "marquee", "drag_zoom", "resize_col_gap", "edit_gap"}

Init ==
    /\ lanes = {"l1", "l2"}
    /\ steps = {"s1", "s2"}
    /\ stepLane = [s \in StepIds |-> IF s = "s1" THEN "l1" ELSE "l2"]
    /\ lines = {"e1"}
    /\ selection = {}
    /\ selectedLane = None
    /\ mode = "idle"
    /\ modeTarget = None
    /\ modeLane = None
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
Reconcile(nextLanes, nextSteps, nextLines) ==
    /\ LET nextSelection == selection \cap (nextSteps \cup nextLines) IN
       /\ selection' = nextSelection
       /\ selectedLane' = IF selectedLane \in nextLanes /\ nextSelection = {}
                          THEN selectedLane
                          ELSE None
    /\ LET targetMissing ==
               \/ (modeTarget /= None /\ modeTarget \notin nextSteps)
               \/ (modeLane /= None /\ modeLane \notin nextLanes)
               \/ (modeLine /= None /\ modeLine \notin nextLines)
       IN
       IF targetMissing THEN
           /\ mode' = "idle"
           /\ modeTarget' = None
           /\ modeLane' = None
           /\ modeLine' = None
       ELSE
           UNCHANGED <<mode, modeTarget, modeLane, modeLine>>
    /\ IF hoverKind /= "hidden" /\ hoverStep \notin nextSteps THEN
           /\ hoverKind' = "hidden"
           /\ hoverStep' = None
           /\ hoverToken' = 0
       ELSE
           UNCHANGED <<hoverKind, hoverStep, hoverToken>>

\* User clicks a step on canvas -> updates selection and clears lane selection
SelectStep(s) ==
    /\ s \in steps
    /\ mode = "idle"
    /\ selection' = {s}
    /\ selectedLane' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines, mode, modeTarget, modeLane, modeLine,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* User clicks a connector line on canvas -> updates selection and clears lane selection
SelectLine(e) ==
    /\ e \in lines
    /\ mode = "idle"
    /\ selection' = {e}
    /\ selectedLane' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines, mode, modeTarget, modeLane, modeLine,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* User clicks a swimlane header -> selects that lane exclusively
SelectLane(l) ==
    /\ l \in lanes
    /\ mode = "idle"
    /\ selection' = {}
    /\ selectedLane' = l
    /\ UNCHANGED <<lanes, steps, stepLane, lines, mode, modeTarget, modeLane, modeLine,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::begin_inline_edit
BeginInlineEdit(s) ==
    /\ s \in steps
    /\ mode = "idle"
    /\ selection' = {s}
    /\ selectedLane' = None
    /\ mode' = "inline_editing"
    /\ modeTarget' = s
    /\ modeLane' = None
    /\ modeLine' = None
    /\ hoverKind' = "hidden"
    /\ hoverStep' = None
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::begin_inline_lane_edit (double-click swimlane header)
BeginInlineLaneEdit(l) ==
    /\ l \in lanes
    /\ mode = "idle"
    /\ selection' = {}
    /\ selectedLane' = l
    /\ mode' = "edit_lane"
    /\ modeTarget' = None
    /\ modeLane' = l
    /\ modeLine' = None
    /\ hoverKind' = "hidden"
    /\ hoverStep' = None
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::begin_inline_line_edit (double-click connector)
BeginInlineLineEdit(e) ==
    /\ e \in lines
    /\ mode = "idle"
    /\ selection' = {e}
    /\ selectedLane' = None
    /\ mode' = "edit_line"
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = e
    /\ hoverKind' = "hidden"
    /\ hoverStep' = None
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::begin_inline_document_edit (double-click / F2 on document callout shape)
BeginInlineDocumentEdit(s) ==
    /\ s \in steps
    /\ mode = "idle"
    /\ selection' = {}
    /\ selectedLane' = None
    /\ mode' = "edit_doc"
    /\ modeTarget' = s
    /\ modeLane' = None
    /\ modeLine' = None
    /\ hoverKind' = "hidden"
    /\ hoverStep' = None
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::begin_inline_gap_edit (click outer margin or column gap corridor)
BeginInlineGapEdit ==
    /\ mode = "idle"
    /\ mode' = "edit_gap"
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = None
    /\ hoverKind' = "hidden"
    /\ hoverStep' = None
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::commit_inline_edit (Enter / Blur / Escape)
CommitInlineEdit ==
    /\ mode \in {"inline_editing", "edit_doc", "edit_lane", "edit_line", "edit_gap"}
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = None
    /\ docGen' = docGen + 1
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs or keyboard `C` starts MovingSteps / ConnectingLine / ConnectingFromStep
StartStepInteraction(m, s) ==
    /\ mode = "idle"
    /\ s \in steps
    /\ m \in {"move_steps", "connect", "connect_kb"}
    /\ mode' = m
    /\ modeTarget' = s
    /\ modeLane' = None
    /\ modeLine' = None
    /\ selection' = {s}
    /\ selectedLane' = None
    /\ IF m = "connect_kb" THEN
           /\ hoverKind' = "hidden"
           /\ hoverStep' = None
           /\ hoverToken' = 0
       ELSE
           UNCHANGED <<hoverKind, hoverStep, hoverToken>>
    /\ UNCHANGED <<lanes, steps, stepLane, lines,
                   nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs starts ReorderingLane, DraggingPaletteShape, or ResizingRowGap targeting a lane
StartLaneInteraction(m, l) ==
    /\ mode = "idle"
    /\ l \in lanes
    /\ m \in {"reorder_lane", "palette_shape", "resize_row_gap"}
    /\ mode' = m
    /\ modeTarget' = None
    /\ modeLane' = l
    /\ modeLine' = None
    /\ IF m = "reorder_lane" THEN
           /\ selection' = {}
           /\ selectedLane' = l
       ELSE
           UNCHANGED <<selection, selectedLane>>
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
    /\ modeLane' = None
    /\ modeLine' = e
    /\ selection' = {e}
    /\ selectedLane' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs::on_canvas_mouse_down starts DraggingLineSegment on a selected line
StartSegmentDrag(e) ==
    /\ mode = "idle"
    /\ e \in lines
    /\ mode' = "drag_segment"
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = e
    /\ selection' = {e}
    /\ selectedLane' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs starts target-free viewport gesture (Panning / MarqueeSelect / DraggingZoomSlider)
StartCanvasGesture(m) ==
    /\ mode = "idle"
    /\ m \in {"pan", "marquee", "drag_zoom"}
    /\ mode' = m
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs starts target-free column gap drag (ResizingColumnGap)
StartColumnGapResize ==
    /\ mode = "idle"
    /\ mode' = "resize_col_gap"
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs completes slot move / lane reorder / palette drop / connect / reconnect / segment drag / gap resize
FinishEditInteraction ==
    /\ mode \in {"move_steps", "reorder_lane", "palette_shape", "connect", "connect_kb", "reconnect", "drag_segment", "resize_col_gap", "resize_row_gap"}
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = None
    /\ docGen' = docGen + 1
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   staleGraceHide, staleOpenApplied>>

\* editor/pointer.rs completes pan / marquee / zoom slider without mutating the document
FinishCanvasGesture ==
    /\ mode \in {"pan", "marquee", "drag_zoom"}
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLane' = None
    /\ modeLine' = None
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleGraceHide, staleOpenApplied>>

\* editor/state.rs::HoverState::enter_step
HoverEnterStep(s) ==
    /\ s \in steps
    /\ mode \notin {"inline_editing", "edit_doc", "edit_lane", "edit_line", "edit_gap", "connect_kb"}
    /\ hoverKind' = "on_step"
    /\ hoverStep' = s
    /\ hoverToken' = 0
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   mode, modeTarget, modeLane, modeLine,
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
       /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                      mode, modeTarget, modeLane, modeLine, hoverStep,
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
    /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                   mode, modeTarget, modeLane, modeLine, nextHoverToken,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   docGen, staleOpenApplied>>

\* editor/actions.rs::action_delete (keyboard Delete / Backspace for selected steps or lines)
KeyDeleteSelected ==
    /\ mode \notin {"inline_editing", "edit_lane", "edit_line"}
    /\ selection /= {}
    /\ LET nextSteps == steps \ selection
           nextLines == {e \in lines : e \notin selection /\ LineFrom(e) \in nextSteps /\ LineTo(e) \in nextSteps}
       IN
       /\ steps' = nextSteps
       /\ stepLane' = [s \in StepIds |-> IF s \in nextSteps THEN stepLane[s] ELSE None]
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(lanes, nextSteps, nextLines)
       /\ UNCHANGED <<lanes, nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::action_delete when a swimlane is selected (guarded by > 1 lane)
KeyDeleteSelectedLane ==
    /\ mode \notin {"inline_editing", "edit_lane", "edit_line"}
    /\ selectedLane \in lanes
    /\ Cardinality(lanes) > 1
    /\ LET l == selectedLane
           gone == {s \in steps : stepLane[s] = l}
           nextLanes == lanes \ {l}
           nextSteps == steps \ gone
           nextLines == {e \in lines : LineFrom(e) \in nextSteps /\ LineTo(e) \in nextSteps}
       IN
       /\ lanes' = nextLanes
       /\ steps' = nextSteps
       /\ stepLane' = [s \in StepIds |-> IF s \in gone THEN None ELSE stepLane[s]]
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(nextLanes, nextSteps, nextLines)
       /\ UNCHANGED <<nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/inspector.rs btn-del-step -> apply_edit_and_sync -> reconcile_after_flow_change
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
       /\ Reconcile(lanes, nextSteps, nextLines)
       /\ UNCHANGED <<lanes, nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/inspector.rs btn-del-line -> apply_edit_and_sync -> reconcile_after_flow_change
InspectorDeleteLine(e) ==
    /\ selection = {e}
    /\ e \in lines
    /\ LET nextLines == lines \ {e} IN
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(lanes, steps, nextLines)
       /\ UNCHANGED <<lanes, steps, stepLane, nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/inspector.rs lane-rm -> apply_edit_and_sync -> reconcile_after_flow_change
InspectorRemoveLane(l) ==
    /\ l \in lanes
    /\ Cardinality(lanes) > 1
    /\ LET gone == {s \in steps : stepLane[s] = l}
           nextLanes == lanes \ {l}
           nextSteps == steps \ gone
           nextLines == {e \in lines : LineFrom(e) \in nextSteps /\ LineTo(e) \in nextSteps}
       IN
       /\ lanes' = nextLanes
       /\ steps' = nextSteps
       /\ stepLane' = [s \in StepIds |-> IF s \in gone THEN None ELSE stepLane[s]]
       /\ lines' = nextLines
       /\ docGen' = docGen + 1
       /\ Reconcile(nextLanes, nextSteps, nextLines)
       /\ UNCHANGED <<nextHoverToken, pendingTimers,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      staleGraceHide, staleOpenApplied>>

\* editor/actions.rs::action_new - resets entire document and all editor state machines
ActionNew ==
    /\ lanes' = {"l1", "l2"}
    /\ steps' = {}
    /\ stepLane' = [s \in StepIds |-> None]
    /\ lines' = {}
    /\ selection' = {}
    /\ selectedLane' = None
    /\ mode' = "idle"
    /\ modeTarget' = None
    /\ modeLane' = None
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
       /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                      mode, modeTarget, modeLane, modeLine,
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
                     /\ selectedLane' = None
                     /\ mode' = "idle"
                     /\ modeTarget' = None
                     /\ modeLane' = None
                     /\ modeLine' = None
                     /\ hoverKind' = "hidden"
                     /\ hoverStep' = None
                     /\ hoverToken' = 0
                     /\ docGen' = docGen + 1
                     /\ staleOpenApplied' = (staleOpenApplied \/ (capturedGen < docGen) \/ (req < nextOpenReq))
                 ELSE
                     UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                                mode, modeTarget, modeLane, modeLine,
                                hoverKind, hoverStep, hoverToken, docGen, staleOpenApplied>>
          ELSE
              UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                         mode, modeTarget, modeLane, modeLine,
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
       /\ UNCHANGED <<lanes, steps, stepLane, lines, selection, selectedLane,
                      mode, modeTarget, modeLane, modeLine,
                      hoverKind, hoverStep, hoverToken, nextHoverToken, pendingTimers,
                      nextOpenReq, docGen, staleGraceHide, staleOpenApplied>>

Next ==
    \/ \E s \in StepIds : SelectStep(s)
    \/ \E e \in LineIds : SelectLine(e)
    \/ \E l \in LaneIds : SelectLane(l)
    \/ \E s \in StepIds : BeginInlineEdit(s)
    \/ \E s \in StepIds : BeginInlineDocumentEdit(s)
    \/ \E l \in LaneIds : BeginInlineLaneEdit(l)
    \/ \E e \in LineIds : BeginInlineLineEdit(e)
    \/ BeginInlineGapEdit
    \/ CommitInlineEdit
    \/ \E m \in {"move_steps", "connect", "connect_kb"}, s \in StepIds : StartStepInteraction(m, s)
    \/ \E m \in {"reorder_lane", "palette_shape", "resize_row_gap"}, l \in LaneIds : StartLaneInteraction(m, l)
    \/ \E e \in LineIds, s \in StepIds : StartReconnectInteraction(e, s)
    \/ \E e \in LineIds : StartSegmentDrag(e)
    \/ StartColumnGapResize
    \/ \E m \in {"pan", "marquee", "drag_zoom"} : StartCanvasGesture(m)
    \/ FinishEditInteraction
    \/ FinishCanvasGesture
    \/ \E s \in StepIds : HoverEnterStep(s)
    \/ HoverLeave
    \/ \E tok \in pendingTimers : GraceTimerFires(tok)
    \/ KeyDeleteSelected
    \/ KeyDeleteSelectedLane
    \/ \E s \in StepIds : InspectorDeleteStep(s)
    \/ \E e \in LineIds : InspectorDeleteLine(e)
    \/ \E l \in LaneIds : InspectorRemoveLane(l)
    \/ ActionNew
    \/ StartOpenDialog
    \/ \E p \in pendingOpens : CompleteOpenDialog(p)
    \/ \E p \in pendingOpens : CancelOpenDialog(p)

Spec == Init /\ [][Next]_vars

\* Finite state-space bound for model checking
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
    /\ selectedLane \in LaneIds \cup {None}
    /\ mode \in (TargetFreeModes \cup StepTargetModes \cup LaneTargetModes \cup LineTargetModes \cup {"reconnect"})
    /\ modeTarget \in StepIds \cup {None}
    /\ modeLane \in LaneIds \cup {None}
    /\ modeLine \in LineIds \cup {None}
    /\ hoverKind \in {"hidden", "on_step", "on_arrow", "grace_hiding"}
    /\ hoverStep \in StepIds \cup {None}
    /\ openState \in {"idle", "pending"}
    /\ staleGraceHide \in BOOLEAN
    /\ staleOpenApplied \in BOOLEAN

SelectionExistsInFlow ==
    /\ selection \subseteq (steps \cup lines)
    /\ (selectedLane /= None) => (selectedLane \in lanes /\ selection = {})

ModeExclusivity ==
    /\ (mode \in TargetFreeModes) => (modeTarget = None /\ modeLane = None /\ modeLine = None)
    /\ (mode \in StepTargetModes) => (modeTarget \in StepIds /\ modeLane = None /\ modeLine = None)
    /\ (mode \in LaneTargetModes) => (modeTarget = None /\ modeLane \in LaneIds /\ modeLine = None)
    /\ (mode \in LineTargetModes) => (modeTarget = None /\ modeLane = None /\ modeLine \in LineIds)
    /\ (mode = "reconnect") => (modeTarget \in StepIds /\ modeLane = None /\ modeLine \in LineIds)

ModeTargetExistsInFlow ==
    /\ (modeTarget /= None) => (modeTarget \in steps)
    /\ (modeLane /= None) => (modeLane \in lanes)
    /\ (modeLine /= None) => (modeLine \in lines)

ReconnectingLineValidEndpoint ==
    (mode = "reconnect") => (modeLine \in lines /\ modeTarget \in {LineFrom(modeLine), LineTo(modeLine)})

HoverConsistency ==
    /\ (hoverKind = "hidden") <=> (hoverStep = None)
    /\ (hoverKind = "grace_hiding") <=> (hoverToken > 0)

HoverTargetExistsInFlow ==
    hoverKind /= "hidden" => hoverStep \in steps

HoverHiddenDuringExclusiveModes ==
    (mode \in {"inline_editing", "edit_doc", "edit_lane", "edit_line", "edit_gap", "connect_kb"}) => (hoverKind = "hidden")

NoStaleGraceHide ==
    ~staleGraceHide

NoStaleAsyncOpenOverwrite ==
    ~staleOpenApplied
====
