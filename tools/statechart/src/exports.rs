//! Deterministic workspace dead-code check for `pub` crate exports.
//!
//! Parses every top-level `pub` re-export, `pub mod`, and `pub` item in
//! `crates/flow-core/src/lib.rs` and `crates/simpul-kernel/src/lib.rs` via `syn`,
//! and verifies each is referenced by production consumers (`apps/desktop/src/`
//! or `tools/bench/src/`, excluding verification harnesses under `/state/verify/`
//! and `/examples/`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{Ident, Item, Path as SynPath, UseTree, Visibility};

use crate::collect_rs;

/// Library crates whose top-level `pub` surface is audited.
const AUDITED_CRATES: &[(&str, &str)] = &[
    ("flow_core", "crates/flow-core/src/lib.rs"),
    ("simpul_kernel", "crates/simpul-kernel/src/lib.rs"),
];

/// Production consumer source roots (verification harnesses under `/state/verify/` and
/// `/examples/` are excluded by `collect_rs`).
const CONSUMER_ROOTS: &[&str] = &["apps/desktop/src", "tools/bench/src"];

/// Small explicit allowlist for non-UI / structural exports:
/// - Public return, field, error, or associated types required by Rust's `private_interfaces`
///   rules even when callers consume them structurally without spelling the type name.
/// - Intentional verification, TLA+ conformance, and CLI example hooks exercised by
///   `verify_core` and `export_sample`.
const ALLOWLIST: &[(&str, &str, &str)] = &[
    // --- simpul-kernel structural types ---
    (
        "simpul_kernel",
        "EffectsIter",
        "IntoIterator::IntoIter associated type of Effects",
    ),
    // --- flow-core public return/field/error types ---
    (
        "flow_core",
        "ColumnBand",
        "ComputedLayout::columns element type",
    ),
    (
        "flow_core",
        "ConnectionPort",
        "step_connection_ports return element type",
    ),
    ("flow_core", "DraftRecord", "DraftStore::load return type"),
    ("flow_core", "FlowError", "load_workbook_bytes error type"),
    (
        "flow_core",
        "FlowPage",
        "split_flow_pages return element type",
    ),
    ("flow_core", "FrameSpec", "Template::frame field type"),
    (
        "flow_core",
        "HeaderLayoutMetrics",
        "compute_header_metrics return type",
    ),
    (
        "flow_core",
        "HopsMetrics",
        "line_hops_with_metrics return type",
    ),
    ("flow_core", "LaneBox", "Frame::lanes element type"),
    (
        "flow_core",
        "LaneLayout",
        "ComputedLayout::lanes element type",
    ),
    ("flow_core", "LayoutSpacing", "Flow::spacing field type"),
    ("flow_core", "LibraryError", "DraftStore error type"),
    ("flow_core", "LogoError", "import_logo_bytes error type"),
    (
        "flow_core",
        "OffPageDirection",
        "OffPageConnector::direction field type",
    ),
    (
        "flow_core",
        "OpcBadgeLayout",
        "compute_opc_layouts return element type",
    ),
    (
        "flow_core",
        "RenderError",
        "write_pdf / write_png error type",
    ),
    (
        "flow_core",
        "RouteMetrics",
        "LayoutMetrics::route field type",
    ),
    (
        "flow_core",
        "TextStyle",
        "Flow/Step/Lane/Line typography style field type",
    ),
    (
        "flow_core",
        "VsdxError",
        "write_vsdx / write_workbook_vsdx error type",
    ),
    // --- flow-core intentional verification / TLA+ conformance / CLI example hooks ---
    (
        "flow_core",
        "OccupiedSegment",
        "verify_core obstacle router verification hook",
    ),
    (
        "flow_core",
        "RawPlacedStep",
        "verify_core freeform quantization verification hook",
    ),
    (
        "flow_core",
        "add_lane",
        "FlowDocument.tla conformance and verify_core edit hook",
    ),
    (
        "flow_core",
        "auto_page_break_columns",
        "verify_core auto-pagination verification hook",
    ),
    (
        "flow_core",
        "end_point_rect",
        "verify_core layout endpoint verification hook",
    ),
    (
        "flow_core",
        "expand_step_lane_span",
        "verify_core multi-lane span verification hook",
    ),
    (
        "flow_core",
        "layout_flow",
        "verify_core, verify_desktop, and export_sample layout hook",
    ),
    (
        "flow_core",
        "line_hops",
        "verify_core and export_sample crossing-hop hook",
    ),
    (
        "flow_core",
        "load_flow_bytes",
        "verify_core and export_sample single-flow load hook",
    ),
    (
        "flow_core",
        "off_page_tag",
        "verify_core OPC badge tag verification hook",
    ),
    (
        "flow_core",
        "path_through",
        "verify_core manual-via routing verification hook",
    ),
    (
        "flow_core",
        "quantize_steps_to_grid",
        "verify_core freeform quantization hook",
    ),
    (
        "flow_core",
        "read_drawio",
        "verify_core direct draw.io reader hook",
    ),
    (
        "flow_core",
        "read_vsdx",
        "verify_core direct VSDX reader hook",
    ),
    (
        "flow_core",
        "resolve_all_line_sides",
        "verify_core port-resolution verification hook",
    ),
    (
        "flow_core",
        "route_orthogonal_avoiding",
        "verify_core obstacle-avoiding router hook",
    ),
    (
        "flow_core",
        "set_lanes",
        "FlowDocument.tla conformance and verify_core lane hook",
    ),
    (
        "flow_core",
        "set_step_end_lane",
        "FlowDocument.tla conformance and verify_core multi-lane hook",
    ),
    (
        "flow_core",
        "set_step_lane_span",
        "verify_core multi-lane span verification hook",
    ),
    (
        "flow_core",
        "simplify",
        "verify_core polyline simplification verification hook",
    ),
    (
        "flow_core",
        "step_visual_bottom_rect",
        "verify_core lane bottom-padding invariant hook",
    ),
    (
        "flow_core",
        "step_visual_right_rect",
        "verify_core column right-padding invariant hook",
    ),
    (
        "flow_core",
        "svg_path_with_hops",
        "verify_core SVG crossing-hop path hook",
    ),
    (
        "flow_core",
        "write_pdf_paginated",
        "verify_core paginated PDF export hook",
    ),
    (
        "flow_core",
        "write_svg_pages",
        "verify_core paginated SVG export hook",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ExportKind {
    Mod,
    Symbol,
}

struct ConsumerUsage {
    idents: HashSet<String>,
    qualified_mods: HashSet<(String, String)>,
}

struct UsageVisitor {
    usage: ConsumerUsage,
}

impl<'ast> Visit<'ast> for UsageVisitor {
    fn visit_ident(&mut self, ident: &'ast Ident) {
        self.usage.idents.insert(ident.to_string());
    }

    fn visit_path(&mut self, path: &'ast SynPath) {
        let mut iter = path.segments.iter();
        if let (Some(first), Some(second)) = (iter.next(), iter.next()) {
            self.usage
                .qualified_mods
                .insert((first.ident.to_string(), second.ident.to_string()));
        }
        visit::visit_path(self, path);
    }

    fn visit_use_tree(&mut self, tree: &'ast UseTree) {
        if let UseTree::Path(p) = tree {
            let crate_name = p.ident.to_string();
            match &*p.tree {
                UseTree::Path(sub) => {
                    self.usage
                        .qualified_mods
                        .insert((crate_name, sub.ident.to_string()));
                }
                UseTree::Name(sub) => {
                    self.usage
                        .qualified_mods
                        .insert((crate_name, sub.ident.to_string()));
                }
                UseTree::Rename(sub) => {
                    self.usage
                        .qualified_mods
                        .insert((crate_name, sub.ident.to_string()));
                }
                UseTree::Group(group) => {
                    for item in &group.items {
                        if let UseTree::Path(sub) = item {
                            self.usage
                                .qualified_mods
                                .insert((crate_name.clone(), sub.ident.to_string()));
                        }
                    }
                }
                UseTree::Glob(_) => {}
            }
        }
        visit::visit_use_tree(self, tree);
    }
}

fn collect_use_exports(
    tree: &UseTree,
    out: &mut BTreeSet<String>,
    rel: &str,
) -> Result<(), String> {
    match tree {
        UseTree::Path(p) => collect_use_exports(&p.tree, out, rel),
        UseTree::Group(g) => {
            for item in &g.items {
                collect_use_exports(item, out, rel)?;
            }
            Ok(())
        }
        UseTree::Name(n) => {
            out.insert(n.ident.to_string());
            Ok(())
        }
        UseTree::Rename(r) => {
            out.insert(r.rename.to_string());
            Ok(())
        }
        UseTree::Glob(_) => Err(format!(
            "{rel}: wildcard `pub use *` is disallowed (list explicit exports so dead code is detectable)"
        )),
    }
}

fn collect_crate_exports(
    root: &Path,
    rel: &str,
) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let text = fs::read_to_string(root.join(rel)).map_err(|e| format!("cannot read {rel}: {e}"))?;
    let file = syn::parse_file(&text).map_err(|e| format!("cannot parse {rel}: {e}"))?;

    let mut mods = BTreeSet::new();
    let mut symbols = BTreeSet::new();

    for item in &file.items {
        match item {
            Item::Mod(m) if matches!(m.vis, Visibility::Public(_)) => {
                mods.insert(m.ident.to_string());
            }
            Item::Use(u) if matches!(u.vis, Visibility::Public(_)) => {
                collect_use_exports(&u.tree, &mut symbols, rel)?;
            }
            Item::Fn(f) if matches!(f.vis, Visibility::Public(_)) => {
                symbols.insert(f.sig.ident.to_string());
            }
            Item::Struct(s) if matches!(s.vis, Visibility::Public(_)) => {
                symbols.insert(s.ident.to_string());
            }
            Item::Enum(e) if matches!(e.vis, Visibility::Public(_)) => {
                symbols.insert(e.ident.to_string());
            }
            Item::Const(c) if matches!(c.vis, Visibility::Public(_)) => {
                symbols.insert(c.ident.to_string());
            }
            Item::Static(s) if matches!(s.vis, Visibility::Public(_)) => {
                symbols.insert(s.ident.to_string());
            }
            Item::Type(t) if matches!(t.vis, Visibility::Public(_)) => {
                symbols.insert(t.ident.to_string());
            }
            Item::Trait(t) if matches!(t.vis, Visibility::Public(_)) => {
                symbols.insert(t.ident.to_string());
            }
            _ => {}
        }
    }

    Ok((mods, symbols))
}

fn scan_production_consumers(root: &Path) -> Result<ConsumerUsage, String> {
    let mut files = Vec::new();
    for consumer in CONSUMER_ROOTS {
        collect_rs(root, &root.join(consumer), &mut files)?;
    }
    files.sort();

    let mut visitor = UsageVisitor {
        usage: ConsumerUsage {
            idents: HashSet::new(),
            qualified_mods: HashSet::new(),
        },
    };
    for rel in files {
        let text =
            fs::read_to_string(root.join(&rel)).map_err(|e| format!("cannot read {rel}: {e}"))?;
        let file = syn::parse_file(&text).map_err(|e| format!("cannot parse {rel}: {e}"))?;
        visitor.visit_file(&file);
    }
    Ok(visitor.usage)
}

pub(crate) fn check_unused_exports(root: &Path) -> Result<(), String> {
    let usage = scan_production_consumers(root)?;

    let mut allow_map: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for &(crate_name, sym, reason) in ALLOWLIST {
        if allow_map.insert((crate_name, sym), reason).is_some() {
            return Err(format!("duplicate ALLOWLIST entry for {crate_name}::{sym}"));
        }
    }

    let mut errors = Vec::new();
    let mut exported_all: BTreeSet<(String, String, ExportKind)> = BTreeSet::new();

    for &(crate_name, lib_rel) in AUDITED_CRATES {
        let (mods, symbols) = collect_crate_exports(root, lib_rel)?;

        for m in mods {
            exported_all.insert((crate_name.to_owned(), m.clone(), ExportKind::Mod));
            let used = usage
                .qualified_mods
                .contains(&(crate_name.to_owned(), m.clone()));
            let allowed = allow_map.contains_key(&(crate_name, m.as_str()));
            if !used && !allowed {
                errors.push(format!(
                    "unused `pub mod {m}` in {lib_rel} (make it private `mod {m};` and tighten internal visibilities)"
                ));
            }
        }

        for sym in symbols {
            exported_all.insert((crate_name.to_owned(), sym.clone(), ExportKind::Symbol));
            let used = usage.idents.contains(&sym);
            let allowed = allow_map.contains_key(&(crate_name, sym.as_str()));
            if !used && !allowed {
                errors.push(format!(
                    "unused `pub` export `{crate_name}::{sym}` in {lib_rel} (not referenced in apps/desktop/src or tools/bench/src; tighten to `pub(crate)` or remove)"
                ));
            }
            if used && allowed {
                errors.push(format!(
                    "stale ALLOWLIST entry `{crate_name}::{sym}` is now referenced in production code; remove it from tools/statechart/src/exports.rs"
                ));
            }
        }
    }

    for &(crate_name, sym, _reason) in ALLOWLIST {
        let still_exported = exported_all
            .iter()
            .any(|(c, s, _)| c == crate_name && s == sym);
        if !still_exported {
            errors.push(format!(
                "stale ALLOWLIST entry `{crate_name}::{sym}` is no longer exported; remove it from tools/statechart/src/exports.rs"
            ));
        }
    }

    if !errors.is_empty() {
        return Err(format!(
            "found {} dead/stale crate export issue(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ));
    }

    Ok(())
}
