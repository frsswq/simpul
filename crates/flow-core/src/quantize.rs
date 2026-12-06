//! Snap freeform pixel-positioned steps (from external `.drawio`, `.vsdx`, or legacy `.json`
//! files) onto the strict swimlane-column grid without slot collisions.

use std::collections::{HashMap, HashSet};

use crate::edits::compact_lane_tracks;
use crate::model::{DocumentStyle, Lane, Step, StepKind, TextStyle};

/// Horizontal center clustering tolerance (px) for assigning freeform shapes to shared columns.
const COLUMN_CLUSTER_TOLERANCE: f64 = 55.0;

/// Intermediate step parsed from a freeform pixel-based document before grid quantization.
#[derive(Debug, Clone)]
pub struct RawPlacedStep {
    pub id: String,
    pub number: String,
    pub kind: StepKind,
    pub text: String,
    pub lane: String,
    pub center_x: f64,
    pub center_y: f64,
    pub document: Option<String>,
    pub document_style: DocumentStyle,
    /// Optional explicit grid address saved by Simpul for lossless round-trips.
    pub explicit_col: Option<u16>,
    pub explicit_track: Option<u16>,
    pub style: TextStyle,
}

/// Quantize `raw_steps` onto unique `(lane, track, col)` grid slots.
///
/// If every step carries valid, collision-free `explicit_col` and `explicit_track` metadata
/// (from a Simpul-exported `.drawio` or `.vsdx`), those exact grid coordinates are preserved
/// losslessly. Otherwise, horizontal centers are clustered into global columns and stacked
/// steps within each `(lane, col)` bucket receive `track = 0, 1, 2, ...` from top to bottom.
pub fn quantize_steps_to_grid(lanes: &[Lane], raw_steps: Vec<RawPlacedStep>) -> Vec<Step> {
    if raw_steps.is_empty() {
        return Vec::new();
    }

    let lane_set: HashSet<&str> = lanes.iter().map(|l| l.id.as_str()).collect();
    let fallback_lane = lanes
        .first()
        .map_or_else(String::new, |lane| lane.id.clone());

    if let Some(exact) = try_restore_explicit_grid(&lane_set, &fallback_lane, &raw_steps) {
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

    // 2. Group steps into `(lane, col)` buckets and assign tracks top-to-bottom.
    let mut assigned_col: Vec<u16> = Vec::with_capacity(raw_steps.len());
    let mut buckets: HashMap<(String, u16), Vec<(usize, f64)>> = HashMap::new();

    for (idx, raw) in raw_steps.iter().enumerate() {
        let lane = if lane_set.contains(raw.lane.as_str()) {
            raw.lane.clone()
        } else {
            fallback_lane.clone()
        };
        let col = nearest_col(&col_means, raw.center_x);
        assigned_col.push(col);
        buckets
            .entry((lane, col))
            .or_default()
            .push((idx, raw.center_y));
    }

    let mut assigned_track = vec![0u16; raw_steps.len()];
    for entries in buckets.values_mut() {
        entries.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        for (track_idx, &(step_idx, _)) in entries.iter().enumerate() {
            assigned_track[step_idx] = track_idx as u16;
        }
    }

    // 3. Emit grid steps preserving input order, with contiguous lane tracks.
    let mut out: Vec<Step> = raw_steps
        .into_iter()
        .enumerate()
        .map(|(idx, raw)| {
            let lane = if lane_set.contains(raw.lane.as_str()) {
                raw.lane
            } else {
                fallback_lane.clone()
            };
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
            Step {
                id: raw.id,
                number: if allows_doc {
                    raw.number
                } else {
                    String::new()
                },
                kind: raw.kind,
                text: raw.text,
                lane,
                track: assigned_track[idx],
                col: assigned_col[idx],
                document,
                document_style,
                style: raw.style.sanitized(),
            }
        })
        .collect();
    compact_lane_tracks(&mut out);
    out
}

fn try_restore_explicit_grid(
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

    let mut seen: HashSet<(&str, u16, u16)> = HashSet::with_capacity(raw_steps.len());
    let mut out = Vec::with_capacity(raw_steps.len());
    for raw in raw_steps {
        let lane = if lane_set.contains(raw.lane.as_str()) {
            raw.lane.as_str()
        } else {
            fallback_lane
        };
        let col = raw.explicit_col?;
        let track = raw.explicit_track?;
        if !seen.insert((lane, track, col)) {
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
            track,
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
