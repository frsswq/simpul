//! Shared desktop library for Simpul (`simpul-desktop`).
//!
//! Keeping all application code inside this library target leaves `src/main.rs`
//! as a thin native entrypoint, ready for future thin-launcher or multi-host
//! packaging without duplicating crate wiring.

mod camera;
mod canvas_geom;
mod editor;
mod paint;
mod theme;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use flow_core::DraftStore;
use gpui::{
    AnyWindowHandle, AppContext as _, AsyncApp, Bounds, KeyBinding, Menu, MenuItem,
    TitlebarOptions, WeakEntity, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;
use gpui_kit_assets::Assets;

const APP_ID: &str = "io.github.frsswq.simpul";

#[cfg(target_os = "linux")]
fn linux_window_icon() -> Option<Arc<image::RgbaImage>> {
    const ICON_PNG: &[u8] = include_bytes!("../assets/icons/simpul-64.png");
    image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        .ok()
        .map(|decoded| Arc::new(decoded.into_rgba8()))
}

use crate::editor::{
    CancelAction, CopySelected, CutSelected, DeleteSelected, DuplicateSelected, EditSelectedStep,
    ExportDrawio, ExportPdf, ExportPng, ExportVsdx, FlowchartEditor, NewFlow, OpenCommandPalette,
    OpenFlow, PasteClipboard, PerfConfig, Quit, Redo, RenumberSteps, SaveFlow, SaveFlowAs,
    SelectAll, StartConnectMode, StartupInspectOptions, TogglePerfHud, Undo, ZoomFit, ZoomIn,
    ZoomOut, emit_launch_mark,
};
pub use crate::editor::{
    StartupDocument, StartupOverlay, verify_desktop_state_machines,
    verify_desktop_state_machines_with_traces,
};

/// Startup configuration passed from the thin binary entrypoint to [`run_native_with_launch_options`].
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub startup_document: StartupDocument,
    pub initial_sheet: Option<usize>,
    pub window_size: Option<(f32, f32)>,
    pub select_all_on_launch: bool,
    pub select_first_step_on_launch: bool,
    pub startup_overlay: Option<StartupOverlay>,
    pub launch_marks: bool,
    pub show_perf_hud: bool,
    pub launch_origin: Instant,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            startup_document: StartupDocument::RestoreDraftOrSample,
            initial_sheet: None,
            window_size: None,
            select_all_on_launch: false,
            select_first_step_on_launch: false,
            startup_overlay: None,
            launch_marks: false,
            show_perf_hud: false,
            launch_origin: Instant::now(),
        }
    }
}

enum OpenUrlTarget {
    BeforeLaunch(Option<PathBuf>),
    Attached {
        app_cx: AsyncApp,
        window: AnyWindowHandle,
        view: WeakEntity<FlowchartEditor>,
    },
}

