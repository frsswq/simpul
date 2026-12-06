---- MODULE DocumentIo ----
EXTENDS FiniteSets, Naturals

CONSTANTS MaxGen, MaxOpenReq, MaxSaveReq, MaxDiscardReq

VARIABLES
    docId,
    docGen,
    dirty,
    currentFileDoc,
    activeDraftDoc,
    openState,
    activeOpenReq,
    activeOpenGen,
    nextOpenReq,
    pendingOpens,
    saveState,
    activeSaveReq,
    activeSaveGen,
    activeSaveDoc,
    activeSaveAfterProceed,
    nextSaveReq,
    pendingSaves,
    discardState,
    activeDiscardReq,
    activeDiscardGen,
    nextDiscardReq,
    pendingDiscards,
    staleOpenApplied,
    staleSaveApplied,
    staleDiscardApplied

vars == <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
          openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
          saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
          discardState, activeDiscardReq, activeDiscardGen, nextDiscardReq, pendingDiscards,
          staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

None == 0

Init ==
    /\ docId = 1
    /\ docGen = 0
    /\ dirty = FALSE
    /\ currentFileDoc = None
    /\ activeDraftDoc = None
    /\ openState = "idle"
    /\ activeOpenReq = 0
    /\ activeOpenGen = 0
    /\ nextOpenReq = 0
    /\ pendingOpens = {}
    /\ saveState = "idle"
    /\ activeSaveReq = 0
    /\ activeSaveGen = 0
    /\ activeSaveDoc = None
    /\ activeSaveAfterProceed = FALSE
    /\ nextSaveReq = 0
    /\ pendingSaves = {}
    /\ discardState = "idle"
    /\ activeDiscardReq = 0
    /\ activeDiscardGen = 0
    /\ nextDiscardReq = 0
    /\ pendingDiscards = {}
    /\ staleOpenApplied = FALSE
    /\ staleSaveApplied = FALSE
    /\ staleDiscardApplied = FALSE

\* Any user edit increments docGen, marks the document dirty, and persists an active draft for docId
EditDoc ==
    /\ docGen' = docGen + 1
    /\ dirty' = TRUE
    /\ activeDraftDoc' = docId
    /\ UNCHANGED <<docId, currentFileDoc,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                   discardState, activeDiscardReq, activeDiscardGen, nextDiscardReq, pendingDiscards,
                   staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

\* Synchronous save to an already attached current_file marks clean and updates active draft
SyncSave ==
    /\ currentFileDoc = docId
    /\ dirty' = FALSE
    /\ activeDraftDoc' = docId
    /\ UNCHANGED <<docId, docGen, currentFileDoc,
                   openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                   discardState, activeDiscardReq, activeDiscardGen, nextDiscardReq, pendingDiscards,
                   staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

\* File -> New starts a fresh document identity, clears current_file and active_draft_id, and marks clean
ActionNew ==
    /\ docId' = docId + 1
    /\ docGen' = docGen + 1
    /\ dirty' = FALSE
    /\ currentFileDoc' = None
    /\ activeDraftDoc' = None
    /\ UNCHANGED <<openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                   discardState, activeDiscardReq, activeDiscardGen, nextDiscardReq, pendingDiscards,
                   staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

\* File -> Open spawns an async open dialog fenced by (request_id, doc_gen)
StartOpen ==
    /\ LET req == nextOpenReq + 1 IN
       /\ nextOpenReq' = req
       /\ openState' = "pending"
       /\ activeOpenReq' = req
       /\ activeOpenGen' = docGen
       /\ pendingOpens' = pendingOpens \cup {<<req, docGen>>}
       /\ UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                      saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                      discardState, activeDiscardReq, activeDiscardGen, nextDiscardReq, pendingDiscards,
                      staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

CompleteOpen(pair) ==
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
                     /\ docId' = docId + 1
                     /\ docGen' = docGen + 1
                     /\ dirty' = FALSE
                     /\ currentFileDoc' = docId + 1
                     /\ activeDraftDoc' = None
                     /\ staleOpenApplied' = (staleOpenApplied \/ (capturedGen < docGen) \/ (req < nextOpenReq))
                 ELSE
                     UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc, staleOpenApplied>>
          ELSE
              UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                          openState, activeOpenReq, activeOpenGen, staleOpenApplied>>
       /\ UNCHANGED <<nextOpenReq, saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed,
                      nextSaveReq, pendingSaves, discardState, activeDiscardReq, activeDiscardGen,
                      nextDiscardReq, pendingDiscards, staleSaveApplied, staleDiscardApplied>>

