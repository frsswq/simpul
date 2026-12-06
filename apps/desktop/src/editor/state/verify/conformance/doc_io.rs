//! Conformance trace recorder for `specs/DocumentIo.tla`.
//!
//! Drives real `OpenFileState`, `SaveFileState`, and `DiscardPromptState` transitions
//! across every modeled action and writes JSON Lines observations.

use std::fmt::Write as _;
use std::path::Path;

use simpul_kernel::{Seq, Token};

use super::{JsonlTrace, fmt_pairs};
use crate::editor::state::{
    DiscardEffect, DiscardEvent, DiscardIntent, DiscardPromptState, OpenEffect, OpenEvent,
    OpenFileState, SaveEffect, SaveEvent, SaveFileState,
};

fn fmt_triples(items: &[(Token, u64, u64)]) -> String {
    let mut sorted: Vec<(u64, u64, u64)> =
        items.iter().map(|(t, g, d)| (t.get(), *g, *d)).collect();
    sorted.sort_unstable();
    let mut out = String::from("[");
    for (idx, (t, g, d)) in sorted.into_iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "[{t},{g},{d}]");
    }
    out.push(']');
    out
}

struct DocIoDriver {
    doc_id: u64,
    doc_gen: u64,
    dirty: bool,
    current_file_doc: u64,
    active_draft_doc: u64,
    open: OpenFileState,
    open_seq: Seq,
    pending_opens: Vec<(Token, u64)>,
    save: SaveFileState,
    save_seq: Seq,
    active_save_doc: u64,
    pending_saves: Vec<(Token, u64, u64)>,
    discard: DiscardPromptState,
    discard_seq: Seq,
    pending_discards: Vec<(Token, u64)>,
    stale_open: bool,
    stale_save: bool,
    stale_discard: bool,
}

impl DocIoDriver {
    fn new() -> Self {
        Self {
            doc_id: 1,
            doc_gen: 0,
            dirty: false,
            current_file_doc: 0,
            active_draft_doc: 0,
            open: OpenFileState::Idle,
            open_seq: Seq::default(),
            pending_opens: Vec::new(),
            save: SaveFileState::Idle,
            save_seq: Seq::default(),
            active_save_doc: 0,
            pending_saves: Vec::new(),
            discard: DiscardPromptState::Idle,
            discard_seq: Seq::default(),
            pending_discards: Vec::new(),
            stale_open: false,
            stale_save: false,
            stale_discard: false,
        }
    }

    fn state_json(&self) -> String {
        let (open_s, a_open_req, a_open_gen) = match self.open {
            OpenFileState::Idle => ("idle", 0, 0),
            OpenFileState::Pending {
                request_id,
                doc_gen,
            } => ("pending", request_id.get(), doc_gen),
        };
        let (save_s, a_save_req, a_save_gen, a_save_doc, a_save_proceed) = match &self.save {
            SaveFileState::Idle => ("idle", 0, 0, 0, false),
            SaveFileState::Pending {
                request_id,
                doc_gen,
                after_save,
            } => (
                "pending",
                request_id.get(),
                *doc_gen,
                self.active_save_doc,
                after_save.is_some(),
            ),
        };
        let (disc_s, a_disc_req, a_disc_gen) = match &self.discard {
            DiscardPromptState::Idle | DiscardPromptState::AllowClose => ("idle", 0, 0),
            DiscardPromptState::Prompting {
                request_id,
                doc_gen,
                ..
            } => ("prompting", request_id.get(), *doc_gen),
        };
        format!(
            "{{\"docId\":{},\"docGen\":{},\"dirty\":{},\"currentFileDoc\":{},\"activeDraftDoc\":{},\"openState\":\"{open_s}\",\"activeOpenReq\":{a_open_req},\"activeOpenGen\":{a_open_gen},\"nextOpenReq\":{},\"pendingOpens\":{},\"saveState\":\"{save_s}\",\"activeSaveReq\":{a_save_req},\"activeSaveGen\":{a_save_gen},\"activeSaveDoc\":{a_save_doc},\"activeSaveAfterProceed\":{a_save_proceed},\"nextSaveReq\":{},\"pendingSaves\":{},\"discardState\":\"{disc_s}\",\"activeDiscardReq\":{a_disc_req},\"activeDiscardGen\":{a_disc_gen},\"nextDiscardReq\":{},\"pendingDiscards\":{},\"staleOpenApplied\":{},\"staleSaveApplied\":{},\"staleDiscardApplied\":{}}}",
            self.doc_id,
            self.doc_gen,
            self.dirty,
            self.current_file_doc,
            self.active_draft_doc,
            self.open_seq.current().map_or(0, Token::get),
            fmt_pairs(&self.pending_opens),
            self.save_seq.current().map_or(0, Token::get),
            fmt_triples(&self.pending_saves),
            self.discard_seq.current().map_or(0, Token::get),
            fmt_pairs(&self.pending_discards),
            self.stale_open,
            self.stale_save,
            self.stale_discard,
        )
    }
}

