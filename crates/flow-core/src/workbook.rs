//! Multi-sheet Visio-style workbook model, invariants, pure edits, and backward-compatible JSON I/O.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::edits::new_flow;
use crate::model::Flow;
use crate::parse::{FlowError, parse_flow_json};

/// A single named flowchart sheet inside a [`Workbook`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sheet {
    pub id: String,
    pub name: String,
    pub flow: Flow,
}

/// Multi-sheet flowchart workbook corresponding to Visio multi-page `.vsdx` and draw.io `<mxfile>` tabs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workbook {
    pub sheets: Vec<Sheet>,
    #[serde(default)]
    pub active_sheet: usize,
}

impl Workbook {
    /// Wrap a single `Flow` into a one-sheet workbook.
    pub fn from_single_flow(flow: Flow, name: Option<String>) -> Self {
        let sheet_name = name
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Page-1".to_owned());
        Self {
            sheets: vec![Sheet {
                id: "sheet-1".to_owned(),
                name: sheet_name,
                flow,
            }],
            active_sheet: 0,
        }
    }

    /// Active sheet reference (falls back to sheet 0 if out of range).
    pub fn active(&self) -> Option<&Sheet> {
        self.sheets
            .get(self.active_sheet)
            .or_else(|| self.sheets.first())
    }

    /// Active flow reference.
    pub fn active_flow(&self) -> Option<&Flow> {
        self.active().map(|s| &s.flow)
    }

    /// Validate structural invariants across the workbook and every contained sheet.
    pub fn check_invariants(&self) -> Result<(), String> {
        if self.sheets.is_empty() {
            return Err("AtLeastOneSheet violated: workbook has no sheets".to_owned());
        }
        if self.active_sheet >= self.sheets.len() {
            return Err(format!(
                "ValidActiveSheet violated: active_sheet {} out of range (len {})",
                self.active_sheet,
                self.sheets.len()
            ));
        }
        let mut ids = HashSet::with_capacity(self.sheets.len());
        for (idx, sheet) in self.sheets.iter().enumerate() {
            if sheet.id.trim().is_empty() {
                return Err(format!("sheets[{idx}] has empty id"));
            }
            if !ids.insert(sheet.id.as_str()) {
                return Err(format!("duplicate sheet id \"{}\"", sheet.id));
            }
            if sheet.name.trim().is_empty() {
                return Err(format!("sheets[{idx}] has empty name"));
            }
            sheet
                .flow
                .check_invariants()
                .map_err(|e| format!("sheet \"{}\": {e}", sheet.name))?;
        }
        Ok(())
    }

