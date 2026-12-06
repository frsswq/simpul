//! Thin native binary entrypoint for Simpul.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::path::PathBuf;

fn main() {
    let mut initial_file: Option<PathBuf> = None;
    let mut force_sample = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--sample" {
            force_sample = true;
        } else if initial_file.is_none() && !arg.to_string_lossy().starts_with('-') {
            initial_file = Some(PathBuf::from(arg));
        }
    }
    simpul_desktop::run_native_with_options(initial_file, force_sample);
}
