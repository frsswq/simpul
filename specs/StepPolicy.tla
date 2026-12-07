---- MODULE StepPolicy ----
EXTENDS Naturals

CONSTANTS Kinds

VARIABLES
    kind,
    hasDoc,
    docMulti,
    hasNum,
    isMultiLane

vars == <<kind, hasDoc, docMulti, hasNum, isMultiLane>>

AllowsDocument(k) == k \in {"process", "decision", "subprocess"}

\* Non-terminal steps (Process, Decision, Subprocess) may span rows or lanes; Start and End stay one row.
AllowsSpan(k) == k \in {"process", "decision", "subprocess"}

Init ==
    /\ kind = "process"
    /\ hasDoc = FALSE
    /\ docMulti = FALSE
    /\ hasNum = TRUE
    /\ isMultiLane = FALSE

\* edits::update_step_kind
UpdateKind(k) ==
    /\ k \in Kinds
    /\ kind' = k
    /\ IF AllowsDocument(k) THEN
           UNCHANGED <<hasDoc, docMulti, hasNum>>
       ELSE
           /\ hasDoc' = FALSE
           /\ docMulti' = FALSE
           /\ hasNum' = FALSE
    /\ isMultiLane' = IF AllowsSpan(k) THEN isMultiLane ELSE FALSE

\* edits::set_document
SetDocument(present) ==
    /\ present \in BOOLEAN
    /\ IF AllowsDocument(kind) THEN
           /\ hasDoc' = present
           /\ docMulti' = IF present THEN docMulti ELSE FALSE
       ELSE
           /\ hasDoc' = FALSE
           /\ docMulti' = FALSE
    /\ UNCHANGED <<kind, hasNum, isMultiLane>>

\* edits::set_document_style
SetDocumentStyle(multi) ==
    /\ multi \in BOOLEAN
    /\ docMulti' = IF AllowsDocument(kind) /\ hasDoc THEN multi ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, hasNum, isMultiLane>>

\* edits::update_step_number
UpdateNumber(nonEmpty) ==
    /\ nonEmpty \in BOOLEAN
    /\ hasNum' = IF AllowsDocument(kind) THEN nonEmpty ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, docMulti, isMultiLane>>

\* edits::toggle_step_number
ToggleNumber ==
    /\ hasNum' = IF AllowsDocument(kind) THEN ~hasNum ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, docMulti, isMultiLane>>

\* edits::renumber
Renumber ==
    /\ hasNum' = IF kind \in {"process", "decision"} THEN TRUE
                 ELSE IF AllowsDocument(kind) /\ hasNum THEN TRUE
                 ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, docMulti, isMultiLane>>

\* edits::set_step_end_lane
SetMultiLane(multi) ==
    /\ multi \in BOOLEAN
    /\ isMultiLane' = IF AllowsSpan(kind) THEN multi ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, docMulti, hasNum>>

Next ==
    \/ \E k \in Kinds : UpdateKind(k)
    \/ \E b \in BOOLEAN : SetDocument(b)
    \/ \E b \in BOOLEAN : SetDocumentStyle(b)
    \/ \E b \in BOOLEAN : UpdateNumber(b)
    \/ ToggleNumber
    \/ Renumber
    \/ \E b \in BOOLEAN : SetMultiLane(b)

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

TypeOK ==
    /\ kind \in Kinds
    /\ hasDoc \in BOOLEAN
    /\ docMulti \in BOOLEAN
    /\ hasNum \in BOOLEAN
    /\ isMultiLane \in BOOLEAN

TerminalNoDocument ==
    ~AllowsDocument(kind) => (~hasDoc /\ ~docMulti)

TerminalNoNumber ==
    ~AllowsDocument(kind) => ~hasNum

SpanRequiresSpanKind ==
    ~AllowsSpan(kind) => ~isMultiLane

DocumentStyleRequiresDocument ==
    docMulti => hasDoc
====
