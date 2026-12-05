//! Async file open, save, and `.drawio` / `.vsdx` export actions.

use std::path::PathBuf;

use flow_core::{parse_flow_json, template_for, write_drawio, write_flow_json, write_vsdx};
use gpui::{Context, PathPromptOptions, SharedString, Window};

use super::state::{EditorMode, OpenCompletion};
use super::{ExportDrawio, ExportVsdx, FlowchartEditor, OpenFlow, SaveFlow};

impl FlowchartEditor {
    pub(super) fn action_open(
        &mut self,
        _: &OpenFlow,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request_id = self
            .open_state
            .begin(&mut self.next_open_request_id, self.doc_gen);
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(SharedString::from("Open Flowchart")),
        });
        cx.spawn(async move |weak, cx| {
            let Ok(result) = rx.await else {
                let _ = weak.update(cx, |this, _cx| {
                    this.open_state.finish_if_current(request_id);
                });
                return;
            };
            match result {
                Ok(Some(paths)) => {
                    let Some(path) = paths.into_iter().next() else {
                        let _ = weak.update(cx, |this, _cx| {
                            this.open_state.finish_if_current(request_id);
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
                                    if this.open_state.finish_if_current(request_id) {
                                        this.set_status(
                                            format!("Could not open flowchart file: {err}"),
                                            true,
                                            cx,
                                        );
                                    }
                                });
                            }
                        },
                        Err(err) => {
                            let _ = weak.update(cx, |this, cx| {
                                if this.open_state.finish_if_current(request_id) {
                                    this.set_status(
                                        format!("Failed to read {}: {err}", path.display()),
                                        true,
                                        cx,
                                    );
                                }
                            });
                        }
                    }
                }
                Ok(None) => {
                    let _ = weak.update(cx, |this, _cx| {
                        this.open_state.finish_if_current(request_id);
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        if this.open_state.finish_if_current(request_id) {
                            this.set_status(
                                format!("File open dialog unavailable: {err}"),
                                true,
                                cx,
                            );
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn complete_open_flow(
        &mut self,
        request_id: u64,
        path: PathBuf,
        flow: flow_core::Flow,
        cx: &mut Context<Self>,
    ) {
        match self.open_state.resolve_loaded(request_id, self.doc_gen) {
            OpenCompletion::Accept => {
                self.mode = EditorMode::Idle;
                self.hover.clear();
                self.selection.clear();
                self.history.reset(flow);
                self.doc_gen = self.doc_gen.wrapping_add(1);
                self.current_file = Some(path.clone());
                self.needs_initial_fit = true;
                self.needs_inspector_sync = true;
                self.set_status(format!("Opened {}", path.display()), false, cx);
            }
            OpenCompletion::StaleDocChanged => {
                self.set_status(
                    format!(
                        "Ignored {} because the current flowchart changed while the open dialog was active.",
                        path.display()
                    ),
                    false,
                    cx,
                );
            }
            OpenCompletion::Superseded => {}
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
