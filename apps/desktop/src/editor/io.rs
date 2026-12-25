//! Async file open, drag-and-drop open, save, logo picker, and `.drawio` / `.vsdx` / `.pdf` /
//! `.svg` / `.png` exports using Rune's native file dialogs.

use std::path::{Path, PathBuf};

use flow_core::{
    SOP_TEMPLATE, Workbook, import_logo_bytes, load_workbook_bytes, set_logo, set_logo_scale_pct,
    write_file_atomic, write_jalur_json, write_png, write_svg, write_workbook_drawio,
    write_workbook_pdf, write_workbook_vsdx,
};
use rune::{FileDialogOptions, Tx};
use simpul_kernel::Token;

use super::FlowchartEditor;
use super::state::{
    DRAFT_SLOT, DiscardIntent, OpenEffect, OpenEvent, SaveEffect, SaveEvent, ToolbarMenu,
};

impl FlowchartEditor {
    pub(super) fn action_open(&mut self, tx: &mut Tx) {
        self.request_discard_or_proceed(DiscardIntent::OpenFlow, tx);
    }

    /// Open a flowchart from a file path dropped on the window or launched via OS Open With.
    pub(crate) fn request_open_path(&mut self, path: PathBuf, tx: &mut Tx) {
        self.request_discard_or_proceed(DiscardIntent::OpenPath(path), tx);
    }

    pub(super) fn execute_open_path(&mut self, path: PathBuf, tx: &mut Tx) {
        match std::fs::read(&path) {
            Ok(bytes) => match load_workbook_bytes(&bytes) {
                Ok(workbook) => self.apply_loaded_workbook(path, workbook, tx),
                Err(_) => {
                    self.set_status(open_failure_text(&path, OpenFailure::Unreadable), true);
                }
            },
            Err(_) => {
                self.set_status(open_failure_text(&path, OpenFailure::Missing), true);
            }
        }
    }

    pub(super) fn begin_open_flow(&mut self, tx: &mut Tx) {
        let effects = self.open_state.step(
            &mut self.open_seq,
            OpenEvent::Begin {
                doc_gen: self.doc_gen,
            },
        );
        for effect in effects {
            if let OpenEffect::PromptForPath(request_id) = effect {
                self.spawn_open_prompt(request_id, tx);
            }
        }
    }

