//! ISO 5807:1985 semantic flowchart audit for live non-blocking diagnostics.
//!
//! Mirrors the core flow-semantics checks from `jalur` (terminator degrees, labeled Decision
//! exits, reachability from `Start`, reverse reachability to `End`, and self-loop rejection)
//! in pure Rust for Simpul's Outline sidebar and verification tools.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::model::{Flow, Line, Step, StepKind};

/// Severity of an ISO 5807 semantic diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AuditSeverity {
    Error,
    Warning,
}

/// Machine-readable category for an ISO 5807 semantic finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AuditCode {
    MissingStart,
    MissingEnd,
    StartHasIncoming,
    StartNoOutgoing,
    EndHasOutgoing,
    EndNoIncoming,
    DecisionTooFewBranches,
    DecisionUnlabeledBranch,
    UnreachableStep,
    DeadEndStep,
    SelfLoop,
}

/// One semantic diagnostic tied to the flowchart, a specific step, or a connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowDiagnostic {
    pub(crate) code: AuditCode,
    pub severity: AuditSeverity,
    pub step_id: Option<String>,
    pub line_id: Option<String>,
    pub message: String,
}

/// Complete ISO 5807 audit result for a [`Flow`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FlowAudit {
    pub diagnostics: Vec<FlowDiagnostic>,
}

impl FlowAudit {
    pub fn is_clean(&self) -> bool {
        self.diagnostics.is_empty()
    }

    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == AuditSeverity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == AuditSeverity::Warning)
            .count()
    }
}

fn step_label(step: &Step) -> String {
    let trimmed = step.text.trim();
    if trimmed.is_empty() {
        step.kind.default_text().to_owned()
    } else if trimmed.chars().count() > 28 {
        let prefix: String = trimmed.chars().take(27).collect();
        format!("{prefix}...")
    } else {
        trimmed.to_owned()
    }
}

fn bfs_reachable<'a>(seeds: &[&'a str], adj: &HashMap<&'a str, Vec<&'a str>>) -> HashSet<&'a str> {
    let mut visited: HashSet<&'a str> = HashSet::new();
    let mut queue: VecDeque<&'a str> = VecDeque::new();
    for &seed in seeds {
        if visited.insert(seed) {
            queue.push_back(seed);
        }
    }
    while let Some(cur) = queue.pop_front() {
        if let Some(neighbors) = adj.get(cur) {
            for &next in neighbors {
                if visited.insert(next) {
                    queue.push_back(next);
                }
            }
        }
    }
    visited
}

