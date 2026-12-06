//! Snap freeform pixel-positioned steps (from external `.drawio` or `.vsdx`
//! files) onto the strict swimlane-column grid without slot or cross-lane collisions.

use std::collections::{HashMap, HashSet};

use crate::edits::{compact_lane_tracks, span_conflicts};
use crate::model::{DocumentStyle, Lane, Step, StepKind, TextStyle};

/// Horizontal center clustering tolerance (px) for assigning freeform shapes to shared columns.
const COLUMN_CLUSTER_TOLERANCE: f64 = 55.0;

/// Minimum vertical overlap (px) with a swimlane band for a freeform shape to count as spanning it.
const MIN_LANE_SPAN_OVERLAP_PX: f64 = 24.0;

/// Intermediate step parsed from a freeform pixel-based document before grid quantization.
#[derive(Debug, Clone)]
pub struct RawPlacedStep {
    pub id: String,
    pub number: String,
    pub kind: StepKind,
    pub text: String,
    pub lane: String,
    /// Optional bottom swimlane ID when the shape spans multiple contiguous swimlanes downward.
    pub end_lane: Option<String>,
    pub center_x: f64,
    pub center_y: f64,
    pub document: Option<String>,
    pub document_style: DocumentStyle,
    /// Optional explicit grid address saved by Simpul for lossless round-trips.
    pub explicit_col: Option<u16>,
    pub explicit_track: Option<u16>,
    pub explicit_end_track: Option<u16>,
    pub style: TextStyle,
}

/// Detect whether a freeform shape's vertical bounds `[top_y, bottom_y]` span 2+ contiguous
/// swimlanes in `lane_bands` (ordered top-to-bottom as `(lane_id, band_top, band_bottom)`).
///
/// Returns `Some((start_lane, Some(end_lane)))` when the shape overlaps at least two lanes
/// significantly; returns `None` when it fits within a single lane.
pub(crate) fn detect_spanned_lanes(
    lane_bands: &[(String, f64, f64)],
    top_y: f64,
    bottom_y: f64,
) -> Option<(String, Option<String>)> {
    if lane_bands.len() < 2 || bottom_y <= top_y {
        return None;
    }
    let mut first_idx: Option<usize> = None;
    let mut last_idx: Option<usize> = None;
    for (idx, (_, band_top, band_bottom)) in lane_bands.iter().enumerate() {
        let band_h = (band_bottom - band_top).max(1.0);
        let threshold = MIN_LANE_SPAN_OVERLAP_PX.min(band_h * 0.25);
        let overlap = bottom_y.min(*band_bottom) - top_y.max(*band_top);
        if overlap >= threshold {
            if first_idx.is_none() {
                first_idx = Some(idx);
            }
            last_idx = Some(idx);
        }
    }
    match (first_idx, last_idx) {
        (Some(s), Some(e)) if e > s => {
            Some((lane_bands[s].0.clone(), Some(lane_bands[e].0.clone())))
        }
        _ => None,
    }
}

fn sanitize_end_lane(
    lanes: &[Lane],
    lane_id: &str,
    end_lane: Option<&str>,
    kind: StepKind,
) -> Option<String> {
    if !kind.allows_document() {
        return None;
    }
    let eid = end_lane?;
    let start_idx = lanes.iter().position(|l| l.id == lane_id)?;
    let end_idx = lanes.iter().position(|l| l.id == eid)?;
    (end_idx > start_idx).then(|| eid.to_owned())
}

