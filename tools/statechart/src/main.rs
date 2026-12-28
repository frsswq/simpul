//! Generate `docs/statechart.md` from the state-machine enums in the Rust source,
//! and audit workspace crate `pub` exports for dead code.
//!
//! Usage:
//! - `cargo run -p simpul-statechart` writes `docs/statechart.md`.
//! - `cargo run -p simpul-statechart -- --check` fails when `docs/statechart.md` is stale.
//! - `cargo run -p simpul-statechart -- --check-exports` fails on unused `pub` crate exports.

mod enums;
mod exports;
mod model;
mod render;
mod transitions;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::model::EnumInfo;

/// Source roots scanned for state enums and transitions, relative to the workspace root.
const SCAN_ROOTS: &[&str] = &["apps", "crates"];
/// Path fragments excluded from the scan (verification drivers set states directly).
const EXCLUDED: &[&str] = &["/state/verify/", "/examples/", "/target/"];
const OUTPUT: &str = "docs/statechart.md";

enum Mode {
    Write,
    Check,
    CheckExports,
}

fn main() -> ExitCode {
    let mode = match std::env::args().nth(1).as_deref() {
        None => Mode::Write,
        Some("--check") => Mode::Check,
        Some("--check-exports") => Mode::CheckExports,
        Some(other) => {
            eprintln!("unknown argument `{other}`; usage: statechart [--check | --check-exports]");
            return ExitCode::from(2);
        }
    };
    match run(&mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("statechart: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(mode: &Mode) -> Result<(), String> {
    let root = workspace_root();
    match mode {
        Mode::CheckExports => exports::check_unused_exports(&root),
        Mode::Check => {
            let rendered = generate(&root)?;
            let output = root.join(OUTPUT);
            let current = fs::read_to_string(&output).unwrap_or_default();
            if current == rendered {
                Ok(())
            } else {
                Err(format!(
                    "{OUTPUT} is stale; run `cargo run -p simpul-statechart` and commit the result"
                ))
            }
        }
        Mode::Write => {
            let rendered = generate(&root)?;
            let output = root.join(OUTPUT);
            let current = fs::read_to_string(&output).unwrap_or_default();
            if current == rendered {
                println!("{OUTPUT} is up to date");
                Ok(())
            } else {
                fs::write(&output, rendered).map_err(|e| format!("cannot write {OUTPUT}: {e}"))?;
                println!("wrote {OUTPUT}");
                Ok(())
            }
        }
    }
}

fn workspace_root() -> PathBuf {
    if let Ok(dir) = std::env::var("BUILD_WORKSPACE_DIRECTORY") {
        return PathBuf::from(dir);
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn generate(root: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    for scan in SCAN_ROOTS {
        collect_rs(root, &root.join(scan), &mut files)?;
    }
    files.sort();

    let mut parsed = Vec::with_capacity(files.len());
    for rel in files {
        let text =
            fs::read_to_string(root.join(&rel)).map_err(|e| format!("cannot read {rel}: {e}"))?;
        let file = syn::parse_file(&text).map_err(|e| format!("cannot parse {rel}: {e}"))?;
        parsed.push((rel, file));
    }

    let mut enums: BTreeMap<String, EnumInfo> = BTreeMap::new();
    let mut order = 0;
    for (rel, file) in &parsed {
        enums::collect_enums(file, rel, &mut order, &mut enums)?;
    }

    let mut all = Vec::new();
    for (rel, file) in &parsed {
        all.extend(transitions::extract(file, rel, &enums));
    }
    all.sort();

    let mut machines: Vec<&EnumInfo> = enums
        .values()
        .filter(|e| e.variants.len() >= 2 && all.iter().any(|t| t.enum_name == e.name))
        .collect();
    machines.sort_by_key(|e| e.order);
    Ok(render::render(&machines, &all))
}

pub(crate) fn collect_rs(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot list {}: {e}", dir.display()))?
            .path();
        let rel = path
            .strip_prefix(root)
            .map_err(|e| format!("path outside workspace: {e}"))?
            .to_string_lossy()
            .replace('\\', "/");
        if EXCLUDED.iter().any(|x| format!("/{rel}/").contains(x)) {
            continue;
        }
        if path.is_dir() {
            collect_rs(root, &path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(rel);
        }
    }
    Ok(())
}
