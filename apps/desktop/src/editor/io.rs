//! Async file open, save, and `.drawio` / `.vsdx` export actions.

use std::path::{Path, PathBuf};

use flow_core::{
    Flow, FlowLogo, import_logo_bytes, load_flow_bytes, set_logo, template_for, write_drawio,
    write_file_atomic, write_flow_json, write_pdf, write_png, write_vsdx,
};
use gpui::{Context, PathPromptOptions, SharedString, Window};
use simpul_kernel::Token;

use super::state::{
    DRAFT_SLOT, DiscardIntent, EditorMode, HoverEvent, OpenEffect, OpenEvent, PageViewMode,
    SaveEffect, SaveEvent, ToolbarMenu,
};
use super::{
    ExportDrawio, ExportPdf, ExportPng, ExportVsdx, FlowchartEditor, OpenFlow, SaveFlow, SaveFlowAs,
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
            prompt: Some(SharedString::from("Open Flowchart")),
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
                        Ok(bytes) => match load_flow_bytes(&bytes) {
                            Ok(flow) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.complete_open_flow(request_id, path.clone(), flow, cx);
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.fail_open_flow(
                                        request_id,
                                        format!("Could not open flowchart file: {err}"),
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.fail_open_flow(
                                    request_id,
                                    format!("Failed to read {}: {err}", path.display()),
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

    fn complete_open_flow(
        &mut self,
        request_id: Token,
        path: PathBuf,
        flow: flow_core::Flow,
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
                    self.close_popovers();
                    self.mode = EditorMode::Idle;
                    let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
                    self.selection.clear();
                    self.selected_lane = None;
                    self.history.reset(flow.clone());
                    self.clean_snapshot = flow.clone();
                    self.doc_gen = self.doc_gen.wrapping_add(1);
                    self.current_file = Some(path.clone());
                    self.slots.update(&DRAFT_SLOT, |state| {
                        state.active_draft_id = None;
                    });
                    self.update_chrome(|chrome| chrome.page_view = PageViewMode::All);
                    self.needs_initial_fit = true;
                    self.needs_inspector_sync = true;
                    self.set_status(format!("Opened {}", path.display()), false, cx);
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

    pub(super) fn save_to_current_file_sync(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(existing_path) = self.current_file.clone() else {
            return false;
        };
        let flow = self.flow().clone();
        match write_flow_to_path(&flow, &existing_path) {
            Ok(()) => {
                self.clean_snapshot = flow;
                self.persist_active_draft();
                self.set_status(format!("Saved {}", existing_path.display()), false, cx);
                true
            }
            Err(err) => {
                self.set_status(format!("Failed to save flowchart: {err}"), true, cx);
                false
            }
        }
    }

    pub(super) fn action_save_json(
        &mut self,
        _: &SaveFlow,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_file.is_some() {
            let _ = self.save_to_current_file_sync(cx);
            return;
        }
        self.prompt_save_as(cx);
    }

    pub(super) fn action_save_as(
        &mut self,
        _: &SaveFlowAs,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_save_as(cx);
    }

    fn prompt_save_as(&mut self, cx: &mut Context<Self>) {
        let flow = self.flow().clone();

        let effects = self.save_state.step(
            &mut self.save_seq,
            SaveEvent::Begin {
                doc_gen: self.doc_gen,
            },
        );
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.vsdx", self.suggested_file_stem());
        for effect in effects {
            let SaveEffect::PromptForPath(request_id) = effect else {
                continue;
            };
            let flow = flow.clone();
            let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
            cx.spawn(async move |weak, cx| {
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
                        match write_flow_to_path(&flow, &path) {
                            Ok(()) => {
                                let _ = weak.update(cx, |this, cx| {
                                    let effects = this.save_state.step(
                                        &mut this.save_seq,
                                        SaveEvent::Saved {
                                            request_id,
                                            current_doc_gen: this.doc_gen,
                                        },
                                    );
                                    for eff in effects {
                                        if matches!(eff, SaveEffect::AttachCurrentFile) {
                                            this.current_file = Some(path.clone());
                                            this.clean_snapshot = flow.clone();
                                            this.persist_active_draft();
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
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.drawio", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("drawio");
                    }
                    let xml = write_drawio(&flow);
                    match write_file_atomic(&path, xml.as_bytes()) {
                        Ok(()) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Exported draw.io file to {}", path.display()),
                                    false,
                                    cx,
                                );
                            });
                        }
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Failed to write draw.io file: {err}"),
                                    true,
                                    cx,
                                );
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

    pub(super) fn action_export_vsdx(
        &mut self,
        _: &ExportVsdx,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.vsdx", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("vsdx");
                    }
                    match write_vsdx(&flow) {
                        Ok(bytes) => match write_file_atomic(&path, &bytes) {
                            Ok(()) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Exported Visio file to {}", path.display()),
                                        false,
                                        cx,
                                    );
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Failed to write Visio file: {err}"),
                                        true,
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Failed to build Visio archive: {err}"),
                                    true,
                                    cx,
                                );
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

    pub(super) fn action_export_pdf(
        &mut self,
        _: &ExportPdf,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.pdf", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("pdf");
                    }
                    match write_pdf(&flow) {
                        Ok(bytes) => match write_file_atomic(&path, &bytes) {
                            Ok(()) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Exported PDF to {}", path.display()),
                                        false,
                                        cx,
                                    );
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Failed to write PDF file: {err}"),
                                        true,
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(format!("Failed to render PDF: {err}"), true, cx);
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

    pub(super) fn action_export_png(
        &mut self,
        _: &ExportPng,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_chrome(|chrome| chrome.toolbar_menu = ToolbarMenu::Closed);
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.png", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("png");
                    }
                    match write_png(&flow) {
                        Ok(bytes) => match write_file_atomic(&path, &bytes) {
                            Ok(()) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Exported PNG to {}", path.display()),
                                        false,
                                        cx,
                                    );
                                });
                            }
                            Err(err) => {
                                let _ = weak.update(cx, |this, cx| {
                                    this.set_status(
                                        format!("Failed to write PNG file: {err}"),
                                        true,
                                        cx,
                                    );
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(format!("Failed to render PNG: {err}"), true, cx);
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
                            if this.history.push(next) {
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
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.set_status(
                            format!("Failed to read {}: {err}", path.display()),
                            true,
                            cx,
                        );
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn action_reset_logo(&mut self, cx: &mut Context<Self>) {
        self.close_popovers();
        let next = set_logo(self.flow(), None);
        if self.history.push(next) {
            self.reconcile_after_flow_change(None, cx);
            self.set_status("Restored default flowchart logo.", false, cx);
        }
    }

    pub(super) fn action_hide_logo(&mut self, cx: &mut Context<Self>) {
        self.close_popovers();
        let next = set_logo(self.flow(), Some(FlowLogo::Hidden));
        if self.history.push(next) {
            self.reconcile_after_flow_change(None, cx);
            self.set_status("Hidden flowchart logo.", false, cx);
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
        let template = template_for(&self.flow().template);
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

fn write_flow_to_path(flow: &Flow, path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("drawio") => {
            let xml = write_drawio(flow);
            write_file_atomic(path, xml.as_bytes()).map_err(|e| e.to_string())
        }
        Some("json") => {
            let json = write_flow_json(flow).map_err(|e| e.to_string())?;
            write_file_atomic(path, json.as_bytes()).map_err(|e| e.to_string())
        }
        _ => {
            let bytes = write_vsdx(flow).map_err(|e| e.to_string())?;
            write_file_atomic(path, &bytes).map_err(|e| e.to_string())
        }
    }
}