    /// Allocate a fresh unique sheet ID (`"sheet-N"`).
    pub fn next_sheet_id(&self) -> String {
        let taken: HashSet<&str> = self.sheets.iter().map(|s| s.id.as_str()).collect();
        let mut n = self.sheets.len() + 1;
        loop {
            let candidate = format!("sheet-{n}");
            if !taken.contains(candidate.as_str()) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Allocate a fresh unique default Visio sheet name (`"Page-N"`).
    pub fn next_sheet_name(&self) -> String {
        let taken: HashSet<&str> = self.sheets.iter().map(|s| s.name.as_str()).collect();
        let mut n = self.sheets.len() + 1;
        loop {
            let candidate = format!("Page-{n}");
            if !taken.contains(candidate.as_str()) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Return a new workbook with a fresh blank SOP sheet appended and activated.
    pub fn with_added_sheet(&self, name: Option<String>) -> Self {
        let mut out = self.clone();
        let id = out.next_sheet_id();
        let sheet_name = name
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| out.next_sheet_name());
        let mut flow = new_flow("sop");
        flow.id.clone_from(&id);
        out.sheets.push(Sheet {
            id,
            name: sheet_name,
            flow,
        });
        out.active_sheet = out.sheets.len() - 1;
        out
    }

    /// Return a new workbook with sheet `idx` duplicated right after `idx` and activated.
    pub fn with_duplicated_sheet(&self, idx: usize) -> Self {
        let Some(src) = self.sheets.get(idx) else {
            return self.clone();
        };
        let mut out = self.clone();
        let id = out.next_sheet_id();
        let copy_name = unique_copy_name(&out.sheets, &src.name);
        let mut flow = src.flow.clone();
        flow.id.clone_from(&id);
        let insert_at = (idx + 1).min(out.sheets.len());
        out.sheets.insert(
            insert_at,
            Sheet {
                id,
                name: copy_name,
                flow,
            },
        );
        out.active_sheet = insert_at;
        out
    }

    /// Return a new workbook with sheet `idx` renamed (blank names are ignored).
    pub fn with_renamed_sheet(&self, idx: usize, new_name: String) -> Self {
        let trimmed = new_name.trim();
        if trimmed.is_empty() || idx >= self.sheets.len() {
            return self.clone();
        }
        let mut out = self.clone();
        trimmed.clone_into(&mut out.sheets[idx].name);
        out
    }

    /// Return a new workbook with sheet `idx` removed (no-op if only one sheet remains).
    pub fn with_deleted_sheet(&self, idx: usize) -> Self {
        if self.sheets.len() <= 1 || idx >= self.sheets.len() {
            return self.clone();
        }
        let mut out = self.clone();
        out.sheets.remove(idx);
        if out.active_sheet >= out.sheets.len() {
            out.active_sheet = out.sheets.len() - 1;
        } else if idx < out.active_sheet {
            out.active_sheet = out.active_sheet.saturating_sub(1);
        }
        out
    }

    /// Move sheet at `from` to `to` while preserving which sheet is active.
    pub fn with_moved_sheet(&self, from: usize, to: usize) -> Self {
        if from >= self.sheets.len() || to >= self.sheets.len() || from == to {
            return self.clone();
        }
        let mut out = self.clone();
        let active_id = out.sheets[out.active_sheet].id.clone();
        let sheet = out.sheets.remove(from);
        out.sheets.insert(to, sheet);
        if let Some(pos) = out.sheets.iter().position(|s| s.id == active_id) {
            out.active_sheet = pos;
        }
        out
    }
}

fn unique_copy_name(sheets: &[Sheet], base: &str) -> String {
    let taken: HashSet<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
    let first = format!("{base} (Copy)");
    if !taken.contains(first.as_str()) {
        return first;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} ({n})");
        if !taken.contains(candidate.as_str()) {
            return candidate;
        }
        n += 1;
    }
}

#[derive(Debug, Deserialize)]
struct WireSheet {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    flow: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct WireWorkbook {
    sheets: Vec<WireSheet>,
    #[serde(default)]
    active_sheet: usize,
}

/// Parse a workbook JSON document (or seamlessly upgrade a legacy single-`Flow` JSON document).
pub fn parse_workbook_json(input: &str) -> Result<Workbook, FlowError> {
    let raw: serde_json::Value = serde_json::from_str(input)?;
    if raw.get("sheets").is_some() {
        let wire: WireWorkbook = serde_json::from_value(raw)?;
        if wire.sheets.is_empty() {
            return Err(FlowError::Validation(
                "workbook must contain at least one sheet".to_owned(),
            ));
        }
        let mut sheets = Vec::with_capacity(wire.sheets.len());
        let mut used_ids: HashSet<String> = HashSet::new();
        for (idx, ws) in wire.sheets.into_iter().enumerate() {
            let flow_str = serde_json::to_string(&ws.flow)?;
            let flow = parse_flow_json(&flow_str)?;
            let mut id = ws.id.trim().to_owned();
            if id.is_empty() || used_ids.contains(&id) {
                let mut n = idx + 1;
                loop {
                    let cand = format!("sheet-{n}");
                    if !used_ids.contains(&cand) {
                        id = cand;
                        break;
                    }
                    n += 1;
                }
            }
            used_ids.insert(id.clone());
            let name = {
                let t = ws.name.trim();
                if t.is_empty() {
                    format!("Page-{}", idx + 1)
                } else {
                    t.to_owned()
                }
            };
            sheets.push(Sheet { id, name, flow });
        }
        let active_sheet = wire.active_sheet.min(sheets.len() - 1);
        let wb = Workbook {
            sheets,
            active_sheet,
        };
        wb.check_invariants().map_err(FlowError::Validation)?;
        return Ok(wb);
    }

    let flow = parse_flow_json(input)?;
    Ok(Workbook::from_single_flow(flow, None))
}

/// Serialize a [`Workbook`] to pretty-printed JSON.
pub fn write_workbook_json(workbook: &Workbook) -> Result<String, FlowError> {
    workbook.check_invariants().map_err(FlowError::Validation)?;
    Ok(serde_json::to_string_pretty(workbook)?)
}
