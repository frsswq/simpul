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

use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use flow_core::DraftStore;
use gpui::{
    AppContext as _, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, px, size,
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

pub use crate::editor::verify_desktop_state_machines;
use crate::editor::{
    CancelAction, CopySelected, CutSelected, DeleteSelected, DuplicateSelected, EditSelectedStep,
    FlowchartEditor, NewFlow, OpenCommandPalette, OpenFlow, PasteClipboard, Redo, SaveFlow,
    SaveFlowAs, SelectAll, StartConnectMode, Undo, ZoomFit, ZoomIn, ZoomOut,
};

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
        KeyBinding::new("f2", EditSelectedStep, Some("FlowchartEditor")),
        KeyBinding::new("escape", CancelAction, Some("FlowchartEditor")),
    ]);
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

/// Launch the native Simpul desktop window with the built-in sample flowchart.
pub fn run_native() {
    run_native_with_path(None);
}

/// Launch the native Simpul desktop window, optionally opening `initial_file` on startup.
pub fn run_native_with_path(initial_file: Option<PathBuf>) {
    let drafts_dir = startup_drafts_dir();
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx| {
            cx.set_app_identity(APP_ID, "Simpul");
            gpui_component::init(cx);
            theme::register_ui_fonts(cx);
            bind_shortcuts(cx);

            let bounds = Bounds::centered(None, size(px(1360.0), px(840.0)), cx);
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

            let drafts_dir_for_window = drafts_dir.clone();
            let initial_file_for_window = initial_file.clone();
            if let Err(err) = cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| {
                    FlowchartEditor::new(
                        drafts_dir_for_window,
                        initial_file_for_window,
                        wall_clock_unix_secs,
                        window,
                        cx,
                    )
                });
                let view_for_close = view.clone();
                window.on_window_should_close(cx, move |window, cx| {
                    view_for_close.update(cx, |editor, cx| {
                        editor.handle_window_should_close(window, cx)
                    })
                });
                cx.new(|cx| Root::new(view, window, cx))
            }) {
                eprintln!("Failed to open Simpul window: {err}");
            }
        });
}
