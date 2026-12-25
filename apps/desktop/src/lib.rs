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
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use flow_core::DraftStore;
use rune::AppSpec;

use crate::editor::{FlowchartEditor, PerfConfig, StartupInspectOptions, emit_launch_mark};
pub use crate::editor::{
    StartupDocument, StartupOverlay, verify_desktop_state_machines,
    verify_desktop_state_machines_with_traces,
};

const APP_ID: &str = "io.github.frsswq.simpul";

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
    /// Flags forwarded verbatim to Rune's runtime (`--snap`, `--tree`, `--script`, `--strip`, etc.).
    pub rune_args: Vec<String>,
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
            rune_args: Vec::new(),
        }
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

/// Launch the native Simpul desktop window (or Rune headless snapshot/script runner).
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
    let win_size = launch.window_size.unwrap_or((1360.0, 840.0));
    let drafts_dir = startup_drafts_dir();
    let startup_document = launch.startup_document;
    let rune_args = launch.rune_args;

    let mut spec = AppSpec::without_init("Simpul", win_size, FlowchartEditor::view);
    spec.min_size = Some((720.0, 480.0));
    spec.fonts = theme::BUNDLED_UI_FONTS;
    spec.families = (theme::UI_FONT_FAMILY, theme::MONO_FONT_FAMILY);
    spec.setup = Some(FlowchartEditor::setup);
    spec.poll = Some(FlowchartEditor::poll);
    spec.on_key = Some(FlowchartEditor::on_key);

    let app = spec
        .with_init(move || {
            let editor = FlowchartEditor::new(
                drafts_dir,
                startup_document,
                startup_inspect,
                perf_config,
                win_size,
                wall_clock_unix_secs,
            );
            if perf_config.launch_marks {
                emit_launch_mark(perf_config.launch_origin, "window.created");
            }
            editor
        })
        .app_id(APP_ID)
        .on_key_capture(FlowchartEditor::on_key_capture)
        .on_key_up_capture(FlowchartEditor::on_key_up_capture)
        .on_open_files(FlowchartEditor::on_open_files)
        .on_close_request(FlowchartEditor::handle_close_request)
        .on_quit_request(FlowchartEditor::handle_quit_request)
        .args(rune_args);

    FlowchartEditor::attach_app_menus(app).run();
}
