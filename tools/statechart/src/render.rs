//! Markdown and Mermaid rendering of the extracted state machines.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::model::{EnumInfo, Source, Transition};

/// Enums with more variants than this draw unrestricted sources from one `any state` node.
const WILDCARD_NODE_THRESHOLD: usize = 8;
const ANY_NODE: &str = "AnyState";
const MAX_GUARD_CHARS: usize = 44;

type RowKey = (Source, String, String, Vec<String>, Vec<String>);

/// Render the full Markdown document.
pub(crate) fn render(machines: &[&EnumInfo], transitions: &[Transition]) -> String {
    let mut rows: BTreeMap<&str, BTreeMap<RowKey, BTreeSet<String>>> = BTreeMap::new();
    for t in transitions {
        let key = (
            t.source.clone(),
            t.target.clone(),
            t.trigger.clone(),
            t.guards.clone(),
            t.effects.clone(),
        );
        rows.entry(t.enum_name.as_str())
            .or_default()
            .entry(key)
            .or_default()
            .insert(t.file.clone());
    }

    let mut out = String::new();
    out.push_str(HEADER);
    out.push_str("| Machine | States | Transitions | Source |\n| --- | --- | --- | --- |\n");
    for m in machines {
        let count = rows.get(m.name.as_str()).map_or(0, BTreeMap::len);
        let _ = writeln!(
            out,
            "| [`{name}`](#{anchor}) | {states} | {count} | [`{file}`](../{file}) |",
            name = m.name,
            anchor = m.name.to_lowercase(),
            states = m.variants.len(),
            file = m.file,
        );
    }
    for m in machines {
        let empty = BTreeMap::new();
        render_machine(&mut out, m, rows.get(m.name.as_str()).unwrap_or(&empty));
    }
    out
}

fn render_machine(out: &mut String, m: &EnumInfo, rows: &BTreeMap<RowKey, BTreeSet<String>>) {
    let _ = writeln!(out, "\n## `{}`\n", m.name);
    if !m.doc.is_empty() {
        let _ = writeln!(out, "{}\n", m.doc);
    }
    let _ = writeln!(out, "Source: [`{f}`](../{f})\n", f = m.file);

    out.push_str("```mermaid\nstateDiagram-v2\n    direction LR\n");
    if let Some(initial) = &m.default {
        let _ = writeln!(out, "    [*] --> {initial}");
    }
    for v in &m.variants {
        let _ = writeln!(out, "    {}", v.name);
    }
    let use_any_node = m.variants.len() > WILDCARD_NODE_THRESHOLD;
    let mut edges: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for (source, target, trigger, guards, effects) in rows.keys() {
        let label = diagram_label(trigger, guards, effects);
        for from in expand_source(m, source, target, use_any_node) {
            edges
                .entry((from, target.clone()))
                .or_default()
                .insert(label.clone());
        }
    }
    if edges.keys().any(|(from, _)| from == ANY_NODE) {
        let _ = writeln!(out, "    state \"any state\" as {ANY_NODE}");
        out.push_str("    classDef wildcard stroke-dasharray: 4 4\n");
        let _ = writeln!(out, "    class {ANY_NODE} wildcard");
    }
    for ((from, to), labels) in &edges {
        let joined = labels.iter().cloned().collect::<Vec<_>>().join("<br/>");
        let _ = writeln!(out, "    {from} --> {to} : {joined}");
    }
    out.push_str("```\n\n");

    out.push_str("| State | Data |\n| --- | --- |\n");
    for v in &m.variants {
        let initial = if m.default.as_deref() == Some(v.name.as_str()) {
            " (initial)"
        } else {
            ""
        };
        let data = if v.fields.is_empty() {
            "-".to_owned()
        } else {
            format!("`{}`", cell(&v.fields))
        };
        let _ = writeln!(out, "| `{}`{initial} | {data} |", v.name);
    }

    if rows.is_empty() {
        out.push_str("\nNo transitions found.\n");
        return;
    }
    out.push_str("\n| From | To | Trigger | Guard | Effects | Where |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- |\n");
    for ((source, target, trigger, guards, effects), files) in rows {
        let from = match source {
            Source::Any => "any".to_owned(),
            Source::Only(set) => set
                .iter()
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", "),
        };
        let guard = if guards.is_empty() {
            "-".to_owned()
        } else {
            format!("`{}`", cell(&guards.join(" and ")))
        };
        let effect = if effects.is_empty() {
            "-".to_owned()
        } else {
            effects
                .iter()
                .map(|e| format!("`{e}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let place = files
            .iter()
            .map(|f| format!("`{}`", short_path(f)))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "| {from} | `{target}` | `{trigger}` | {guard} | {effect} | {place} |"
        );
    }
}

fn expand_source(m: &EnumInfo, source: &Source, target: &str, use_any_node: bool) -> Vec<String> {
    match source {
        Source::Only(set) => set.iter().cloned().collect(),
        Source::Any if use_any_node => vec![ANY_NODE.to_owned()],
        Source::Any => m
            .variants
            .iter()
            .filter(|v| v.name != target)
            .map(|v| v.name.clone())
            .collect(),
    }
}

fn diagram_label(trigger: &str, guards: &[String], effects: &[String]) -> String {
    let mut label = trigger.to_owned();
    if !guards.is_empty() {
        let shortened: Vec<String> = guards.iter().map(|g| truncate(g)).collect();
        let _ = write!(label, " [{}]", shortened.join(" and "));
    }
    if !effects.is_empty() {
        let _ = write!(label, " / {}", effects.join(", "));
    }
    mermaid_safe(&label)
}

fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_GUARD_CHARS {
        return text.to_owned();
    }
    let head: String = text.chars().take(MAX_GUARD_CHARS - 1).collect();
    format!("{}…", head.trim_end())
}