pub(super) fn record_document_io(path: &Path) -> Result<(), String> {
    let mut trace = JsonlTrace::create(path)?;
    let mut d = DocIoDriver::new();
    trace.init(&d.state_json())?;

    // 1. EditDoc -> StartSaveAs -> EditDoc -> StartSaveAs -> CompleteSaveAs (stale ignored)
    //    -> CompleteSaveAs (active accepted) -> EditDoc -> SyncSave.
    d.doc_gen += 1;
    d.dirty = true;
    d.active_draft_doc = d.doc_id;
    trace.action("EditDoc", None, &d.state_json())?;

    for eff in d.save.step(
        &mut d.save_seq,
        SaveEvent::Begin {
            doc_gen: d.doc_gen,
            after_save: None,
        },
    ) {
        if let SaveEffect::PromptForPath(tok) = eff {
            d.active_save_doc = d.doc_id;
            d.pending_saves.push((tok, d.doc_gen, d.doc_id));
        }
    }
    trace.action("StartSaveAs", None, &d.state_json())?;

    d.doc_gen += 1;
    d.dirty = true;
    d.active_draft_doc = d.doc_id;
    trace.action("EditDoc", None, &d.state_json())?;

    for eff in d.save.step(
        &mut d.save_seq,
        SaveEvent::Begin {
            doc_gen: d.doc_gen,
            after_save: None,
        },
    ) {
        if let SaveEffect::PromptForPath(tok) = eff {
            d.active_save_doc = d.doc_id;
            d.pending_saves.push((tok, d.doc_gen, d.doc_id));
        }
    }
    trace.action("StartSaveAs", None, &d.state_json())?;

    // Superseded SaveAs finishes -> ignored.
    let (req, cap_gen, cap_doc) = d.pending_saves.remove(0);
    for eff in d.save.step(
        &mut d.save_seq,
        SaveEvent::Saved {
            request_id: req,
            current_doc_gen: d.doc_gen,
        },
    ) {
        if let SaveEffect::AttachCurrentFile { .. } = eff {
            if cap_doc != d.doc_id
                || cap_gen < d.doc_gen
                || req.get() < d.save_seq.current().map_or(0, Token::get)
            {
                d.stale_save = true;
            }
            d.current_file_doc = cap_doc;
            d.dirty = false;
            d.active_draft_doc = d.doc_id;
        }
    }
    trace.next_step("CompleteSaveAs(stale)", &d.state_json())?;

    // Active SaveAs completes -> attaches file and clears dirty.
    let (req, cap_gen, cap_doc) = d.pending_saves.remove(0);
    for eff in d.save.step(
        &mut d.save_seq,
        SaveEvent::Saved {
            request_id: req,
            current_doc_gen: d.doc_gen,
        },
    ) {
        if let SaveEffect::AttachCurrentFile { after_save } = eff {
            if cap_doc != d.doc_id
                || cap_gen < d.doc_gen
                || req.get() < d.save_seq.current().map_or(0, Token::get)
            {
                d.stale_save = true;
            }
            if after_save.is_some() {
                d.doc_id += 1;
                d.doc_gen += 1;
                d.current_file_doc = 0;
                d.dirty = false;
                d.active_draft_doc = 0;
            } else {
                d.current_file_doc = cap_doc;
                d.dirty = false;
                d.active_draft_doc = d.doc_id;
            }
        }
    }
    d.active_save_doc = 0;
    trace.next_step("CompleteSaveAs(active)", &d.state_json())?;

    d.doc_gen += 1;
    d.dirty = true;
    d.active_draft_doc = d.doc_id;
    trace.action("EditDoc", None, &d.state_json())?;

    d.dirty = false;
    d.active_draft_doc = d.doc_id;
    trace.action("SyncSave", None, &d.state_json())?;

    // 2. StartOpen -> CancelOpen, StartOpen -> CompleteOpen (active), StartOpen -> EditDoc -> CompleteOpen (stale gen).
    for eff in d
        .open
        .step(&mut d.open_seq, OpenEvent::Begin { doc_gen: d.doc_gen })
    {
        if let OpenEffect::PromptForPath(tok) = eff {
            d.pending_opens.push((tok, d.doc_gen));
        }
    }
    trace.action("StartOpen", None, &d.state_json())?;

    let (req, _) = d.pending_opens.remove(0);
    let _ = d
        .open
        .step(&mut d.open_seq, OpenEvent::Cancelled { request_id: req });
    trace.next_step("CancelOpen", &d.state_json())?;

    for eff in d
        .open
        .step(&mut d.open_seq, OpenEvent::Begin { doc_gen: d.doc_gen })
    {
        if let OpenEffect::PromptForPath(tok) = eff {
            d.pending_opens.push((tok, d.doc_gen));
        }
    }
    trace.action("StartOpen", None, &d.state_json())?;

    let (req, cap_gen) = d.pending_opens.remove(0);
    for eff in d.open.step(
        &mut d.open_seq,
        OpenEvent::Loaded {
            request_id: req,
            current_doc_gen: d.doc_gen,
        },
    ) {
        if let OpenEffect::AcceptLoaded = eff {
            if cap_gen < d.doc_gen || req.get() < d.open_seq.current().map_or(0, Token::get) {
                d.stale_open = true;
            }
            d.doc_id += 1;
            d.doc_gen += 1;
            d.dirty = false;
            d.current_file_doc = d.doc_id;
            d.active_draft_doc = 0;
        }
    }
    trace.next_step("CompleteOpen(active)", &d.state_json())?;

    for eff in d
        .open
        .step(&mut d.open_seq, OpenEvent::Begin { doc_gen: d.doc_gen })
    {
        if let OpenEffect::PromptForPath(tok) = eff {
            d.pending_opens.push((tok, d.doc_gen));
        }
    }
    trace.action("StartOpen", None, &d.state_json())?;

    d.doc_gen += 1;
    d.dirty = true;
    d.active_draft_doc = d.doc_id;
    trace.action("EditDoc", None, &d.state_json())?;

    let (req, cap_gen) = d.pending_opens.remove(0);
    for eff in d.open.step(
        &mut d.open_seq,
        OpenEvent::Loaded {
            request_id: req,
            current_doc_gen: d.doc_gen,
        },
    ) {
        if let OpenEffect::AcceptLoaded = eff {
            if cap_gen < d.doc_gen || req.get() < d.open_seq.current().map_or(0, Token::get) {
                d.stale_open = true;
            }
            d.doc_id += 1;
            d.doc_gen += 1;
            d.dirty = false;
            d.current_file_doc = d.doc_id;
            d.active_draft_doc = 0;
        }
    }
    trace.next_step("CompleteOpen(stale_gen)", &d.state_json())?;

    // 3. ActionNew + EditDoc + Discard prompt: CancelDiscard, ConfirmSaveAsThenProceed + CompleteSaveAs(after_save),
    //    CancelSaveAs, and ConfirmDiscard.
    d.doc_id += 1;
    d.doc_gen += 1;
    d.dirty = false;
    d.current_file_doc = 0;
    d.active_draft_doc = 0;
    trace.action("ActionNew", None, &d.state_json())?;

    d.doc_gen += 1;
    d.dirty = true;
    d.active_draft_doc = d.doc_id;
    trace.action("EditDoc", None, &d.state_json())?;

    for eff in d.discard.step(
        &mut d.discard_seq,
        DiscardEvent::Request {
            intent: DiscardIntent::NewFlow,
            doc_gen: d.doc_gen,
            is_dirty: d.dirty,
        },
    ) {
        if let DiscardEffect::ShowPrompt { request_id, .. } = eff {
            d.pending_discards.push((request_id, d.doc_gen));
        }
    }
    trace.action("StartDiscardPrompt", None, &d.state_json())?;

    let (req, _) = d.pending_discards.remove(0);
    let _ = d
        .discard
        .step(&mut d.discard_seq, DiscardEvent::Cancel { request_id: req });
    trace.next_step("CancelDiscard", &d.state_json())?;

    for eff in d.discard.step(
        &mut d.discard_seq,
        DiscardEvent::Request {
            intent: DiscardIntent::NewFlow,
            doc_gen: d.doc_gen,
            is_dirty: d.dirty,
        },
    ) {
        if let DiscardEffect::ShowPrompt { request_id, .. } = eff {
            d.pending_discards.push((request_id, d.doc_gen));
        }
    }
    trace.action("StartDiscardPrompt", None, &d.state_json())?;

    let (req, cap_gen) = d.pending_discards.remove(0);
    for eff in d.discard.step(
        &mut d.discard_seq,
        DiscardEvent::ConfirmSaveAndProceed {
            request_id: req,
            current_doc_gen: d.doc_gen,
        },
    ) {
        if let DiscardEffect::SaveThenProceed(intent) = eff {
            if cap_gen < d.doc_gen || req.get() < d.discard_seq.current().map_or(0, Token::get) {
                d.stale_discard = true;
            }
            for seff in d.save.step(
                &mut d.save_seq,
                SaveEvent::Begin {
                    doc_gen: d.doc_gen,
                    after_save: Some(intent),
                },
            ) {
                if let SaveEffect::PromptForPath(stok) = seff {
                    d.active_save_doc = d.doc_id;
                    d.pending_saves.push((stok, d.doc_gen, d.doc_id));
                }
            }
        }
    }
    trace.next_step("ConfirmSaveAsThenProceed", &d.state_json())?;

    let (sreq, cap_gen, cap_doc) = d.pending_saves.remove(0);
    for eff in d.save.step(
        &mut d.save_seq,
        SaveEvent::Saved {
            request_id: sreq,
            current_doc_gen: d.doc_gen,
        },
    ) {
        if let SaveEffect::AttachCurrentFile { after_save } = eff {
            if cap_doc != d.doc_id
                || cap_gen < d.doc_gen
                || sreq.get() < d.save_seq.current().map_or(0, Token::get)
            {
                d.stale_save = true;
            }
            if after_save.is_some() {
                d.doc_id += 1;
                d.doc_gen += 1;
                d.current_file_doc = 0;
                d.dirty = false;
                d.active_draft_doc = 0;
            }
        }
    }
    d.active_save_doc = 0;
    trace.next_step("CompleteSaveAs(after_save)", &d.state_json())?;

    for eff in d.save.step(
        &mut d.save_seq,
        SaveEvent::Begin {
            doc_gen: d.doc_gen,
            after_save: None,
        },
    ) {
        if let SaveEffect::PromptForPath(tok) = eff {
            d.active_save_doc = d.doc_id;
            d.pending_saves.push((tok, d.doc_gen, d.doc_id));
        }
    }
    trace.action("StartSaveAs", None, &d.state_json())?;

    let (sreq, _, _) = d.pending_saves.remove(0);
    let _ = d
        .save
        .step(&mut d.save_seq, SaveEvent::Finished { request_id: sreq });
    d.active_save_doc = 0;
    trace.next_step("CancelSaveAs", &d.state_json())?;

    d.doc_gen += 1;
    d.dirty = true;
    d.active_draft_doc = d.doc_id;
    trace.action("EditDoc", None, &d.state_json())?;

    for eff in d.discard.step(
        &mut d.discard_seq,
        DiscardEvent::Request {
            intent: DiscardIntent::NewFlow,
            doc_gen: d.doc_gen,
            is_dirty: d.dirty,
        },
    ) {
        if let DiscardEffect::ShowPrompt { request_id, .. } = eff {
            d.pending_discards.push((request_id, d.doc_gen));
        }
    }
    trace.action("StartDiscardPrompt", None, &d.state_json())?;

    let (req, cap_gen) = d.pending_discards.remove(0);
    for eff in d.discard.step(
        &mut d.discard_seq,
        DiscardEvent::ConfirmDiscard {
            request_id: req,
            current_doc_gen: d.doc_gen,
        },
    ) {
        if let DiscardEffect::Proceed(_) = eff {
            if cap_gen < d.doc_gen || req.get() < d.discard_seq.current().map_or(0, Token::get) {
                d.stale_discard = true;
            }
            d.doc_id += 1;
            d.doc_gen += 1;
            d.dirty = false;
            d.current_file_doc = 0;
            d.active_draft_doc = 0;
        }
    }
    trace.next_step("ConfirmDiscard", &d.state_json())?;

    trace.finish()
}
