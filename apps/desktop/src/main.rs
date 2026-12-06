//! Thin native binary entrypoint for Simpul.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::path::PathBuf;
use std::time::Instant;

use simpul_desktop::{LaunchOptions, StartupDocument, StartupOverlay};

fn parse_window_size(raw: &str) -> Option<(f32, f32)> {
    let (w, h) = raw.split_once('x').or_else(|| raw.split_once('X'))?;
    let w = w.trim().parse::<f32>().ok()?;
    let h = h.trim().parse::<f32>().ok()?;
    if w >= 320.0 && h >= 240.0 && w <= 7680.0 && h <= 4320.0 {
        Some((w, h))
    } else {
        None
    }
}

fn parse_overlay(raw: &str) -> Option<StartupOverlay> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "export" => Some(StartupOverlay::Export),
        "font" | "font-family" => Some(StartupOverlay::FontFamily),
        "palette" | "command-palette" => Some(StartupOverlay::CommandPalette),
        "doc" | "document" => Some(StartupOverlay::DocumentCallout),
        _ => None,
    }
}

fn main() {
    let launch_origin = Instant::now();
    let mut startup_document = StartupDocument::RestoreDraftOrSample;
    let mut initial_sheet: Option<usize> = None;
    let mut window_size: Option<(f32, f32)> = None;
    let mut select_all_on_launch = false;
    let mut select_first_step_on_launch = false;
    let mut startup_overlay: Option<StartupOverlay> = None;
    let mut launch_marks = false;
    let mut show_perf_hud = false;

    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let s = arg.to_string_lossy();
        match s.as_ref() {
            "--sample" => startup_document = StartupDocument::Sample,
            "--worst-case" => startup_document = StartupDocument::WorstCase,
            "--launch-marks" => launch_marks = true,
            "--perf" => show_perf_hud = true,
            "--select-all" => select_all_on_launch = true,
            "--select-first" => select_first_step_on_launch = true,
            "--sheet" => {
                if let Some(val) = args.next()
                    && let Ok(n) = val.to_string_lossy().parse::<usize>()
                    && n >= 1
                {
                    initial_sheet = Some(n - 1);
                }
            }
            "--window-size" => {
                if let Some(val) = args.next() {
                    window_size = parse_window_size(&val.to_string_lossy());
                }
            }
            "--open-overlay" => {
                if let Some(val) = args.next() {
                    startup_overlay = parse_overlay(&val.to_string_lossy());
                }
            }
            other if !other.starts_with('-') => {
                if matches!(startup_document, StartupDocument::RestoreDraftOrSample) {
                    startup_document = StartupDocument::File(PathBuf::from(arg));
                }
            }
            _ => {}
        }
    }

    simpul_desktop::run_native_with_launch_options(LaunchOptions {
        startup_document,
        initial_sheet,
        window_size,
        select_all_on_launch,
        select_first_step_on_launch,
        startup_overlay,
        launch_marks,
        show_perf_hud,
        launch_origin,
    });
}
