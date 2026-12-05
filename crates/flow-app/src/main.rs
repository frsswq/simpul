//! Native desktop swimlane flowchart editor built with GPUI and `gpui-component`.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod camera;
mod canvas_geom;
mod editor;
mod paint;
mod theme;

use gpui::{
    AppContext as _, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;
use gpui_kit_assets::Assets;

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

fn main() {
    gpui_platform::application().with_assets(Assets).run(|cx| {
        gpui_component::init(cx);
        theme::register_ui_fonts(cx);
        bind_shortcuts(cx);

        let bounds = Bounds::centered(None, size(px(1360.0), px(840.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Simpul".into()),
                ..TitlebarOptions::default()
            }),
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
