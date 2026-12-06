//! Generate `docs/statechart.md` from the state-machine enums in the Rust source.
//!
//! Usage:
//! - `cargo run -p simpul-statechart` writes the file.
//! - `cargo run -p simpul-statechart -- --check` fails when the file is stale.

mod enums;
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
}

fn main() -> ExitCode {
    let mode = match std::env::args().nth(1).as_deref() {
        None => Mode::Write,
        Some("--check") => Mode::Check,
        Some(other) => {
            eprintln!("unknown argument `{other}`; usage: statechart [--check]");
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
    let rendered = generate(&root)?;
    let output = root.join(OUTPUT);
    let current = fs::read_to_string(&output).unwrap_or_default();
    match mode {
        Mode::Check if current == rendered => Ok(()),
        Mode::Check => Err(format!(
            "{OUTPUT} is stale; run `cargo run -p simpul-statechart` and commit the result"
        )),
        Mode::Write if current == rendered => {
            println!("{OUTPUT} is up to date");
            Ok(())
        }
        Mode::Write => {
            fs::write(&output, rendered).map_err(|e| format!("cannot write {OUTPUT}: {e}"))?;
            println!("wrote {OUTPUT}");
            Ok(())
        }
    }
}

fn workspace_root() -> PathBuf {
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

fn collect_rs(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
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
