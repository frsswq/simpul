//! Column-level structural grid operations: insert, delete, compact, and page-break shifts.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{
    compact_lane_tracks_with_spacing, prune_spacing_for_flow, reconcile_line_vias, remove_items,
};
use crate::model::Flow;

pub(super) fn shift_page_breaks_insert(breaks: &mut Option<Vec<u16>>, at_col: u16) {
    let Some(list) = breaks.as_mut() else {
        return;
    };
    let mut shifted: Vec<u16> = list
        .iter()
        .filter_map(|&b| {
            let next = if b >= at_col { b.checked_add(1)? } else { b };
            (next > 0).then_some(next)
        })
        .collect();
    shifted.sort_unstable();
    shifted.dedup();
    *breaks = (!shifted.is_empty()).then_some(shifted);
}

pub(super) fn shift_page_breaks_delete(breaks: &mut Option<Vec<u16>>, del_col: u16) {
    let Some(list) = breaks.as_mut() else {
        return;
    };
    let mut shifted: Vec<u16> = list
        .iter()
        .filter_map(|&b| {
            let next = if b > del_col { b - 1 } else { b };
            (next > 0).then_some(next)
        })
        .collect();
    shifted.sort_unstable();
    shifted.dedup();
    *breaks = (!shifted.is_empty()).then_some(shifted);
}

/// Insert an empty column at `at_col`, shifting every step at `col >= at_col` right by 1.
///
/// Rejects the shift if any step at `col >= at_col` is already at `u16::MAX` so
/// `UniqueOccupiedSlot` is never violated by saturating overflow.
pub fn insert_column(flow: &Flow, at_col: u16) -> Flow {
    if flow
        .steps
        .iter()
        .any(|s| s.col >= at_col && s.col == u16::MAX)
    {
        return flow.clone();
    }
    let mut out = flow.clone();
    for step in &mut out.steps {
        if step.col >= at_col {
            step.col += 1;
        }
    }
    out.spacing.shift_col_gaps_insert(at_col);
    shift_page_breaks_insert(&mut out.page_breaks, at_col);
    reconcile_line_vias(flow, &mut out);
    out
}

/// Delete column `col`, removing any steps inside it (and attached lines) and shifting
/// columns `> col` left by 1.
pub fn delete_column(flow: &Flow, col: u16) -> Flow {
    let gone: HashSet<String> = flow
        .steps
        .iter()
        .filter(|s| s.col == col)
        .map(|s| s.id.clone())
        .collect();
    let pruned = remove_items(flow, &gone);
    let mut out = pruned.clone();
    for step in &mut out.steps {
        if step.col > col {
            step.col -= 1;
        }
    }
    out.spacing.shift_col_gaps_delete(col);
    shift_page_breaks_delete(&mut out.page_breaks, col);
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(&pruned, &mut out);
    out
}

/// Compact all empty columns and empty tracks while preserving relative order.
pub fn compact_grid(flow: &Flow) -> Flow {
    let used_cols: BTreeSet<u16> = flow.steps.iter().map(|s| s.col).collect();
    let used_cols_vec: Vec<u16> = used_cols.iter().copied().collect();
    let col_map: HashMap<u16, u16> = used_cols
        .into_iter()
        .enumerate()
        .map(|(new_c, old_c)| (old_c, new_c as u16))
        .collect();

    let mut out = flow.clone();
    for step in &mut out.steps {
        if let Some(&mapped) = col_map.get(&step.col) {
            step.col = mapped;
        }
    }
    let old_col_gaps = std::mem::take(&mut out.spacing.col_gaps);
    for (old_c, gap) in old_col_gaps {
        if let Some(&new_c) = col_map.get(&old_c) {
            out.spacing.col_gaps.insert(new_c, gap);
        }
    }
    if let Some(prev_breaks) = out.page_breaks.take() {
        let mut mapped: Vec<u16> = prev_breaks
            .into_iter()
            .filter_map(|b| {
                let pos = used_cols_vec.partition_point(|&c| c < b);
                u16::try_from(pos).ok().filter(|&c| c > 0)
            })
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        out.page_breaks = (!mapped.is_empty()).then_some(mapped);
    }
    compact_lane_tracks_with_spacing(&mut out.steps, &mut out.spacing);
    prune_spacing_for_flow(&out.lanes, &out.steps, &mut out.spacing);
    reconcile_line_vias(flow, &mut out);
    out
}
