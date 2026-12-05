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

#[cfg(target_os = "linux")]
use std::sync::Arc;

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

use crate::editor::{
    CancelAction, DeleteSelected, EditSelectedStep, FlowchartEditor, NewFlow, OpenFlow, Redo,
    SaveFlow, Undo, ZoomFit, ZoomIn, ZoomOut,
};

fn bind_shortcuts(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-z", Undo, Some("FlowchartEditor")),
        KeyBinding::new("cmd-z", Undo, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-y", Redo, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("FlowchartEditor")),
        KeyBinding::new("cmd-shift-z", Redo, Some("FlowchartEditor")),
        KeyBinding::new("delete", DeleteSelected, Some("FlowchartEditor")),
        KeyBinding::new("backspace", DeleteSelected, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-n", NewFlow, Some("FlowchartEditor")),
        KeyBinding::new("cmd-n", NewFlow, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-o", OpenFlow, Some("FlowchartEditor")),
        KeyBinding::new("cmd-o", OpenFlow, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-s", SaveFlow, Some("FlowchartEditor")),
        KeyBinding::new("cmd-s", SaveFlow, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-=", ZoomIn, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-+", ZoomIn, Some("FlowchartEditor")),
        KeyBinding::new("ctrl--", ZoomOut, Some("FlowchartEditor")),
        KeyBinding::new("ctrl-0", ZoomFit, Some("FlowchartEditor")),
        KeyBinding::new("f2", EditSelectedStep, Some("FlowchartEditor")),
        KeyBinding::new("enter", EditSelectedStep, Some("FlowchartEditor")),
        KeyBinding::new("escape", CancelAction, Some("FlowchartEditor")),
    ]);
}

/// Launch the native Simpul desktop window.
pub fn run_native() {
    gpui_platform::application().with_assets(Assets).run(|cx| {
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

        if let Err(err) = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| FlowchartEditor::new(window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        }) {
            eprintln!("Failed to open Simpul window: {err}");
        }
    });
}
