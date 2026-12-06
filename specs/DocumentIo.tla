---- MODULE DocumentIo ----
EXTENDS FiniteSets, Naturals

CONSTANTS MaxGen, MaxOpenReq, MaxSaveReq

VARIABLES
    docId,
    docGen,
    currentFileDoc,
    openState,
    activeOpenReq,
    activeOpenGen,
    nextOpenReq,
    pendingOpens,
    saveState,
    activeSaveReq,
    activeSaveGen,
    activeSaveDoc,
    nextSaveReq,
    pendingSaves,
    staleOpenApplied,
    staleSaveApplied

vars == <<docId, docGen, currentFileDoc, openState, activeOpenReq, activeOpenGen,
          nextOpenReq, pendingOpens, saveState, activeSaveReq, activeSaveGen,
          activeSaveDoc, nextSaveReq, pendingSaves, staleOpenApplied, staleSaveApplied>>

None == 0

Init ==
    /\ docId = 1
    /\ docGen = 0
    /\ currentFileDoc = None
    /\ openState = "idle"
    /\ activeOpenReq = 0
    /\ activeOpenGen = 0
    /\ nextOpenReq = 0
    /\ pendingOpens = {}
    /\ saveState = "idle"
    /\ activeSaveReq = 0
    /\ activeSaveGen = 0
    /\ activeSaveDoc = None
    /\ nextSaveReq = 0
    /\ pendingSaves = {}
    /\ staleOpenApplied = FALSE
    /\ staleSaveApplied = FALSE

\* Any user edit increments docGen while keeping the same logical document
EditDoc ==
    /\ docGen' = docGen + 1
    /\ UNCHANGED <<docId, currentFileDoc, openState, activeOpenReq, activeOpenGen,
                   nextOpenReq, pendingOpens, saveState, activeSaveReq, activeSaveGen,
                   activeSaveDoc, nextSaveReq, pendingSaves, staleOpenApplied, staleSaveApplied>>

\* File -> New starts a fresh document identity and clears current_file
ActionNew ==
    /\ docId' = docId + 1
    /\ docGen' = docGen + 1
    /\ currentFileDoc' = None
    /\ UNCHANGED <<openState, activeOpenReq, activeOpenGen, nextOpenReq, pendingOpens,
                   saveState, activeSaveReq, activeSaveGen, activeSaveDoc, nextSaveReq,
                   pendingSaves, staleOpenApplied, staleSaveApplied>>

\* File -> Open spawns an async open dialog fenced by (request_id, doc_gen)
StartOpen ==
    /\ LET req == nextOpenReq + 1 IN
       /\ nextOpenReq' = req
       /\ openState' = "pending"
       /\ activeOpenReq' = req
       /\ activeOpenGen' = docGen
       /\ pendingOpens' = pendingOpens \cup {<<req, docGen>>}
       /\ UNCHANGED <<docId, docGen, currentFileDoc, saveState, activeSaveReq, activeSaveGen,
                      activeSaveDoc, nextSaveReq, pendingSaves, staleOpenApplied, staleSaveApplied>>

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
                     /\ currentFileDoc' = docId + 1
                     /\ staleOpenApplied' = (staleOpenApplied \/ (capturedGen < docGen) \/ (req < nextOpenReq))
                 ELSE
                     UNCHANGED <<docId, docGen, currentFileDoc, staleOpenApplied>>
          ELSE
              UNCHANGED <<docId, docGen, currentFileDoc, openState, activeOpenReq,
                          activeOpenGen, staleOpenApplied>>
       /\ UNCHANGED <<nextOpenReq, saveState, activeSaveReq, activeSaveGen, activeSaveDoc,
                      nextSaveReq, pendingSaves, staleSaveApplied>>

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
       /\ UNCHANGED <<docId, docGen, currentFileDoc, nextOpenReq, saveState, activeSaveReq,
                      activeSaveGen, activeSaveDoc, nextSaveReq, pendingSaves,
                      staleOpenApplied, staleSaveApplied>>

\* File -> Save As spawns an async save dialog fenced by (request_id, doc_gen)
StartSaveAs ==
    /\ LET req == nextSaveReq + 1 IN
       /\ nextSaveReq' = req
       /\ saveState' = "pending"
       /\ activeSaveReq' = req
       /\ activeSaveGen' = docGen
       /\ activeSaveDoc' = docId
       /\ pendingSaves' = pendingSaves \cup {<<req, docGen, docId>>}
       /\ UNCHANGED <<docId, docGen, currentFileDoc, openState, activeOpenReq, activeOpenGen,
                      nextOpenReq, pendingOpens, staleOpenApplied, staleSaveApplied>>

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
              /\ IF activeSaveGen = docGen THEN
                     /\ currentFileDoc' = capturedDoc
                     /\ staleSaveApplied' = (staleSaveApplied \/ (capturedDoc /= docId) \/ (capturedGen < docGen) \/ (req < nextSaveReq))
                 ELSE
                     UNCHANGED <<currentFileDoc, staleSaveApplied>>
          ELSE
              UNCHANGED <<currentFileDoc, saveState, activeSaveReq, activeSaveGen,
                          activeSaveDoc, staleSaveApplied>>
       /\ UNCHANGED <<docId, docGen, openState, activeOpenReq, activeOpenGen,
                      nextOpenReq, pendingOpens, nextSaveReq, staleOpenApplied>>

CancelSaveAs(triple) ==
    /\ triple \in pendingSaves
    /\ LET req == triple[1] IN
       /\ pendingSaves' = pendingSaves \ {triple}
       /\ IF saveState = "pending" /\ activeSaveReq = req THEN
              /\ saveState' = "idle"
              /\ activeSaveReq' = 0
              /\ activeSaveGen' = 0
              /\ activeSaveDoc' = None
          ELSE
              UNCHANGED <<saveState, activeSaveReq, activeSaveGen, activeSaveDoc>>
       /\ UNCHANGED <<docId, docGen, currentFileDoc, openState, activeOpenReq, activeOpenGen,
                      nextOpenReq, pendingOpens, nextSaveReq, staleOpenApplied, staleSaveApplied>>

Next ==
    \/ EditDoc
    \/ ActionNew
    \/ StartOpen
    \/ \E p \in pendingOpens : CompleteOpen(p)
    \/ \E p \in pendingOpens : CancelOpen(p)
    \/ StartSaveAs
    \/ \E t \in pendingSaves : CompleteSaveAs(t)
    \/ \E t \in pendingSaves : CancelSaveAs(t)

Spec == Init /\ [][Next]_vars

StateBound ==
    /\ docGen <= MaxGen
    /\ nextOpenReq <= MaxOpenReq
    /\ nextSaveReq <= MaxSaveReq

\* --- Invariants ---

TypeOK ==
    /\ openState \in {"idle", "pending"}
    /\ saveState \in {"idle", "pending"}
    /\ staleOpenApplied \in BOOLEAN
    /\ staleSaveApplied \in BOOLEAN

CurrentFileBelongsToCurrentDoc ==
    currentFileDoc /= None => currentFileDoc = docId

NoStaleAsyncOpenOverwrite ==
    ~staleOpenApplied

NoStaleAsyncSaveOverwrite ==
    ~staleSaveApplied
====
