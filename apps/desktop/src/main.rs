//! Thin native binary entrypoint for Simpul.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::path::PathBuf;
use std::time::Instant;

use simpul_desktop::LaunchOptions;

fn main() {
    let launch_origin = Instant::now();
    let mut initial_file: Option<PathBuf> = None;
    let mut force_sample = false;
    let mut launch_marks = false;
    let mut show_perf_hud = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--sample" {
            force_sample = true;
        } else if arg == "--launch-marks" {
            launch_marks = true;
        } else if arg == "--perf" {
            show_perf_hud = true;
        } else if initial_file.is_none() && !arg.to_string_lossy().starts_with('-') {
            initial_file = Some(PathBuf::from(arg));
        }
    }
    simpul_desktop::run_native_with_launch_options(LaunchOptions {
        initial_file,
        force_sample,
        launch_marks,
        show_perf_hud,
        launch_origin,
    });
}
