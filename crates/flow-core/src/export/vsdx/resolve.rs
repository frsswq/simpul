//! Visio shape resolution, master inheritance, relationship parsing, and connector endpoint mapping.

use std::collections::{HashMap, HashSet};

use crate::model::{Rect, StepKind};
use crate::style::PX_PER_INCH;

use super::parse::{MasterDefaults, RawConnect, RawShape};

#[derive(Debug, Clone)]
pub(super) struct ResolvedShape<'a> {
    pub raw: &'a RawShape,
    pub master_name: String,
    pub categories: String,
    pub rect: Rect,
    pub depends: Vec<(usize, Vec<usize>)>,
}

#[derive(Default)]
pub(super) struct ConnectorEnds<'a> {
    pub begin: Option<&'a RawConnect>,
    pub end: Option<&'a RawConnect>,
}

pub(super) fn resolve_shape<'a>(
    raw: &'a RawShape,
    masters: &HashMap<String, MasterDefaults>,
    page_height_in: f64,
) -> ResolvedShape<'a> {
    let master = raw.master_id.as_deref().and_then(|id| masters.get(id));
    let master_name = master.map_or_else(String::new, |m| m.name_u.clone());
    let categories = raw
        .user
        .get("msvShapeCategories")
        .cloned()
        .or_else(|| master.map(|m| m.categories.clone()))
        .unwrap_or_default();

    let width_in = raw
        .width
        .or_else(|| master.and_then(|m| m.width))
        .unwrap_or(1.0);
    let height_in = raw
        .height
        .or_else(|| master.and_then(|m| m.height))
        .unwrap_or(0.75);
    let loc_pin_x = raw
        .loc_pin_x
        .or_else(|| master.and_then(|m| m.loc_pin_x))
        .unwrap_or(width_in / 2.0);
    let loc_pin_y = raw
        .loc_pin_y
        .or_else(|| master.and_then(|m| m.loc_pin_y))
        .unwrap_or(height_in / 2.0);
    let pin_x = raw.pin_x.unwrap_or(0.0);
    let pin_y = raw.pin_y.unwrap_or(0.0);

    let left_in = pin_x - loc_pin_x;
    let top_in = pin_y + (height_in - loc_pin_y);
    let rect = Rect::new(
        left_in * PX_PER_INCH,
        (page_height_in - top_in) * PX_PER_INCH,
        width_in.abs() * PX_PER_INCH,
        height_in.abs() * PX_PER_INCH,
    );

    let depends = raw
        .relationships
        .as_deref()
        .map_or_default(parse_depends_on);

    ResolvedShape {
        raw,
        master_name,
        categories,
        rect,
        depends,
    }
}

pub(super) fn is_cff_container(s: &ResolvedShape<'_>) -> bool {
    s.master_name.eq_ignore_ascii_case("CFF Container")
        || s.categories.contains("CFF Container")
        || s.raw.name_u.eq_ignore_ascii_case("CFF Container")
}

pub(super) fn is_swimlane_list(s: &ResolvedShape<'_>) -> bool {
    s.master_name.eq_ignore_ascii_case("Swimlane List")
        || s.raw.name_u.eq_ignore_ascii_case("Swimlane List")
}

pub(super) fn is_swimlane(s: &ResolvedShape<'_>) -> bool {
    s.master_name.eq_ignore_ascii_case("Swimlane")
        || s.categories.split(';').any(|c| c.trim() == "Swimlane")
}

pub(super) fn is_structural_chrome(s: &ResolvedShape<'_>) -> bool {
    if matches!(
        s.raw.props.get("SimpulRole").map(String::as_str),
        Some(
            "logo"
                | "logo-image"
                | "code"
                | "title"
                | "title-border"
                | "lane-divider"
                | "off-page-connector"
                | "off-page-ref"
        )
    ) {
        return true;
    }
    let m = s.master_name.to_ascii_lowercase();
    m == "phase list"
        || m == "separator"
        || m.contains("off-page")
        || s.raw.name_u.eq_ignore_ascii_case("Logo")
        || s.raw.name_u.eq_ignore_ascii_case("Phase List")
        || s.raw.name_u.eq_ignore_ascii_case("Separator")
        || s.raw.name_u.eq_ignore_ascii_case("Off-page reference")
}

pub(super) fn is_connector(s: &ResolvedShape<'_>) -> bool {
    s.master_name.to_ascii_lowercase().contains("connector")
        || (s.raw.begin_x.is_some() && s.raw.end_x.is_some())
}

