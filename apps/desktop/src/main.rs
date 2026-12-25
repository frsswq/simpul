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
    if (320.0..=7680.0).contains(&w) && (240.0..=4320.0).contains(&h) {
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
        "outline" => Some(StartupOverlay::Outline),
        _ => None,
    }
}

/// Returns true for Rune tooling flags that consume a following argument when not using `=`.
fn rune_flag_takes_value(flag: &str) -> bool {
    matches!(
        flag,
        "--snap"
            | "--plan"
            | "--scene"
            | "--variant"
            | "--at"
            | "--size"
            | "--stage"
            | "--scale"
            | "--theme"
            | "--prefer"
            | "--text-scale"
            | "--scroll-bars"
            | "--font-smoothing"
            | "--script"
            | "--frames"
            | "--start"
            | "--fps"
            | "--shutter"
            | "--video-fps"
            | "--until-idle"
            | "--max-duration"
            | "--clip-out"
            | "--out"
            | "--video"
            | "--codec"
            | "--prores"
            | "--crf"
            | "--bitrate"
            | "--duration"
            | "--keys-theme"
            | "--desktop"
            | "--tree"
            | "--tree-at"
            | "--html"
            | "--html-template"
            | "--html-widths"
            | "--trace"
            | "--window-script"
            | "--inspect-socket"
            | "--strip"
            | "--crop"
            | "--every"
            | "--cols"
    )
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
    let mut rune_args: Vec<String> = Vec::new();

    let mut args = std::env::args_os().skip(1).peekable();
    while let Some(arg) = args.next() {
        let s = arg.to_string_lossy().into_owned();
        match s.as_str() {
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
                    let v = val.to_string_lossy().into_owned();
                    window_size = parse_window_size(&v);
                    if window_size.is_some() {
                        rune_args.push("--size".to_owned());
                        rune_args.push(v);
                    }
                }
            }
            "--open-overlay" => {
                if let Some(val) = args.next() {
                    startup_overlay = parse_overlay(&val.to_string_lossy());
                }
            }
            other if other.starts_with('-') => {
                let takes_val = !other.contains('=') && rune_flag_takes_value(other);
                if other == "--size"
                    && let Some(next) = args.peek()
                    && window_size.is_none()
                {
                    window_size = parse_window_size(&next.to_string_lossy());
                } else if let Some(val) = other.strip_prefix("--size=")
                    && window_size.is_none()
                {
                    window_size = parse_window_size(val);
                }
                rune_args.push(s);
                if takes_val && let Some(next) = args.next() {
                    rune_args.push(next.to_string_lossy().into_owned());
                }
            }
            _ => {
                if matches!(startup_document, StartupDocument::RestoreDraftOrSample) {
                    startup_document = StartupDocument::File(PathBuf::from(arg));
                }
            }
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
        rune_args,
    });
}
