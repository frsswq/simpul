---- MODULE StepPolicy ----
EXTENDS Naturals

CONSTANTS Kinds

VARIABLES
    kind,
    hasDoc,
    docMulti,
    hasNum

vars == <<kind, hasDoc, docMulti, hasNum>>

AllowsDocument(k) == k \in {"process", "decision", "subprocess"}

Init ==
    /\ kind = "process"
    /\ hasDoc = FALSE
    /\ docMulti = FALSE
    /\ hasNum = TRUE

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

\* edits::set_document
SetDocument(present) ==
    /\ present \in BOOLEAN
    /\ IF AllowsDocument(kind) THEN
           /\ hasDoc' = present
           /\ docMulti' = IF present THEN docMulti ELSE FALSE
       ELSE
           /\ hasDoc' = FALSE
           /\ docMulti' = FALSE
    /\ UNCHANGED <<kind, hasNum>>

\* edits::set_document_style
SetDocumentStyle(multi) ==
    /\ multi \in BOOLEAN
    /\ docMulti' = IF AllowsDocument(kind) /\ hasDoc THEN multi ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, hasNum>>

\* edits::update_step_number
UpdateNumber(nonEmpty) ==
    /\ nonEmpty \in BOOLEAN
    /\ hasNum' = IF AllowsDocument(kind) THEN nonEmpty ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, docMulti>>

\* edits::toggle_step_number
ToggleNumber ==
    /\ hasNum' = IF AllowsDocument(kind) THEN ~hasNum ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, docMulti>>

\* edits::renumber
Renumber ==
    /\ hasNum' = IF kind \in {"process", "decision"} THEN TRUE
                 ELSE IF AllowsDocument(kind) /\ hasNum THEN TRUE
                 ELSE FALSE
    /\ UNCHANGED <<kind, hasDoc, docMulti>>

Next ==
    \/ \E k \in Kinds : UpdateKind(k)
    \/ \E b \in BOOLEAN : SetDocument(b)
    \/ \E b \in BOOLEAN : SetDocumentStyle(b)
    \/ \E b \in BOOLEAN : UpdateNumber(b)
    \/ ToggleNumber
    \/ Renumber

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

TypeOK ==
    /\ kind \in Kinds
    /\ hasDoc \in BOOLEAN
    /\ docMulti \in BOOLEAN
    /\ hasNum \in BOOLEAN

TerminalNoDocument ==
    ~AllowsDocument(kind) => (~hasDoc /\ ~docMulti)

TerminalNoNumber ==
    ~AllowsDocument(kind) => ~hasNum

DocumentStyleRequiresDocument ==
    docMulti => hasDoc
====
