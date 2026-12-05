//! Async file open, save, and `.drawio` / `.vsdx` export actions.

use std::path::PathBuf;

use flow_core::{parse_flow_json, template_for, write_drawio, write_flow_json, write_vsdx};
use gpui::{Context, PathPromptOptions, SharedString, Window};
use simpul_kernel::Token;

use super::state::{EditorMode, HoverEvent, OpenEffect, OpenEvent};
use super::{ExportDrawio, ExportVsdx, FlowchartEditor, OpenFlow, SaveFlow};

impl FlowchartEditor {
    pub(super) fn action_open(
        &mut self,
        _: &OpenFlow,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                    match std::fs::read_to_string(&path) {
                        Ok(content) => match parse_flow_json(&content) {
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
                    self.mode = EditorMode::Idle;
                    let _ = self.hover.step(&mut self.hover_seq, HoverEvent::Clear);
                    self.selection.clear();
                    self.selected_lane = None;
                    self.history.reset(flow.clone());
                    self.doc_gen = self.doc_gen.wrapping_add(1);
                    self.current_file = Some(path.clone());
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

    pub(super) fn action_save_json(
        &mut self,
        _: &SaveFlow,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flow = self.flow().clone();
        let dir = self.default_dialog_dir();
        let suggested = format!("{}.json", self.suggested_file_stem());
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            match result {
                Ok(Some(mut path)) => {
                    if path.extension().is_none() {
                        path.set_extension("json");
                    }
                    match write_flow_json(&flow).and_then(|json| {
                        std::fs::write(&path, json)
                            .map_err(|e| flow_core::FlowError::Validation(e.to_string()))
                    }) {
                        Ok(()) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.current_file = Some(path.clone());
                                this.set_status(format!("Saved {}", path.display()), false, cx);
                            });
                        }
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_status(
                                    format!("Failed to save flowchart: {err}"),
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
                        this.set_status(format!("Save dialog unavailable: {err}"), true, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn action_export_drawio(
        &mut self,
        _: &ExportDrawio,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                    match std::fs::write(&path, xml) {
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
                        Ok(bytes) => match std::fs::write(&path, bytes) {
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

    fn default_dialog_dir(&self) -> PathBuf {
        self.current_file
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn suggested_file_stem(&self) -> String {
        let template = template_for(&self.flow().template);
        let raw = self
            .flow()
            .fields
            .get(template.code_field)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.flow()
                    .fields
                    .get(template.title_field)
                    .filter(|s| !s.trim().is_empty())
            })
            .map_or("flowchart", String::as_str);
        let clean: String = raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        if clean.is_empty() {
            "flowchart".to_owned()
        } else {
            clean
        }
    }
}
