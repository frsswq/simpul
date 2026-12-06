//! Thin native binary entrypoint for Simpul.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::path::PathBuf;

fn main() {
    let initial_file = std::env::args_os()
        .skip(1)
        .find(|arg| !arg.to_string_lossy().starts_with('-'))
        .map(PathBuf::from);
    simpul_desktop::run_native_with_path(initial_file);
}