CancelOpen(pair) ==
    /\ pair \in pendingOpens
    /\ LET req == pair[1] IN
       /\ pendingOpens' = pendingOpens \ {pair}
       /\ IF openState = "pending" /\ activeOpenReq = req THEN
              /\ openState' = "idle"
              /\ activeOpenReq' = 0
              /\ activeOpenGen' = 0
          ELSE
              UNCHANGED <<openState, activeOpenReq, activeOpenGen>>
       /\ UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc, nextOpenReq,
                      saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                      discardState, activeDiscardReq, activeDiscardGen, nextDiscardReq, pendingDiscards,
                      staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

\* File -> Save As spawns an async save dialog fenced by (request_id, doc_gen)
StartSaveAs ==
    /\ LET req == nextSaveReq + 1 IN
       /\ nextSaveReq' = req
       /\ saveState' = "pending"
       /\ activeSaveReq' = req
       /\ activeSaveGen' = docGen
       /\ activeSaveDoc' = docId
       /\ activeSaveAfterProceed' = FALSE
       /\ pendingSaves' = pendingSaves \cup {<<req, docGen, docId>>}
       /\ UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      discardState, activeDiscardReq, activeDiscardGen, nextDiscardReq, pendingDiscards,
                      staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

CompleteSaveAs(triple) ==
    /\ triple \in pendingSaves
    /\ LET req == triple[1]
           capturedGen == triple[2]
           capturedDoc == triple[3]
       IN
       /\ pendingSaves' = pendingSaves \ {triple}
       /\ IF saveState = "pending" /\ activeSaveReq = req THEN
              /\ saveState' = "idle"
              /\ activeSaveReq' = 0
              /\ activeSaveGen' = 0
              /\ activeSaveDoc' = None
              /\ activeSaveAfterProceed' = FALSE
              /\ IF activeSaveGen = docGen THEN
                     /\ IF activeSaveAfterProceed THEN
                            /\ docId' = docId + 1
                            /\ docGen' = docGen + 1
                            /\ currentFileDoc' = None
                            /\ dirty' = FALSE
                            /\ activeDraftDoc' = None
                        ELSE
                            /\ UNCHANGED <<docId, docGen>>
                            /\ currentFileDoc' = capturedDoc
                            /\ dirty' = FALSE
                            /\ activeDraftDoc' = docId
                     /\ staleSaveApplied' = (staleSaveApplied \/ (capturedDoc /= docId) \/ (capturedGen < docGen) \/ (req < nextSaveReq))
                 ELSE
                     UNCHANGED <<docId, docGen, currentFileDoc, dirty, activeDraftDoc, staleSaveApplied>>
          ELSE
              UNCHANGED <<docId, docGen, currentFileDoc, dirty, activeDraftDoc, saveState, activeSaveReq,
                          activeSaveGen, activeSaveDoc, activeSaveAfterProceed, staleSaveApplied>>
       /\ UNCHANGED <<openState, activeOpenReq, activeOpenGen,
                      nextOpenReq, pendingOpens, nextSaveReq, discardState, activeDiscardReq,
                      activeDiscardGen, nextDiscardReq, pendingDiscards, staleOpenApplied,
                      staleDiscardApplied>>

CancelSaveAs(triple) ==
    /\ triple \in pendingSaves
    /\ LET req == triple[1] IN
       /\ pendingSaves' = pendingSaves \ {triple}
       /\ IF saveState = "pending" /\ activeSaveReq = req THEN
              /\ saveState' = "idle"
              /\ activeSaveReq' = 0
              /\ activeSaveGen' = 0
              /\ activeSaveDoc' = None
              /\ activeSaveAfterProceed' = FALSE
          ELSE
              UNCHANGED <<saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed>>
       /\ UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      nextSaveReq, discardState, activeDiscardReq, activeDiscardGen,
                      nextDiscardReq, pendingDiscards, staleOpenApplied, staleSaveApplied,
                      staleDiscardApplied>>

\* Unsaved-changes confirmation prompt (non-re-entrant, fenced by request_id and doc_gen)
StartDiscardPrompt ==
    /\ discardState = "idle"
    /\ dirty = TRUE
    /\ LET req == nextDiscardReq + 1 IN
       /\ nextDiscardReq' = req
       /\ discardState' = "prompting"
       /\ activeDiscardReq' = req
       /\ activeDiscardGen' = docGen
       /\ pendingDiscards' = pendingDiscards \cup {<<req, docGen>>}
       /\ UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                      staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

ConfirmDiscard(pair) ==
    /\ pair \in pendingDiscards
    /\ LET req == pair[1]
           capturedGen == pair[2]
       IN
       /\ pendingDiscards' = pendingDiscards \ {pair}
       /\ IF discardState = "prompting" /\ activeDiscardReq = req THEN
              /\ discardState' = "idle"
              /\ activeDiscardReq' = 0
              /\ activeDiscardGen' = 0
              /\ IF activeDiscardGen = docGen THEN
                     /\ docId' = docId + 1
                     /\ docGen' = docGen + 1
                     /\ dirty' = FALSE
                     /\ currentFileDoc' = None
                     /\ activeDraftDoc' = None
                     /\ staleDiscardApplied' = (staleDiscardApplied \/ (capturedGen < docGen) \/ (req < nextDiscardReq))
                 ELSE
                     UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc, staleDiscardApplied>>
          ELSE
              UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                          discardState, activeDiscardReq, activeDiscardGen, staleDiscardApplied>>
       /\ UNCHANGED <<openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                      nextDiscardReq, staleOpenApplied, staleSaveApplied>>