fn bind_shortcuts(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-z", Undo, Some("FlowchartEditor")),
        KeyBinding::new("cmd-z", Undo, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-y", Redo, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("FlowchartEditor")),
        KeyBinding::new("cmd-shift-z", Redo, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-a", SelectAll, Some("FlowchartEditor")),
        KeyBinding::new("cmd-a", SelectAll, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-c", CopySelected, Some("FlowchartEditor")),
        KeyBinding::new("cmd-c", CopySelected, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-x", CutSelected, Some("FlowchartEditor")),
        KeyBinding::new("cmd-x", CutSelected, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-v", PasteClipboard, Some("FlowchartEditor")),
        KeyBinding::new("cmd-v", PasteClipboard, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-d", DuplicateSelected, Some("FlowchartEditor")),
        KeyBinding::new("cmd-d", DuplicateSelected, Some("FlowchartEditor")),
        KeyBinding::new("delete", DeleteSelected, Some("FlowchartEditor")),
        KeyBinding::new("backspace", DeleteSelected, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-3", StartConnectMode, Some("FlowchartEditor")),
        KeyBinding::new("cmd-3", StartConnectMode, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-k", OpenCommandPalette, Some("FlowchartEditor")),
        KeyBinding::new("cmd-k", OpenCommandPalette, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-shift-p", OpenCommandPalette, Some("FlowchartEditor")),
        KeyBinding::new("cmd-shift-p", OpenCommandPalette, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-n", NewFlow, Some("FlowchartEditor")),
        KeyBinding::new("cmd-n", NewFlow, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-o", OpenFlow, Some("FlowchartEditor")),
        KeyBinding::new("cmd-o", OpenFlow, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-s", SaveFlow, Some("FlowchartEditor")),
        KeyBinding::new("cmd-s", SaveFlow, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-shift-s", SaveFlowAs, Some("FlowchartEditor")),
        KeyBinding::new("cmd-shift-s", SaveFlowAs, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-=", ZoomIn, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-+", ZoomIn, Some("FlowchartEditor")),
        KeyBinding::new("cmd-=", ZoomIn, Some("FlowchartEditor")),
        KeyBinding::new("cmd-+", ZoomIn, Some("FlowchartEditor")),
        KeyBinding::new("ctrl--", ZoomOut, Some("FlowchartEditor")),
        KeyBinding::new("cmd--", ZoomOut, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-0", ZoomFit, Some("FlowchartEditor")),
        KeyBinding::new("cmd-0", ZoomFit, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-shift-w", ZoomFit, Some("FlowchartEditor")),
        KeyBinding::new("cmd-shift-w", ZoomFit, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-q", Quit, Some("FlowchartEditor")),
        KeyBinding::new("cmd-q", Quit, Some("FlowchartEditor")),
        KeyBinding::new("f2", EditSelectedStep, Some("FlowchartEditor")),
        KeyBinding::new("escape", CancelAction, Some("FlowchartEditor")),
    ]);
}

fn register_app_menus(cx: &mut gpui::App) {
    cx.set_menus([
        Menu::new("Simpul").items([MenuItem::action("Quit Simpul", Quit)]),
        Menu::new("File").items([
            MenuItem::action("New Flowchart", NewFlow),
            MenuItem::action("Open...", OpenFlow),
            MenuItem::Separator,
            MenuItem::action("Save", SaveFlow),
            MenuItem::action("Save As...", SaveFlowAs),
            MenuItem::Separator,
            MenuItem::Submenu(Menu::new("Export").items([
                MenuItem::action("Visio (.vsdx)...", ExportVsdx),
                MenuItem::action("draw.io (.drawio)...", ExportDrawio),
                MenuItem::Separator,
                MenuItem::action("PDF Document (.pdf)...", ExportPdf),
                MenuItem::action("PNG Image (.png)...", ExportPng),
            ])),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
            MenuItem::Separator,
            MenuItem::action("Cut", CutSelected),
            MenuItem::action("Copy", CopySelected),
            MenuItem::action("Paste", PasteClipboard),
            MenuItem::action("Duplicate", DuplicateSelected),
            MenuItem::action("Delete", DeleteSelected),
            MenuItem::Separator,
            MenuItem::action("Select All", SelectAll),
            MenuItem::action("Number Shapes", RenumberSteps),
        ]),
        Menu::new("View").items([
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Fit to Window", ZoomFit),
            MenuItem::Separator,
            MenuItem::action("Toggle Performance HUD", TogglePerfHud),
            MenuItem::action("Command Palette...", OpenCommandPalette),
        ]),
    ]);
}

fn parse_open_url(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
        let decoded = percent_decode_path(path_part)?;
        Some(PathBuf::from(decoded))
    } else if !trimmed.is_empty() {
        Some(PathBuf::from(trimmed))
    } else {
        None
    }
}

fn percent_decode_path(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Single explicit startup boundary for resolving the per-user drafts directory.
#[allow(clippy::disallowed_methods)]
fn startup_drafts_dir() -> Option<PathBuf> {
    let local_app_data = std::env::var("LOCALAPPDATA").ok();
    let xdg_data_home = std::env::var("XDG_DATA_HOME").ok();
    let home = std::env::var("HOME").ok();
    DraftStore::resolve_dir(
        local_app_data.as_deref(),
        xdg_data_home.as_deref(),
        home.as_deref(),
    )
}

/// Single explicit wall-clock boundary injected into the editor for draft timestamps.
#[allow(clippy::disallowed_methods)]
fn wall_clock_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Launch the native Simpul desktop window with the built-in sample or latest draft.
pub fn run_native() {
    run_native_with_options(None, false);
}

/// Launch the native Simpul desktop window, optionally opening `initial_file` on startup.
pub fn run_native_with_path(initial_file: Option<PathBuf>) {
    run_native_with_options(initial_file, false);
}

/// Launch the native Simpul desktop window with explicit startup options.
pub fn run_native_with_options(initial_file: Option<PathBuf>, force_sample: bool) {
    let startup_document = match initial_file {
        Some(path) => StartupDocument::File(path),
        None if force_sample => StartupDocument::Sample,
        None => StartupDocument::RestoreDraftOrSample,
    };
    run_native_with_launch_options(LaunchOptions {
        startup_document,
        ..LaunchOptions::default()
    });
}

/// Launch the native Simpul desktop window with full startup and performance options.
pub fn run_native_with_launch_options(launch: LaunchOptions) {
    if launch.launch_marks {
        emit_launch_mark(launch.launch_origin, "main.entered");
    }
    let perf_config = PerfConfig {
        show_hud: launch.show_perf_hud,
        launch_marks: launch.launch_marks,
        launch_origin: launch.launch_origin,
    };
    let startup_inspect = StartupInspectOptions {
        initial_sheet: launch.initial_sheet,
        select_all: launch.select_all_on_launch,
        select_first_step: launch.select_first_step_on_launch,
        open_overlay: launch.startup_overlay,
    };
    let window_size = launch.window_size;
    let (initial_file, fallback_doc) = match launch.startup_document {
        StartupDocument::File(path) => (Some(path), StartupDocument::RestoreDraftOrSample),
        other => (None, other),
    };
    let drafts_dir = startup_drafts_dir();
    let open_slot = Rc::new(RefCell::new(OpenUrlTarget::BeforeLaunch(initial_file)));
    let open_slot_urls = Rc::clone(&open_slot);

    let app = gpui_platform::application().with_assets(Assets);
    app.on_open_urls(move |urls| {
        let Some(path) = urls.iter().find_map(|u| parse_open_url(u)) else {
            return;
        };
        let target = open_slot_urls.borrow_mut();
        match &*target {
            OpenUrlTarget::BeforeLaunch(_) => {
                drop(target);
                *open_slot_urls.borrow_mut() = OpenUrlTarget::BeforeLaunch(Some(path));
            }
            OpenUrlTarget::Attached {
                app_cx,
                window,
                view,
            } => {
                let app_cx = app_cx.clone();
                let window = *window;
                let view = view.clone();
                app_cx
                    .spawn(async move |cx| {
                        let _ = window.update(cx, |_, window, cx| {
                            let _ = view.update(cx, |editor, cx| {
                                editor.request_open_path(path, window, cx);
                            });
                        });
                    })
                    .detach();
            }
        }
    });

    app.run(move |cx| {
        cx.set_app_identity(APP_ID, "Simpul");
        gpui_component::init(cx);
        theme::register_ui_fonts(cx);
        bind_shortcuts(cx);
        register_app_menus(cx);

        let startup_document = match &mut *open_slot.borrow_mut() {
            OpenUrlTarget::BeforeLaunch(path) => path
                .take()
                .map_or_else(|| fallback_doc.clone(), StartupDocument::File),
            OpenUrlTarget::Attached { .. } => fallback_doc.clone(),
        };

        let (win_w, win_h) = window_size.unwrap_or((1360.0, 840.0));
        let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);
        #[cfg(target_os = "linux")]
        let window_icon = linux_window_icon();
        #[cfg(not(target_os = "linux"))]
        let window_icon = None;

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Simpul".into()),
                ..TitlebarOptions::default()
            }),
            app_id: Some(APP_ID.to_owned()),
            icon: window_icon,
            ..WindowOptions::default()
        };

        let open_slot_attach = Rc::clone(&open_slot);
        let app_cx = cx.to_async();
        match cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| {
                FlowchartEditor::new(
                    drafts_dir,
                    startup_document,
                    startup_inspect,
                    perf_config,
                    wall_clock_unix_secs,
                    window,
                    cx,
                )
            });
            if perf_config.launch_marks {
                emit_launch_mark(perf_config.launch_origin, "window.created");
            }
            let view_for_close = view.clone();
            window.on_window_should_close(cx, move |window, cx| {
                view_for_close.update(cx, |editor, cx| {
                    editor.handle_window_should_close(window, cx)
                })
            });
            let weak_view = view.downgrade();
            let handle = window.window_handle();
            *open_slot_attach.borrow_mut() = OpenUrlTarget::Attached {
                app_cx,
                window: handle,
                view: weak_view,
            };
            cx.new(|cx| Root::new(view, window, cx))
        }) {
            Ok(_) => {}
            Err(err) => {
                eprintln!("Failed to open Simpul window: {err}");
            }
        }
    });
}