pub(super) fn extract_group_heading(raw: &RawShape) -> String {
    if let Some(sub) = raw
        .subshapes
        .iter()
        .find(|s| s.master_shape.as_deref() == Some("7") && !clean_visio_text(&s.text).is_empty())
    {
        return clean_visio_text(&sub.text);
    }
    for sub in &raw.subshapes {
        let cleaned = clean_visio_text(&sub.text);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    clean_visio_text(&raw.text)
}

pub(super) fn clean_visio_text(text: &str) -> String {
    text.trim_end_matches(['\r', '\n']).to_owned()
}

pub(super) fn infer_step_kind(s: &ResolvedShape<'_>, in_deg: usize, out_deg: usize) -> StepKind {
    let m = s.master_name.to_ascii_lowercase();
    if m.contains("decision") || m.contains("diamond") {
        return StepKind::Decision;
    }
    if m.contains("subprocess") || m.contains("predefined") {
        return StepKind::Subprocess;
    }
    if m.contains("start") || m.contains("end") || m.contains("terminator") {
        if let Some(tag) = s.raw.props.get("SimpulKind").map(String::as_str) {
            if tag == "start" {
                return StepKind::Start;
            }
            if tag == "end" {
                return StepKind::End;
            }
        }
        let lower = clean_visio_text(&s.raw.text).trim().to_ascii_lowercase();
        let looks_like_end = lower == "end"
            || lower == "finish"
            || lower == "stop"
            || lower == "selesai"
            || (in_deg > 0 && out_deg == 0);
        return if looks_like_end {
            StepKind::End
        } else {
            StepKind::Start
        };
    }
    if m.contains("process") {
        return StepKind::Process;
    }
    if let Some(tag) = s.raw.props.get("SimpulKind").map(String::as_str) {
        return match tag {
            "decision" => StepKind::Decision,
            "subprocess" => StepKind::Subprocess,
            "start" => StepKind::Start,
            "end" => StepKind::End,
            _ => StepKind::Process,
        };
    }
    StepKind::Process
}

pub(super) fn find_callout_target(
    callout: &ResolvedShape<'_>,
    step_sheet_to_idx: &HashMap<usize, usize>,
    step_id_to_idx: &HashMap<String, usize>,
    step_rects: &[Rect],
    dx: f64,
    dy: f64,
) -> Option<usize> {
    for (code, refs) in &callout.depends {
        if *code == 6 {
            for &target_sheet in refs {
                if let Some(&idx) = step_sheet_to_idx.get(&target_sheet) {
                    return Some(idx);
                }
            }
        }
    }
    if let Some(pid) = callout.raw.props.get("ParentStepId")
        && let Some(&idx) = step_id_to_idx.get(pid)
    {
        return Some(idx);
    }
    let shifted = Rect::new(
        callout.rect.x + dx,
        callout.rect.y + dy,
        callout.rect.width,
        callout.rect.height,
    );
    step_rects.iter().position(|step| {
        let expanded = Rect::new(
            step.x - 12.0,
            step.y - 12.0,
            step.width + 48.0,
            step.height + 48.0,
        );
        shifted.intersects(expanded)
    })
}

pub(super) fn group_connects(connects: &[RawConnect]) -> HashMap<usize, ConnectorEnds<'_>> {
    let mut map: HashMap<usize, ConnectorEnds<'_>> = HashMap::new();
    for rec in connects {
        let entry = map.entry(rec.from_sheet).or_default();
        if rec.from_cell == "BeginX" {
            entry.begin = Some(rec);
        } else if rec.from_cell == "EndX" {
            entry.end = Some(rec);
        }
    }
    map
}

fn parse_depends_on(formula: &str) -> Vec<(usize, Vec<usize>)> {
    let mut out = Vec::new();
    let mut rest = formula;
    while let Some(pos) = rest.find("DEPENDSON(") {
        let after = &rest[pos + "DEPENDSON(".len()..];
        let mut depth = 1usize;
        let mut end = after.len();
        for (i, ch) in after.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = &after[..end];
        let mut parts = body.split(',');
        if let Some(code_str) = parts.next()
            && let Ok(code) = code_str.trim().parse::<usize>()
        {
            let mut refs = Vec::new();
            for token in parts {
                let t = token.trim();
                if let Some(after_sheet) = t.strip_prefix("Sheet.") {
                    let digits: String = after_sheet
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect();
                    if let Ok(id) = digits.parse::<usize>() {
                        refs.push(id);
                    }
                }
            }
            out.push((code, refs));
        }
        rest = &after[end.min(after.len())..];
    }
    out
}

pub(super) fn compute_frame_offset(
    lane_sheets: &[&ResolvedShape<'_>],
    step_shapes: &[&ResolvedShape<'_>],
    top_y: f64,
    body_min_x: f64,
) -> (f64, f64) {
    if let Some(first_lane) = lane_sheets.first() {
        let shift_y = if (first_lane.rect.y - top_y).abs() < 0.5 {
            0.0
        } else {
            top_y - first_lane.rect.y
        };
        let base_shift_x = if first_lane.rect.x.abs() < 0.5 {
            0.0
        } else {
            -first_lane.rect.x
        };
        let min_step_x = step_shapes
            .iter()
            .map(|s| s.rect.x + base_shift_x)
            .fold(f64::INFINITY, f64::min);
        let shift_x = if min_step_x.is_finite() && min_step_x < body_min_x {
            base_shift_x + (body_min_x + 32.0) - min_step_x
        } else {
            base_shift_x
        };
        (shift_x, shift_y)
    } else {
        let min_x = step_shapes
            .iter()
            .map(|s| s.rect.x)
            .fold(f64::INFINITY, f64::min);
        let min_y = step_shapes
            .iter()
            .map(|s| s.rect.y)
            .fold(f64::INFINITY, f64::min);
        let shift_x = if min_x.is_finite() && min_x < body_min_x {
            (body_min_x + 32.0) - min_x
        } else {
            0.0
        };
        let shift_y = if min_y.is_finite() {
            (top_y + 32.0) - min_y
        } else {
            0.0
        };
        (shift_x, shift_y)
    }
}

pub(super) fn nearest_lane_band(lane_bands: &[(String, f64, f64)], center_y: f64) -> String {
    for (lane_id, top, bottom) in lane_bands {
        if center_y >= *top && center_y <= *bottom {
            return lane_id.clone();
        }
    }
    lane_bands
        .iter()
        .min_by(|a, b| {
            let da = (center_y - f64::midpoint(a.1, a.2)).abs();
            let db = (center_y - f64::midpoint(b.1, b.2)).abs();
            da.total_cmp(&db)
        })
        .map_or_else(|| "l0".to_owned(), |entry| entry.0.clone())
}

pub(super) fn round2(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 { 0.0 } else { r }
}

pub(super) fn unique_id(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}
