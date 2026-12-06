//! Async file open, drag-and-drop open, save, and `.drawio` / `.vsdx` / `.pdf` / `.svg` / `.png` exports.

use std::path::{Path, PathBuf};

use flow_core::{
    SOP_TEMPLATE, Workbook, import_logo_bytes, load_workbook_bytes, set_logo, set_logo_scale_pct,
    write_file_atomic, write_png, write_svg, write_workbook_drawio, write_workbook_pdf,
    write_workbook_vsdx,
};
use gpui::{Context, PathPromptOptions, SharedString, Window};
use simpul_kernel::Token;

use super::state::{
    DRAFT_SLOT, DiscardIntent, OpenEffect, OpenEvent, SaveEffect, SaveEvent, ToolbarMenu,
};
use super::{
    ExportDrawio, ExportPdf, ExportPng, ExportSvg, ExportVsdx, FlowchartEditor, OpenFlow, SaveFlow,
    SaveFlowAs,
};

impl FlowchartEditor {
    pub(super) fn action_open(
        &mut self,
        _: &OpenFlow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_discard_or_proceed(DiscardIntent::OpenFlow, window, cx);
    }

    /// Open a flowchart from a file path dropped on the window or launched via OS Open With.
    pub(crate) fn request_open_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_discard_or_proceed(DiscardIntent::OpenPath(path), window, cx);
    }

    pub(super) fn execute_open_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match std::fs::read(&path) {
            Ok(bytes) => match load_workbook_bytes(&bytes) {
                Ok(workbook) => {
                    self.apply_loaded_workbook(path, workbook, Some(window), cx);
                }
                Err(_) => {
                    self.set_status(open_failure_text(&path, OpenFailure::Unreadable), true, cx);
                }
            },
            Err(_) => {
                self.set_status(open_failure_text(&path, OpenFailure::Missing), true, cx);
            }
        }
    }

    pub(super) fn begin_open_flow(&mut self, cx: &mut Context<Self>) {
        let effects = self.open_state.step(
            &mut self.open_seq,
            OpenEvent::Begin {
                doc_gen: self.doc_gen,
            },
        );
        for effect in effects {
            if let OpenEffect::PromptForPath(request_id) = effect {
                Self::spawn_open_prompt(request_id, cx);
            }
        }
    }

    fn spawn_open_prompt(request_id: Token, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from("Open Flowchart (.vsdx, .drawio)")),
        });
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                let _ = weak.update(cx, |this, _cx| {
                    let _ = this
                        .open_state
                        .step(&mut this.open_seq, OpenEvent::Cancelled { request_id });
                });
                return;
            };
            match result {
                Ok(Some(paths)) => {
                    let Some(path) = paths.into_iter().next() else {
                        let _ = weak.update(cx, |this, _cx| {
                            let _ = this
                                .open_state
                                .step(&mut this.open_seq, OpenEvent::Cancelled { request_id });
                        });
                        return;
                    };
                    match std::fs::read(&path) {
                        Ok(bytes) => match load_workbook_bytes(&bytes) {
                            Ok(workbook) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.complete_open_workbook(
                                        request_id,
                                        path.clone(),
                                        workbook,
                                        cx,
                                    );
                                });
                            }
                            Err(_) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.fail_open_flow(
                                        request_id,
                                        open_failure_text(&path, OpenFailure::Unreadable),
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(_) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.fail_open_flow(
                                    request_id,
                                    open_failure_text(&path, OpenFailure::Missing),
                                    cx,
                                );
                            });
                        }
                    }
                }
                Ok(None) => {
                    let _ = weak.update(cx, |this, _cx| {
                        let _ = this
                            .open_state
                            .step(&mut this.open_seq, OpenEvent::Cancelled { request_id });
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.fail_open_flow(
                            request_id,
                            format!("File open dialog unavailable: {err}"),
                            cx,
                        );
                    });
                }
            }
        })
        .detach();
    }

    fn fail_open_flow(&mut self, request_id: Token, message: String, cx: &mut Context<Self>) {
        let effects = self
            .open_state
            .step(&mut self.open_seq, OpenEvent::Failed { request_id });
        for effect in effects {
            if matches!(effect, OpenEffect::SurfaceFailure) {
                self.set_status(message.clone(), true, cx);
            }
        }
    }

    fn complete_open_workbook(
        &mut self,
        request_id: Token,
        path: PathBuf,
        workbook: Workbook,
        cx: &mut Context<Self>,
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
                    self.apply_loaded_workbook(path.clone(), workbook.clone(), None, cx);
                }
                OpenEffect::NotifyStaleDoc => {
                    self.set_status(
                        format!(
                            "Ignored {} because the current flowchart changed while the open dialog was active.",
                            path.display()
                        ),
                        false,
                        cx,
                    );
                }
                OpenEffect::PromptForPath(_) | OpenEffect::SurfaceFailure => {}
            }
        }
    }

    fn apply_loaded_workbook(
        &mut self,
        path: PathBuf,
        workbook: Workbook,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let count = workbook.sheets.len();
        self.cancel_draft_autosave();
        self.close_popovers();
        self.slots.update(&DRAFT_SLOT, |state| {
            state.active_draft_id = None;
        });
        let has_win = window.is_some();
        self.replace_workbook(workbook, Some(path.clone()), window, cx);
        self.needs_initial_fit = true;
        if !has_win {
            self.needs_inspector_sync = true;
        }
        let status_text = if count > 1 {
            format!("Opened {} ({count} sheets)", path.display())
        } else {
            format!("Opened {}", path.display())
        };
        self.set_status(status_text, false, cx);
    }

    pub(super) fn save_to_current_file_sync(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(existing_path) = self.current_file.clone() else {
            return false;
        };
        let workbook = self.workbook();
        match write_workbook_to_path(&workbook, &existing_path) {
            Ok(()) => {
                self.clean_workbook = workbook;
                self.flush_active_draft_sync();
                self.set_status(format!("Saved {}", existing_path.display()), false, cx);
                true
            }
            Err(err) => {
                self.set_status(format!("Failed to save flowchart: {err}"), true, cx);
                false
            }
        }
    }

    pub(super) fn action_save(
        &mut self,
        _: &SaveFlow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_file.is_some() {
            let _ = self.save_to_current_file_sync(cx);
            return;
        }
        self.prompt_save_as_then(None, window, cx);
    }

    pub(super) fn action_save_as(
        &mut self,
        _: &SaveFlowAs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_save_as_then(None, window, cx);
    }

    pub(super) fn prompt_save_as_then(
        &mut self,
        after_save: Option<DiscardIntent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workbook = self.workbook();
        let effects = self.save_state.step(
            &mut self.save_seq,
            SaveEvent::Begin {
                doc_gen: self.doc_gen,
                after_save,
            },
        );
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.vsdx", self.suggested_file_stem());
        for effect in effects {
            let SaveEffect::PromptForPath(request_id) = effect else {
                continue;
            };
            let workbook = workbook.clone();
            let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
            cx.spawn_in(window, async move |weak, cx| {
                let Ok(result) = rx.await else {
                    let _ = weak.update(cx, |this, _cx| {
                        let _ = this
                            .save_state
                            .step(&mut this.save_seq, SaveEvent::Finished { request_id });
                    });
                    return;
                };
                match result {
                    Ok(Some(mut path)) => {
                        if path.extension().is_none() {
                            path.set_extension("vsdx");
                        }
                        match write_workbook_to_path(&workbook, &path) {
                            Ok(()) => {
                                let _ = weak.update_in(cx, |this, window, cx| {
                                    let effects = this.save_state.step(
                                        &mut this.save_seq,
                                        SaveEvent::Saved {
                                            request_id,
                                            current_doc_gen: this.doc_gen,
                                        },
                                    );
                                    for eff in effects {
                                        if let SaveEffect::AttachCurrentFile { after_save } = eff {
                                            this.current_file = Some(path.clone());
                                            this.clean_workbook = workbook.clone();
                                            this.flush_active_draft_sync();
                                            this.set_status(
                                                format!("Saved {}", path.display()),
                                                false,
                                                cx,
                                            );
                                            if let Some(intent) = after_save {
                                                if intent == DiscardIntent::CloseWindow {
                                                    this.discard_state.mark_allow_close();
                                                }
                                                this.execute_discard_intent(intent, window, cx);
                                            }
                                            return;
                                        }
                                    }
                                    this.set_status(format!("Saved {}", path.display()), false, cx);
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    let _ = this.save_state.step(
                                        &mut this.save_seq,
                                        SaveEvent::Finished { request_id },
                                    );
                                    this.set_status(
                                        format!("Failed to save flowchart: {err}"),
                                        true,
                                        cx,
                                    );
                                });
                            }
                        }
                    }
                    Ok(None) => {
                        let _ = weak.update(cx, |this, _cx| {
                            let _ = this
                                .save_state
                                .step(&mut this.save_seq, SaveEvent::Finished { request_id });
                        });
                    }
                    Err(err) => {
                        let _ = weak.update(cx, |this, cx| {
                            let _ = this
                                .save_state
                                .step(&mut this.save_seq, SaveEvent::Finished { request_id });
                            this.set_status(format!("Save dialog unavailable: {err}"), true, cx);
                        });
                    }
                }
            })
            .detach();
        }
    }

    pub(super) fn action_export_drawio(
        &mut self,
        _: &ExportDrawio,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_export_prompt(
            "drawio",
            "draw.io file",
            |wb| Ok(write_workbook_drawio(wb).into_bytes()),
            cx,
        );
    }

    pub(super) fn action_export_vsdx(
        &mut self,
        _: &ExportVsdx,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_export_prompt(
            "vsdx",
            "Visio file",
            |wb| write_workbook_vsdx(wb).map_err(|e| format!("Failed to build Visio archive: {e}")),
            cx,
        );
    }

    pub(super) fn action_export_pdf(
        &mut self,
        _: &ExportPdf,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_export_prompt(
            "pdf",
            "PDF",
            |wb| write_workbook_pdf(wb).map_err(|e| format!("Failed to render PDF: {e}")),
            cx,
        );
    }

    pub(super) fn action_export_svg(
        &mut self,
        _: &ExportSvg,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_export_prompt(
            "svg",
            "SVG",
            |wb| {
                let flow = wb
                    .active_flow()
                    .ok_or_else(|| "Workbook has no active sheet".to_owned())?;
                Ok(write_svg(flow).into_bytes())
            },
            cx,
        );
    }

    pub(super) fn action_export_png(
        &mut self,
        _: &ExportPng,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_export_prompt(
            "png",
            "PNG",
            |wb| {
                let flow = wb
                    .active_flow()
                    .ok_or_else(|| "Workbook has no active sheet".to_owned())?;
                write_png(flow).map_err(|e| format!("Failed to render PNG: {e}"))
            },
            cx,
        );
    }

    fn spawn_export_prompt(
        &mut self,
        ext: &'static str,
        label: &'static str,
        encode: fn(&Workbook) -> Result<Vec<u8>, String>,
        cx: &mut Context<Self>,
    ) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        let workbook = self.workbook();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.{ext}", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension(ext);
                    }
                    match encode(&workbook) {
                        Ok(bytes) => match write_file_atomic(&path, &bytes) {
                            Ok(()) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Exported {label} to {}", path.display()),
                                        false,
                                        cx,
                                    );
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Failed to write {label}: {err}"),
                                        true,
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(err, true, cx);
                            });
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_status(format!("Export dialog unavailable: {err}"), true, cx);
                    });
                }
            }
        })
        .detach();
    }

    fn default_dialog_dir(&self) -> PathBuf {
        self.current_file
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Open a native image picker (`.png`, `.jpg`, `.webp`, `.svg`) to replace the top-left logo.
    pub(super) fn action_replace_logo(&mut self, cx: &mut Context<Self>) {
        self.close_popovers();
        let expected_gen = self.doc_gen;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from(
                "Select Flowchart Logo (PNG, JPG, WebP, or SVG)",
            )),
        });
        cx.spawn(async move |weak, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            match std::fs::read(&path) {
                Ok(bytes) => match import_logo_bytes(&bytes) {
                    Ok(logo) => {
                        let _ = weak.update(cx, |this, cx| {
                            if this.doc_gen != expected_gen {
                                this.set_status(
                                    "Ignored logo import because the flowchart changed while picking a file.",
                                    false,
                                    cx,
                                );
                                return;
                            }
                            let next = set_logo(this.flow(), Some(logo));
                            if this.history_mut().push(next) {
                                this.reconcile_after_flow_change(None, cx);
                                this.set_status("Updated flowchart logo.", false, cx);
                            }
                        });
                    }
                    Err(err) => {
                        let _ = weak.update(cx, |this, cx| {
                            this.set_status(format!("Could not import logo: {err}"), true, cx);
                        });
                    }
                },
                Err(_) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_status(open_failure_text(&path, OpenFailure::Missing), true, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn action_remove_logo(&mut self, cx: &mut Context<Self>) {
        self.close_popovers();
        let next = set_logo_scale_pct(&set_logo(self.flow(), None), None);
        if self.history_mut().push(next) {
            self.reconcile_after_flow_change(None, cx);
            self.set_status("Removed flowchart logo.", false, cx);
        }
    }

    pub(super) fn action_set_logo_scale_pct(&mut self, pct: Option<u16>, cx: &mut Context<Self>) {
        let next = set_logo_scale_pct(self.flow(), pct);
        if self.history_mut().push(next) {
            let effective = self.flow().effective_logo_scale_pct();
            self.reconcile_after_flow_change(None, cx);
            self.set_status(format!("Logo size set to {effective}%."), false, cx);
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
    } else {
        let bytes = write_workbook_vsdx(workbook).map_err(|e| e.to_string())?;
        write_file_atomic(path, &bytes).map_err(|e| e.to_string())
    }
}

/// Why a flowchart file could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenFailure {
    /// The bytes are not a flowchart Simpul can read.
    Unreadable,
    /// The file could not be read from disk.
    Missing,
}

/// Plain error text for a failed open: the file name only, no path or parser terms.
pub(super) fn open_failure_text(path: &std::path::Path, failure: OpenFailure) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match failure {
        OpenFailure::Unreadable => format!(
            "\"{name}\" can't be opened. It may be damaged, or it is not a Simpul, Visio, or draw.io flowchart."
        ),
        OpenFailure::Missing => format!(
            "\"{name}\" can't be opened. Check that the file still exists and that you can open it."
        ),
    }
}