\* Untitled document "Save As..." chosen in discard prompt spawns Save As with after_save continuation
ConfirmSaveAsThenProceed(pair) ==
    /\ pair \in pendingDiscards
    /\ currentFileDoc = None
    /\ LET req == pair[1]
           capturedGen == pair[2]
       IN
       /\ pendingDiscards' = pendingDiscards \ {pair}
       /\ IF discardState = "prompting" /\ activeDiscardReq = req THEN
              /\ discardState' = "idle"
              /\ activeDiscardReq' = 0
              /\ activeDiscardGen' = 0
              /\ IF activeDiscardGen = docGen THEN
                     LET sreq == nextSaveReq + 1 IN
                     /\ nextSaveReq' = sreq
                     /\ saveState' = "pending"
                     /\ activeSaveReq' = sreq
                     /\ activeSaveGen' = docGen
                     /\ activeSaveDoc' = docId
                     /\ activeSaveAfterProceed' = TRUE
                     /\ pendingSaves' = pendingSaves \cup {<<sreq, docGen, docId>>}
                     /\ staleDiscardApplied' = (staleDiscardApplied \/ (capturedGen < docGen) \/ (req < nextDiscardReq))
                 ELSE
                     UNCHANGED <<saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed,
                                 nextSaveReq, pendingSaves, staleDiscardApplied>>
          ELSE
              UNCHANGED <<discardState, activeDiscardReq, activeDiscardGen,
                          saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed,
                          nextSaveReq, pendingSaves, staleDiscardApplied>>
       /\ UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      nextDiscardReq, staleOpenApplied, staleSaveApplied>>

CancelDiscard(pair) ==
    /\ pair \in pendingDiscards
    /\ LET req == pair[1] IN
       /\ pendingDiscards' = pendingDiscards \ {pair}
       /\ IF discardState = "prompting" /\ activeDiscardReq = req THEN
              /\ discardState' = "idle"
              /\ activeDiscardReq' = 0
              /\ activeDiscardGen' = 0
          ELSE
              UNCHANGED <<discardState, activeDiscardReq, activeDiscardGen>>
       /\ UNCHANGED <<docId, docGen, dirty, currentFileDoc, activeDraftDoc,
                      openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                      saveState, activeSaveReq, activeSaveGen, activeSaveDoc, activeSaveAfterProceed, nextSaveReq, pendingSaves,
                      nextDiscardReq, staleOpenApplied, staleSaveApplied, staleDiscardApplied>>

Next ==
    \/ EditDoc
    \/ SyncSave
    \/ ActionNew
    \/ StartOpen
    \/ \E p \in pendingOpens : CompleteOpen(p)
    \/ \E p \in pendingOpens : CancelOpen(p)
    \/ StartSaveAs
    \/ \E t \in pendingSaves : CompleteSaveAs(t)
    \/ \E t \in pendingSaves : CancelSaveAs(t)
    \/ StartDiscardPrompt
    \/ \E d \in pendingDiscards : ConfirmDiscard(d)
    \/ \E d \in pendingDiscards : ConfirmSaveAsThenProceed(d)
    \/ \E d \in pendingDiscards : CancelDiscard(d)

Spec == Init /\ [][Next]_vars

StateBound ==
    /\ docGen <= MaxGen
    /\ nextOpenReq <= MaxOpenReq
    /\ nextSaveReq <= MaxSaveReq
    /\ nextDiscardReq <= MaxDiscardReq

\* --- Invariants ---

TypeOK ==
    /\ dirty \in BOOLEAN
    /\ openState \in {"idle", "pending"}
    /\ saveState \in {"idle", "pending"}
    /\ activeSaveAfterProceed \in BOOLEAN
    /\ discardState \in {"idle", "prompting"}
    /\ staleOpenApplied \in BOOLEAN
    /\ staleSaveApplied \in BOOLEAN
    /\ staleDiscardApplied \in BOOLEAN

CurrentFileBelongsToCurrentDoc ==
    currentFileDoc /= None => currentFileDoc = docId

ActiveDraftBelongsToCurrentDoc ==
    activeDraftDoc /= None => activeDraftDoc = docId

NoStaleAsyncOpenOverwrite ==
    ~staleOpenApplied

NoStaleAsyncSaveOverwrite ==
    ~staleSaveApplied

NoStaleDiscardOverwrite ==
    ~staleDiscardApplied
====