    fn spawn_open_prompt(&self, request_id: Token, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: "Open Flowchart (.vsdx, .drawio, .json)".to_owned(),
            directory: Some(self.default_dialog_dir()),
            filters: vec![(
                "Flowcharts".to_owned(),
                vec!["vsdx".to_owned(), "drawio".to_owned(), "json".to_owned()],
            )],
            ..Default::default()
        };
        tx.open_file(
            options,
            move |this: &mut FlowchartEditor, result, tx| match result {
                Ok(Some(path)) => match std::fs::read(&path) {
                    Ok(bytes) => match load_workbook_bytes(&bytes) {
                        Ok(workbook) => {
                            this.complete_open_workbook(request_id, path, workbook, tx);
                        }
                        Err(_) => {
                            this.fail_open_flow(
                                request_id,
                                open_failure_text(&path, OpenFailure::Unreadable),
                            );
                        }
                    },
                    Err(_) => {
                        this.fail_open_flow(
                            request_id,
                            open_failure_text(&path, OpenFailure::Missing),
                        );
                    }
                },
                Ok(None) => {
                    let _ = this
                        .open_state
                        .step(&mut this.open_seq, OpenEvent::Cancelled { request_id });
                }
                Err(err) => {
                    this.fail_open_flow(request_id, format!("File open dialog unavailable: {err}"));
                }
            },
        );
    }

    fn fail_open_flow(&mut self, request_id: Token, message: String) {
        let effects = self
            .open_state
            .step(&mut self.open_seq, OpenEvent::Failed { request_id });
        for effect in effects {
            if matches!(effect, OpenEffect::SurfaceFailure) {
                self.set_status(message.clone(), true);
            }
        }
    }

    fn complete_open_workbook(
        &mut self,
        request_id: Token,
        path: PathBuf,
        workbook: Workbook,
        tx: &mut Tx,
    ) {
        let effects = self.open_state.step(
            &mut self.open_seq,
            OpenEvent::Loaded {
                request_id,
                current_doc_gen: self.doc_gen,
            },
        );
        for effect in effects {
            match effect {
                OpenEffect::AcceptLoaded => {
                    self.apply_loaded_workbook(path.clone(), workbook.clone(), tx);
                }
                OpenEffect::NotifyStaleDoc => {
                    self.set_status(
                        "Ignored file open because the current flowchart changed while choosing a file.",
                        false,
                    );
                }
                OpenEffect::PromptForPath(_) | OpenEffect::SurfaceFailure => {}
            }
        }
    }

    fn apply_loaded_workbook(&mut self, path: PathBuf, workbook: Workbook, tx: &mut Tx) {
        self.cancel_draft_autosave();
        self.close_popovers();
        let sheet_count = workbook.sheets.len();
        let matched_draft = self
            .slots
            .get(&DRAFT_SLOT)
            .and_then(|st| flow_core::DraftStore::find_draft_id_for_path(&st.drafts, &path));
        self.slots.update(&DRAFT_SLOT, |state| {
            state.active_draft_id = matched_draft;
        });
        let display_name = path.display().to_string();
        self.replace_workbook(workbook, Some(path), Some(tx));
        self.needs_initial_fit = true;
        self.sync_inspector_inputs();
        if sheet_count > 1 {
            self.set_status(
                format!("Opened {display_name} ({sheet_count} sheets)"),
                false,
            );
        } else {
            self.set_status(format!("Opened {display_name}"), false);
        }
    }

    pub(super) fn action_save(&mut self, tx: &mut Tx) {
        if self.current_file.is_some() {
            let _ = self.save_to_current_file_sync(tx);
        } else {
            self.prompt_save_as_then(None, tx);
        }
    }

    pub(super) fn action_save_as(&mut self, tx: &mut Tx) {
        self.prompt_save_as_then(None, tx);
    }

    pub(super) fn save_to_current_file_sync(&mut self, tx: &mut Tx) -> bool {
        let Some(path) = self.current_file.clone() else {
            return false;
        };
        let workbook = self.workbook();
        match write_workbook_to_path(&workbook, &path) {
            Ok(()) => {
                self.clean_workbook = workbook;
                self.flush_active_draft_sync();
                self.sync_window_title(tx);
                self.set_status(format!("Saved {}", path.display()), false);
                true
            }
            Err(err) => {
                self.set_status(format!("Failed to save {}: {err}", path.display()), true);
                false
            }
        }
    }

    pub(super) fn prompt_save_as_then(&mut self, after: Option<DiscardIntent>, tx: &mut Tx) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        let effects = self.save_state.step(
            &mut self.save_seq,
            SaveEvent::Begin {
                doc_gen: self.doc_gen,
                after_save: after,
            },
        );
        for effect in effects {
            if let SaveEffect::PromptForPath(request_id) = effect {
                let workbook = self.workbook();
                let options = FileDialogOptions {
                    title: "Save Flowchart As".to_owned(),
                    directory: Some(self.default_dialog_dir()),
                    file_name: Some(format!("{}.vsdx", self.suggested_file_stem())),
                    filters: vec![
                        ("Visio Workbook".to_owned(), vec!["vsdx".to_owned()]),
                        ("draw.io Diagram".to_owned(), vec!["drawio".to_owned()]),
                        ("jalur JSON Spec".to_owned(), vec!["json".to_owned()]),
                    ],
                    ..Default::default()
                };
                tx.save_file(
                    options,
                    move |this: &mut FlowchartEditor, result, tx| match result {
                        Ok(Some(mut path)) => {
                            if path.extension().is_none() {
                                path.set_extension("vsdx");
                            }
                            match write_workbook_to_path(&workbook, &path) {
                                Ok(()) => {
                                    this.complete_save_as(request_id, path, workbook, tx);
                                }
                                Err(err) => {
                                    this.fail_save_as(
                                        request_id,
                                        format!("Failed to save {}: {err}", path.display()),
                                    );
                                }
                            }
                        }
                        Ok(None) => {
                            let _ = this
                                .save_state
                                .step(&mut this.save_seq, SaveEvent::Finished { request_id });
                        }
                        Err(err) => {
                            this.fail_save_as(
                                request_id,
                                format!("Save dialog unavailable: {err}"),
                            );
                        }
                    },
                );
            }
        }
    }

    fn complete_save_as(
        &mut self,
        request_id: Token,
        path: PathBuf,
        saved_workbook: Workbook,
        tx: &mut Tx,
    ) {
        let effects = self.save_state.step(
            &mut self.save_seq,
            SaveEvent::Saved {
                request_id,
                current_doc_gen: self.doc_gen,
            },
        );
        let mut attached = false;
        for effect in effects {
            if let SaveEffect::AttachCurrentFile { after_save } = effect {
                attached = true;
                self.current_file = Some(path.clone());
                self.clean_workbook = saved_workbook.clone();
                self.flush_active_draft_sync();
                self.sync_window_title(tx);
                self.set_status(format!("Saved {}", path.display()), false);
                if let Some(intent) = after_save {
                    if intent == DiscardIntent::CloseWindow {
                        self.discard_state.mark_allow_close();
                    }
                    self.execute_discard_intent(intent, tx);
                }
            }
        }
        if !attached {
            self.set_status(
                format!(
                    "Saved snapshot to {}, but newer edits are unsaved.",
                    path.display()
                ),
                false,
            );
        }
    }

    fn fail_save_as(&mut self, request_id: Token, message: String) {
        let _ = self
            .save_state
            .step(&mut self.save_seq, SaveEvent::Finished { request_id });
        self.set_status(message, true);
    }

    pub(super) fn action_export_vsdx(&mut self, tx: &mut Tx) {
        self.spawn_export_prompt(
            "vsdx",
            "Visio (.vsdx)",
            |wb| write_workbook_vsdx(wb).map_err(|e| format!("Visio export failed: {e}")),
            tx,
        );
    }

    pub(super) fn action_export_drawio(&mut self, tx: &mut Tx) {
        self.spawn_export_prompt(
            "drawio",
            "draw.io (.drawio)",
            |wb| Ok(write_workbook_drawio(wb).into_bytes()),
            tx,
        );
    }

    pub(super) fn action_export_json(&mut self, tx: &mut Tx) {
        self.spawn_export_prompt(
            "json",
            "jalur JSON (.json)",
            |wb| {
                let flow = wb
                    .active_flow()
                    .ok_or_else(|| "No active sheet to export.".to_owned())?;
                write_jalur_json(flow)
                    .map(String::into_bytes)
                    .map_err(|e| format!("jalur JSON export failed: {e}"))
            },
            tx,
        );
    }

    pub(super) fn action_export_pdf(&mut self, tx: &mut Tx) {
        self.spawn_export_prompt(
            "pdf",
            "PDF (.pdf)",
            |wb| write_workbook_pdf(wb).map_err(|e| format!("PDF export failed: {e}")),
            tx,
        );
    }

    pub(super) fn action_export_svg(&mut self, tx: &mut Tx) {
        self.spawn_export_prompt(
            "svg",
            "SVG (.svg)",
            |wb| {
                wb.active_flow()
                    .ok_or_else(|| "No active sheet to export.".to_owned())
                    .map(|f| write_svg(f).into_bytes())
            },
            tx,
        );
    }

    pub(super) fn action_export_png(&mut self, tx: &mut Tx) {
        self.spawn_export_prompt(
            "png",
            "PNG (.png)",
            |wb| {
                let flow = wb
                    .active_flow()
                    .ok_or_else(|| "No active sheet to export.".to_owned())?;
                write_png(flow).map_err(|e| format!("PNG export failed: {e}"))
            },
            tx,
        );
    }

    fn spawn_export_prompt(
        &mut self,
        ext: &'static str,
        label: &'static str,
        encode: fn(&Workbook) -> Result<Vec<u8>, String>,
        tx: &mut Tx,
    ) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        let workbook = self.workbook();
        let options = FileDialogOptions {
            title: format!("Export {label}"),
            directory: Some(self.default_dialog_dir()),
            file_name: Some(format!("{}.{ext}", self.suggested_file_stem())),
            filters: vec![(label.to_owned(), vec![ext.to_owned()])],
            ..Default::default()
        };
        tx.save_file(
            options,
            move |this: &mut FlowchartEditor, result, _tx| match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension(ext);
                    }
                    match encode(&workbook) {
                        Ok(bytes) => match write_file_atomic(&path, &bytes) {
                            Ok(()) => {
                                this.set_status(
                                    format!("Exported {label} to {}", path.display()),
                                    false,
                                );
                            }
                            Err(err) => {
                                this.set_status(format!("Failed to write {label}: {err}"), true);
                            }
                        },
                        Err(err) => this.set_status(err, true),
                    }
                }
                Ok(None) => {}
                Err(err) => this.set_status(format!("Export dialog unavailable: {err}"), true),
            },
        );
    }

    fn default_dialog_dir(&self) -> PathBuf {
        self.current_file
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub(super) fn action_replace_logo(&mut self, tx: &mut Tx) {
        self.close_popovers();
        let expected_gen = self.doc_gen;
        let options = FileDialogOptions {
            title: "Select Flowchart Logo (PNG, JPG, WebP, or SVG)".to_owned(),
            directory: Some(self.default_dialog_dir()),
            filters: vec![(
                "Images".to_owned(),
                vec![
                    "png".to_owned(),
                    "jpg".to_owned(),
                    "jpeg".to_owned(),
                    "webp".to_owned(),
                    "svg".to_owned(),
                ],
            )],
            ..Default::default()
        };
        tx.open_file(options, move |this: &mut FlowchartEditor, result, tx| {
            let Ok(Some(path)) = result else {
                return;
            };
            match std::fs::read(&path) {
                Ok(bytes) => match import_logo_bytes(&bytes) {
                    Ok(logo) => {
                        if this.doc_gen != expected_gen {
                            this.set_status(
                                "Ignored logo import because the flowchart changed while picking a file.",
                                false,
                            );
                            return;
                        }
                        let next = set_logo(this.flow(), Some(logo));
                        if this.history_mut().push(next) {
                            this.reconcile_after_flow_change(Some(tx));
                            this.set_status("Updated flowchart logo.", false);
                        }
                    }
                    Err(err) => this.set_status(format!("Could not import logo: {err}"), true),
                },
                Err(_) => this.set_status(open_failure_text(&path, OpenFailure::Missing), true),
            }
        });
    }

    pub(super) fn action_remove_logo(&mut self, tx: &mut Tx) {
        self.close_popovers();
        let next = set_logo_scale_pct(&set_logo(self.flow(), None), None);
        if self.history_mut().push(next) {
            self.reconcile_after_flow_change(Some(tx));
            self.set_status("Removed flowchart logo.", false);
        }
    }

    pub(super) fn action_set_logo_scale_pct(&mut self, pct: Option<u16>, tx: &mut Tx) {
        let next = set_logo_scale_pct(self.flow(), pct);
        if self.history_mut().push(next) {
            let effective = self.flow().effective_logo_scale_pct();
            self.reconcile_after_flow_change(Some(tx));
            self.set_status(format!("Logo size set to {effective}%."), false);
        }
    }

    fn suggested_file_stem(&self) -> String {
        if let Some(stem) = self
            .current_file
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
        {
            return stem.to_owned();
        }
        let template = &SOP_TEMPLATE;
        let raw = self
            .flow()
            .fields
            .get(template.title_field)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.flow()
                    .fields
                    .get(template.code_field)
                    .filter(|s| !s.trim().is_empty())
            })
            .map_or("Flowchart", String::as_str);
        let clean: String = raw
            .trim()
            .chars()
            .map(|c| {
                if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                    || c.is_control()
                {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        if clean.is_empty() {
            "Flowchart".to_owned()
        } else {
            clean
        }
    }
}

fn write_workbook_to_path(workbook: &Workbook, path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if ext.as_deref() == Some("drawio") {
        let xml = write_workbook_drawio(workbook);
        write_file_atomic(path, xml.as_bytes()).map_err(|e| e.to_string())
    } else if ext.as_deref() == Some("json") {
        let flow = workbook
            .active_flow()
            .ok_or_else(|| "No active sheet to save.".to_owned())?;
        let json = write_jalur_json(flow).map_err(|e| e.to_string())?;
        write_file_atomic(path, json.as_bytes()).map_err(|e| e.to_string())
    } else {
        let bytes = write_workbook_vsdx(workbook).map_err(|e| e.to_string())?;
        write_file_atomic(path, &bytes).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenFailure {
    Unreadable,
    Missing,
}

pub(super) fn open_failure_text(path: &Path, failure: OpenFailure) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match failure {
        OpenFailure::Unreadable => format!(
            "\"{name}\" can't be opened. It may be damaged, or it is not a Simpul, Visio, draw.io, or jalur JSON flowchart."
        ),
        OpenFailure::Missing => format!(
            "\"{name}\" can't be opened. Check that the file still exists and that you can open it."
        ),
    }
}
