---- MODULE DraftAutosave ----
EXTENDS FiniteSets, Naturals

CONSTANTS MaxGen, MaxToken

VARIABLES
    docGen,
    state,
    activeToken,
    activeGen,
    nextToken,
    pendingTimers,
    pendingWrites,
    staleWriteStarted,
    staleWriteFinished

vars == <<docGen, state, activeToken, activeGen, nextToken,
          pendingTimers, pendingWrites, staleWriteStarted, staleWriteFinished>>

Init ==
    /\ docGen = 0
    /\ state = "idle"
    /\ activeToken = 0
    /\ activeGen = 0
    /\ nextToken = 0
    /\ pendingTimers = {}
    /\ pendingWrites = {}
    /\ staleWriteStarted = FALSE
    /\ staleWriteFinished = FALSE

\* User edit increments docGen and marks draft dirty (coalescing during debounce or in-flight write)
EditAndMarkDirty ==
    /\ LET nextGen == docGen + 1 IN
       /\ docGen' = nextGen
       /\ IF state \in {"idle", "debouncing"} THEN
              LET tok == nextToken + 1 IN
              /\ nextToken' = tok
              /\ state' = "debouncing"
              /\ activeToken' = tok
              /\ activeGen' = nextGen
              /\ pendingTimers' = pendingTimers \cup {<<tok, nextGen>>}
          ELSE
              /\ state' = "writing_dirty"
              /\ UNCHANGED <<activeToken, activeGen, nextToken, pendingTimers>>
       /\ UNCHANGED <<pendingWrites, staleWriteStarted, staleWriteFinished>>

\* Debounce timer fires: only the active token matching current docGen starts a background write
DebounceExpires(pair) ==
    /\ pair \in pendingTimers
    /\ LET tok == pair[1]
           capGen == pair[2]
       IN
       /\ pendingTimers' = pendingTimers \ {pair}
       /\ IF state = "debouncing" /\ activeToken = tok THEN
              IF activeGen = docGen THEN
                  LET wtok == nextToken + 1 IN
                  /\ nextToken' = wtok
                  /\ state' = "writing"
                  /\ activeToken' = wtok
                  /\ activeGen' = activeGen
                  /\ pendingWrites' = pendingWrites \cup {<<wtok, activeGen>>}
                  /\ staleWriteStarted' = (staleWriteStarted \/ (capGen < docGen))
              ELSE
                  /\ state' = "idle"
                  /\ activeToken' = 0
                  /\ activeGen' = 0
                  /\ UNCHANGED <<nextToken, pendingWrites, staleWriteStarted>>
          ELSE
              UNCHANGED <<state, activeToken, activeGen, nextToken, pendingWrites, staleWriteStarted>>
       /\ UNCHANGED <<docGen, staleWriteFinished>>

\* Background write finishes: returns to idle or schedules one follow-up debounce if dirtied while writing
WriteFinishes(pair) ==
    /\ pair \in pendingWrites
    /\ LET tok == pair[1] IN
       /\ pendingWrites' = pendingWrites \ {pair}
       /\ IF state = "writing" /\ activeToken = tok THEN
              /\ state' = "idle"
              /\ activeToken' = 0
              /\ activeGen' = 0
              /\ UNCHANGED <<nextToken, pendingTimers, staleWriteFinished>>
          ELSE IF state = "writing_dirty" /\ activeToken = tok THEN
              LET ntok == nextToken + 1 IN
              /\ nextToken' = ntok
              /\ state' = "debouncing"
              /\ activeToken' = ntok
              /\ activeGen' = docGen
              /\ pendingTimers' = pendingTimers \cup {<<ntok, docGen>>}
              /\ UNCHANGED staleWriteFinished
          ELSE
              UNCHANGED <<state, activeToken, activeGen, nextToken, pendingTimers, staleWriteFinished>>
       /\ UNCHANGED <<docGen, staleWriteStarted>>

\* Explicit cancel (New / Open / OpenDraft / synchronous flush on close)
CancelAutosave ==
    /\ state /= "idle"
    /\ docGen' = docGen + 1
    /\ state' = "idle"
    /\ activeToken' = 0
    /\ activeGen' = 0
    /\ UNCHANGED <<nextToken, pendingTimers, pendingWrites, staleWriteStarted, staleWriteFinished>>

Next ==
    \/ EditAndMarkDirty
    \/ \E p \in pendingTimers : DebounceExpires(p)
    \/ \E w \in pendingWrites : WriteFinishes(w)
    \/ CancelAutosave

Spec == Init /\ [][Next]_vars

StateBound ==
    /\ docGen <= MaxGen
    /\ nextToken <= MaxToken

\* --- Invariants ---

TypeOK ==
    /\ state \in {"idle", "debouncing", "writing", "writing_dirty"}
    /\ staleWriteStarted \in BOOLEAN
    /\ staleWriteFinished \in BOOLEAN

TokenConsistency ==
    /\ (state = "idle") <=> (activeToken = 0)
    /\ (state /= "idle") => (activeToken > 0 /\ activeToken <= nextToken)

NoStaleDraftWriteStarted ==
    ~staleWriteStarted

NoStaleDraftWriteFinished ==
    ~staleWriteFinished
====