fn mermaid_safe(text: &str) -> String {
    text.replace("::", ".")
        .replace(':', ".")
        .replace(';', ",")
        .replace('#', "")
        .replace('"', "'")
        .replace('{', "(")
        .replace('}', ")")
        .replace(">=", "≥")
        .replace("<=", "≤")
        .replace('>', "›")
        .replace('<', "‹")
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

fn short_path(file: &str) -> &str {
    file.strip_prefix("apps/desktop/src/").unwrap_or(file)
}

const HEADER: &str = "<!-- Generated by `cargo run -p simpul-statechart`. Do not edit this file manually. -->

# State Machines

This file shows the explicit state machines of the editor.
The `simpul-statechart` tool makes this file from the Rust source code with `syn`.
Do not edit this file manually.

## How this file stays current

- Run `cargo run -p simpul-statechart` to write this file again.
- `./scripts/guardrails.sh` runs `cargo run -p simpul-statechart -- --check` and fails when this file does not agree with the source code.
- CI runs the same guardrail script.
- The `.githooks/pre-commit` hook writes this file again and stages it before each commit.
  Enable the hook one time with `git config core.hooksPath .githooks`.

## How to read the diagrams

- An enum is a state machine when its name ends with `State` or `Mode` and the code assigns one of its variants.
- A transition is an assignment of a variant: `x = E::V`, `*self = Self::V`, `slots.insert(&SLOT, E::V)`, `obj.set_x(E::V)`, or `std::mem::replace(&mut x, E::V)`.
- The source state comes from the enclosing `match` arm, `if let`, `matches!`, `==` or `!=` comparison, or `let ... else` pattern.
- A label has the format `trigger [guard] / effects`.
- Inside the enum's own `impl`, the trigger is the `*Event` variant or the method name, and the label shows guards and `*Effect` variants.
- Outside the enum's own `impl`, the trigger is the name of the function that does the assignment.
- When no pattern limits the source state, the transition can start from each state.
  A small enum shows one edge from each other state.
  An enum with more than 8 states shows one edge from the dashed `any state` node.
- The tool does not interpret predicate methods such as `is_idle()`.
  Thus, some host transitions show a wider source set than the real code permits.

## Summary

";