/// Audit `flow` against core ISO 5807:1985 flowchart rules.
pub fn audit_flow(flow: &Flow) -> FlowAudit {
    if flow.steps.is_empty() {
        return FlowAudit::default();
    }

    let by_id: HashMap<&str, &Step> = flow.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut outgoing_lines: HashMap<&str, Vec<&Line>> = HashMap::new();
    let mut incoming_count: HashMap<&str, usize> = HashMap::new();
    let mut fwd_adj: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut rev_adj: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut diagnostics: Vec<FlowDiagnostic> = Vec::new();

    for line in &flow.lines {
        let from_id = line.from.step.as_str();
        let to_id = line.to.step.as_str();
        if !by_id.contains_key(from_id) || !by_id.contains_key(to_id) {
            continue;
        }
        if from_id == to_id {
            let name = by_id
                .get(from_id)
                .map_or_else(String::new, |s| step_label(s));
            diagnostics.push(FlowDiagnostic {
                code: AuditCode::SelfLoop,
                severity: AuditSeverity::Error,
                step_id: Some(from_id.to_owned()),
                line_id: Some(line.id.clone()),
                message: format!("\"{name}\" connects directly to itself"),
            });
            continue;
        }
        outgoing_lines.entry(from_id).or_default().push(line);
        *incoming_count.entry(to_id).or_insert(0) += 1;
        fwd_adj.entry(from_id).or_default().push(to_id);
        rev_adj.entry(to_id).or_default().push(from_id);
    }

    let start_ids: Vec<&str> = flow
        .steps
        .iter()
        .filter(|s| s.kind == StepKind::Start)
        .map(|s| s.id.as_str())
        .collect();
    let end_ids: Vec<&str> = flow
        .steps
        .iter()
        .filter(|s| s.kind == StepKind::End)
        .map(|s| s.id.as_str())
        .collect();

    if start_ids.is_empty() {
        diagnostics.push(FlowDiagnostic {
            code: AuditCode::MissingStart,
            severity: AuditSeverity::Warning,
            step_id: None,
            line_id: None,
            message: "No Start terminator in this sheet".to_owned(),
        });
    }
    if end_ids.is_empty() {
        diagnostics.push(FlowDiagnostic {
            code: AuditCode::MissingEnd,
            severity: AuditSeverity::Warning,
            step_id: None,
            line_id: None,
            message: "No End terminator in this sheet".to_owned(),
        });
    }

    let reachable_from_start = (!start_ids.is_empty()).then(|| bfs_reachable(&start_ids, &fwd_adj));
    let can_reach_end = (!end_ids.is_empty()).then(|| bfs_reachable(&end_ids, &rev_adj));

    for step in &flow.steps {
        let sid = step.id.as_str();
        let name = step_label(step);
        let inc = incoming_count.get(sid).copied().unwrap_or(0);
        let outs = outgoing_lines.get(sid).map_or(&[][..], Vec::as_slice);

        match step.kind {
            StepKind::Start => {
                if inc > 0 {
                    diagnostics.push(FlowDiagnostic {
                        code: AuditCode::StartHasIncoming,
                        severity: AuditSeverity::Error,
                        step_id: Some(step.id.clone()),
                        line_id: None,
                        message: format!("Start \"{name}\" should not have incoming connectors"),
                    });
                }
                if outs.is_empty() {
                    diagnostics.push(FlowDiagnostic {
                        code: AuditCode::StartNoOutgoing,
                        severity: AuditSeverity::Error,
                        step_id: Some(step.id.clone()),
                        line_id: None,
                        message: format!("Start \"{name}\" has no outgoing connector"),
                    });
                }
            }
            StepKind::End => {
                if !outs.is_empty() {
                    diagnostics.push(FlowDiagnostic {
                        code: AuditCode::EndHasOutgoing,
                        severity: AuditSeverity::Error,
                        step_id: Some(step.id.clone()),
                        line_id: None,
                        message: format!("End \"{name}\" should not have outgoing connectors"),
                    });
                }
                if inc == 0 {
                    diagnostics.push(FlowDiagnostic {
                        code: AuditCode::EndNoIncoming,
                        severity: AuditSeverity::Error,
                        step_id: Some(step.id.clone()),
                        line_id: None,
                        message: format!("End \"{name}\" has no incoming connector"),
                    });
                }
            }
            StepKind::Decision => {
                if outs.len() < 2 {
                    diagnostics.push(FlowDiagnostic {
                        code: AuditCode::DecisionTooFewBranches,
                        severity: AuditSeverity::Error,
                        step_id: Some(step.id.clone()),
                        line_id: None,
                        message: format!("Decision \"{name}\" needs at least 2 outgoing branches"),
                    });
                }
                for line in outs {
                    if line.label.as_deref().is_none_or(|l| l.trim().is_empty()) {
                        diagnostics.push(FlowDiagnostic {
                            code: AuditCode::DecisionUnlabeledBranch,
                            severity: AuditSeverity::Error,
                            step_id: Some(step.id.clone()),
                            line_id: Some(line.id.clone()),
                            message: format!("Decision \"{name}\" has an unlabeled branch"),
                        });
                    }
                }
            }
            StepKind::Process | StepKind::Subprocess => {}
        }

        if let Some(ref reachable) = reachable_from_start
            && step.kind != StepKind::Start
            && !reachable.contains(sid)
        {
            diagnostics.push(FlowDiagnostic {
                code: AuditCode::UnreachableStep,
                severity: AuditSeverity::Warning,
                step_id: Some(step.id.clone()),
                line_id: None,
                message: format!("\"{name}\" is unreachable from Start"),
            });
        }

        if let Some(ref reaches_end) = can_reach_end
            && step.kind != StepKind::End
            && !reaches_end.contains(sid)
        {
            diagnostics.push(FlowDiagnostic {
                code: AuditCode::DeadEndStep,
                severity: AuditSeverity::Warning,
                step_id: Some(step.id.clone()),
                line_id: None,
                message: format!("\"{name}\" cannot reach an End step"),
            });
        }
    }

    diagnostics.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.step_id.cmp(&b.step_id))
            .then_with(|| a.line_id.cmp(&b.line_id))
            .then_with(|| a.message.cmp(&b.message))
    });

    FlowAudit { diagnostics }
}