/// Quantize `raw_steps` onto unique, collision-free `(lane, end_lane, track, col)` grid slots.
///
/// If every step carries valid, collision-free `explicit_col` and `explicit_track` metadata
/// (from a Simpul-exported `.drawio` or `.vsdx`), those exact grid coordinates and multi-lane
/// spans are preserved losslessly. Otherwise, horizontal centers are clustered into global
/// columns, single-lane stacks receive tracks top-to-bottom, and any cross-lane column collision
/// shifts the colliding step cleanly to a free column so multi-lane spans are preserved.
pub fn quantize_steps_to_grid(lanes: &[Lane], raw_steps: Vec<RawPlacedStep>) -> Vec<Step> {
    if raw_steps.is_empty() {
        return Vec::new();
    }

    let lane_set: HashSet<&str> = lanes.iter().map(|l| l.id.as_str()).collect();
    let fallback_lane = lanes
        .first()
        .map_or_else(String::new, |lane| lane.id.clone());

    if let Some(exact) = try_restore_explicit_grid(lanes, &lane_set, &fallback_lane, &raw_steps) {
        return exact;
    }

    // 1. Cluster horizontal centers left-to-right into global columns.
    let mut sorted_x: Vec<f64> = raw_steps.iter().map(|s| s.center_x).collect();
    sorted_x.sort_by(f64::total_cmp);

    let mut clusters: Vec<Vec<f64>> = Vec::new();
    for x in sorted_x {
        if let Some(last) = clusters.last_mut()
            && let Some(&prev) = last.last()
            && (x - prev).abs() <= COLUMN_CLUSTER_TOLERANCE
        {
            last.push(x);
            continue;
        }
        clusters.push(vec![x]);
    }

    let col_means: Vec<f64> = clusters
        .iter()
        .map(|cluster| cluster.iter().sum::<f64>() / (cluster.len() as f64))
        .collect();

    // 2. Group steps into `(lane, col)` buckets and assign initial tracks top-to-bottom.
    let mut assigned_col: Vec<u16> = Vec::with_capacity(raw_steps.len());
    let mut resolved_lane: Vec<String> = Vec::with_capacity(raw_steps.len());
    let mut resolved_end_lane: Vec<Option<String>> = Vec::with_capacity(raw_steps.len());
    let mut buckets: HashMap<(String, u16), Vec<(usize, f64)>> = HashMap::new();

    for (idx, raw) in raw_steps.iter().enumerate() {
        let lane = if lane_set.contains(raw.lane.as_str()) {
            raw.lane.clone()
        } else {
            fallback_lane.clone()
        };
        let end_lane = sanitize_end_lane(lanes, &lane, raw.end_lane.as_deref(), raw.kind);
        let col = nearest_col(&col_means, raw.center_x);
        assigned_col.push(col);
        resolved_end_lane.push(end_lane);
        buckets
            .entry((lane.clone(), col))
            .or_default()
            .push((idx, raw.center_y));
        resolved_lane.push(lane);
    }

    let mut assigned_track = vec![0u16; raw_steps.len()];
    for entries in buckets.values_mut() {
        entries.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        for (track_idx, &(step_idx, _)) in entries.iter().enumerate() {
            assigned_track[step_idx] = track_idx as u16;
        }
    }

    // 3. Emit grid steps preserving input order, resolving any cross-lane column collisions by
    // advancing the colliding step's column to the next free column (or falling back to a single
    // lane only on u16::MAX saturation).
    let mut out: Vec<Step> = Vec::with_capacity(raw_steps.len());
    for (idx, raw) in raw_steps.into_iter().enumerate() {
        let lane = resolved_lane[idx].clone();
        let mut end_lane = resolved_end_lane[idx].clone();
        let mut col = assigned_col[idx];
        let mut track = assigned_track[idx];

        if span_conflicts(
            lanes,
            &out,
            &lane,
            end_lane.as_deref(),
            track,
            None,
            col,
            None,
        ) {
            // Try advancing to the next free column while preserving the multi-lane span.
            let mut placed = false;
            let mut probe_col = col;
            while let Some(next_col) = probe_col.checked_add(1) {
                probe_col = next_col;
                if !span_conflicts(
                    lanes,
                    &out,
                    &lane,
                    end_lane.as_deref(),
                    0,
                    None,
                    probe_col,
                    None,
                ) {
                    col = probe_col;
                    track = 0;
                    placed = true;
                    break;
                }
            }
            if !placed {
                end_lane = None;
                let mut t = 0u16;
                while span_conflicts(lanes, &out, &lane, None, t, None, col, None) {
                    t = t.saturating_add(1);
                    if t == u16::MAX {
                        break;
                    }
                }
                track = t;
            }
        }

        let allows_doc = raw.kind.allows_document();
        let document = if allows_doc {
            raw.document.filter(|s| !s.is_empty())
        } else {
            None
        };
        let document_style = if document.is_some() {
            raw.document_style
        } else {
            DocumentStyle::Single
        };
        out.push(Step {
            id: raw.id,
            number: if allows_doc {
                raw.number
            } else {
                String::new()
            },
            kind: raw.kind,
            text: raw.text,
            lane,
            end_lane,
            track,
            end_track: None,
            col,
            document,
            document_style,
            style: raw.style.sanitized(),
        });
    }
    compact_lane_tracks(&mut out);
    out
}

fn try_restore_explicit_grid(
    lanes: &[Lane],
    lane_set: &HashSet<&str>,
    fallback_lane: &str,
    raw_steps: &[RawPlacedStep],
) -> Option<Vec<Step>> {
    if !raw_steps
        .iter()
        .all(|s| s.explicit_col.is_some() && s.explicit_track.is_some())
    {
        return None;
    }

    let mut out: Vec<Step> = Vec::with_capacity(raw_steps.len());
    for raw in raw_steps {
        let lane = if lane_set.contains(raw.lane.as_str()) {
            raw.lane.as_str()
        } else {
            fallback_lane
        };
        let col = raw.explicit_col?;
        let track = raw.explicit_track?;
        let end_lane = sanitize_end_lane(lanes, lane, raw.end_lane.as_deref(), raw.kind);
        let end_track = if raw.kind.allows_document() {
            Step::normalize_end_track(end_lane.is_some(), track, raw.explicit_end_track)
        } else {
            None
        };
        if span_conflicts(
            lanes,
            &out,
            lane,
            end_lane.as_deref(),
            track,
            end_track,
            col,
            None,
        ) {
            return None;
        }
        let allows_doc = raw.kind.allows_document();
        let document = if allows_doc {
            raw.document.clone().filter(|s| !s.is_empty())
        } else {
            None
        };
        let document_style = if document.is_some() {
            raw.document_style
        } else {
            DocumentStyle::Single
        };
        out.push(Step {
            id: raw.id.clone(),
            number: if allows_doc {
                raw.number.clone()
            } else {
                String::new()
            },
            kind: raw.kind,
            text: raw.text.clone(),
            lane: lane.to_owned(),
            end_lane,
            track,
            end_track,
            col,
            document,
            document_style,
            style: raw.style.clone().sanitized(),
        });
    }
    compact_lane_tracks(&mut out);
    Some(out)
}

fn nearest_col(col_means: &[f64], x: f64) -> u16 {
    let mut best_idx = 0usize;
    let mut best_dist = f64::INFINITY;
    for (idx, &mean) in col_means.iter().enumerate() {
        let dist = (mean - x).abs();
        if dist < best_dist {
            best_dist = dist;
            best_idx = idx;
        }
    }
    best_idx as u16
}
