//! Structural invariant verification for [`Flow`], mirroring `specs/FlowDocument.tla` and
//! `specs/StepPolicy.tla`.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{
    DocumentStyle, Flow, FlowLogo, MAX_ANCHOR_PERMILLE, MAX_LINE_WAYPOINTS, MAX_LOGO_SCALE_PCT,
    MIN_ANCHOR_PERMILLE, MIN_LOGO_SCALE_PCT,
};

impl Flow {
    /// Verify the structural invariants modeled in `specs/FlowDocument.tla` and `specs/StepPolicy.tla`.
    pub fn check_invariants(&self) -> Result<(), String> {
        if let Some(pct) = self.logo_scale_pct
            && !(MIN_LOGO_SCALE_PCT..=MAX_LOGO_SCALE_PCT).contains(&pct)
        {
            return Err(format!(
                "ValidLogoScale violated: logo scale {pct}% outside {MIN_LOGO_SCALE_PCT}..={MAX_LOGO_SCALE_PCT}"
            ));
        }
        self.title_style.check_valid("header title")?;
        self.code_style.check_valid("header code")?;
        if let Some(FlowLogo::Png {
            width,
            height,
            data_base64,
        }) = &self.logo
            && (*width == 0 || *height == 0 || data_base64.is_empty())
        {
            return Err(
                "ValidCustomLogo violated: PNG logo must have positive size and data".to_owned(),
            );
        }

        if let Some(ref breaks) = self.page_breaks {
            if breaks.is_empty() {
                return Err(
                    "ValidPageBreaks violated: empty page_breaks must be normalized to None"
                        .to_owned(),
                );
            }
            for (idx, &col) in breaks.iter().enumerate() {
                if col == 0 {
                    return Err(
                        "ValidPageBreaks violated: page break column must be > 0".to_owned()
                    );
                }
                if idx > 0 && col <= breaks[idx - 1] {
                    return Err(
                        "ValidPageBreaks violated: page breaks must be strictly increasing"
                            .to_owned(),
                    );
                }
            }
        }

        self.spacing.check_valid()?;

        if self.lanes.is_empty() {
            return Err("AtLeastOneLane violated: flow has no lanes".to_owned());
        }

        let mut lane_ids = HashSet::with_capacity(self.lanes.len());
        let mut lane_index: HashMap<&str, usize> = HashMap::with_capacity(self.lanes.len());
        for (idx, lane) in self.lanes.iter().enumerate() {
            if !lane_ids.insert(lane.id.as_str()) {
                return Err(format!("duplicate lane id \"{}\"", lane.id));
            }
            lane_index.insert(lane.id.as_str(), idx);
            lane.style.check_valid(&format!("lane \"{}\"", lane.id))?;
        }

        let mut step_ids = HashSet::with_capacity(self.steps.len());
        let mut occupied_slots = HashSet::with_capacity(self.steps.len());
        let mut col_intervals: HashMap<u16, Vec<(&str, (usize, u16), (usize, u16))>> =
            HashMap::new();
        let mut tracks_per_lane: BTreeMap<&str, HashSet<u16>> = BTreeMap::new();
        for step in &self.steps {
            if !step_ids.insert(step.id.as_str()) {
                return Err(format!("duplicate step id \"{}\"", step.id));
            }
            let Some(&start_lane_idx) = lane_index.get(step.lane.as_str()) else {
                return Err(format!(
                    "ValidStepLanes violated: step \"{}\" references missing lane \"{}\"",
                    step.id, step.lane
                ));
            };
            if step.is_multi_row() && !step.kind.allows_span() {
                return Err(format!(
                    "SpanRequiresSpanKind violated: step \"{}\" cannot span rows or lanes (only Process, Decision, and Subprocess can)",
                    step.id
                ));
            }
            let end_lane_idx = if let Some(ref end_id) = step.end_lane {
                let Some(&e_idx) = lane_index.get(end_id.as_str()) else {
                    return Err(format!(
                        "ValidEndLane violated: step \"{}\" references missing end_lane \"{end_id}\"",
                        step.id
                    ));
                };
                if e_idx <= start_lane_idx {
                    return Err(format!(
                        "ValidEndLane violated: step \"{}\" end_lane \"{end_id}\" (idx {e_idx}) must be strictly below lane \"{}\" (idx {start_lane_idx})",
                        step.id, step.lane
                    ));
                }
                if step.end_track == Some(0) {
                    return Err(format!(
                        "ValidEndTrack violated: step \"{}\" cross-lane end_track must be None instead of Some(0)",
                        step.id
                    ));
                }
                e_idx
            } else {
                if let Some(et) = step.end_track
                    && et <= step.track
                {
                    return Err(format!(
                        "ValidEndTrack violated: step \"{}\" same-lane end_track ({et}) must be strictly greater than track ({})",
                        step.id, step.track
                    ));
                }
                start_lane_idx
            };
            if !occupied_slots.insert((step.lane.as_str(), step.track, step.col)) {
                return Err(format!(
                    "UniqueOccupiedSlot violated: duplicate step at lane \"{}\" track {} col {}",
                    step.lane, step.track, step.col
                ));
            }
            let end_t = step.effective_end_track();
            let lo = (start_lane_idx, step.track);
            let hi = (end_lane_idx, end_t);
            let entries = col_intervals.entry(step.col).or_default();
            for &(other_id, other_lo, other_hi) in entries.iter() {
                if lo <= other_hi && other_lo <= hi {
                    return Err(format!(
                        "NoCrossLaneColumnCollision violated: step \"{}\" collides with \"{other_id}\" in col {}",
                        step.id, step.col
                    ));
                }
            }
            entries.push((step.id.as_str(), lo, hi));
            if let Some(ref end_id) = step.end_lane {
                tracks_per_lane
                    .entry(step.lane.as_str())
                    .or_default()
                    .insert(step.track);
                let end_entry = tracks_per_lane.entry(end_id.as_str()).or_default();
                for t in 0..=end_t {
                    end_entry.insert(t);
                }
            } else {
                let start_entry = tracks_per_lane.entry(step.lane.as_str()).or_default();
                for t in step.track..=end_t {
                    start_entry.insert(t);
                }
            }
            if !step.kind.allows_document() {
                if step.document.is_some() || step.document_style != DocumentStyle::Single {
                    return Err(format!(
                        "TerminalNoDocument violated: terminal step \"{}\" cannot carry a document",
                        step.id
                    ));
                }
                if !step.number.is_empty() {
                    return Err(format!(
                        "TerminalNoNumber violated: terminal step \"{}\" cannot carry a number",
                        step.id
                    ));
                }
            }
            if step.document.as_deref() == Some("") {
                return Err(format!(
                    "NoEmptyDocument violated: step \"{}\" has empty Some(\"\") document",
                    step.id
                ));
            }
            if step.document.is_none() && step.document_style != DocumentStyle::Single {
                return Err(format!(
                    "DocumentStyleRequiresDocument violated: step \"{}\" has non-Single document_style without document",
                    step.id
                ));
            }
            step.style.check_valid(&format!("step \"{}\"", step.id))?;
        }

        for (lane_id, tracks) in &tracks_per_lane {
            for t in 0..tracks.len() {
                if !tracks.contains(&(t as u16)) {
                    return Err(format!(
                        "CompactLaneTracks violated: lane \"{lane_id}\" has gap before track {t}"
                    ));
                }
            }
        }

        for (lane_id, tracks) in &self.spacing.row_gaps {
            if !lane_ids.contains(lane_id.as_str()) {
                return Err(format!(
                    "ValidRowGapLanes violated: row_gaps references missing lane \"{lane_id}\""
                ));
            }
            if tracks.is_empty() {
                return Err(format!(
                    "ValidRowGapTracks violated: row_gaps for lane \"{lane_id}\" is empty"
                ));
            }
            let max_track = tracks_per_lane
                .get(lane_id.as_str())
                .and_then(|used| used.iter().max().copied())
                .unwrap_or(0);
            for &track in tracks.keys() {
                if track > max_track {
                    return Err(format!(
                        "ValidRowGapTracks violated: lane \"{lane_id}\" row_gaps track {track} exceeds max track {max_track}"
                    ));
                }
            }
        }

        let mut line_ids = HashSet::with_capacity(self.lines.len());
        let mut directed_pairs = HashSet::with_capacity(self.lines.len());
        for line in &self.lines {
            if !line_ids.insert(line.id.as_str()) {
                return Err(format!("duplicate line id \"{}\"", line.id));
            }
            if step_ids.contains(line.id.as_str()) {
                return Err(format!(
                    "DisjointStepLineIds violated: line id \"{}\" collides with a step id",
                    line.id
                ));
            }
            if line.label.as_deref() == Some("") {
                return Err(format!(
                    "NoEmptyLabel violated: line \"{}\" has empty Some(\"\") label",
                    line.id
                ));
            }
            if !step_ids.contains(line.from.step.as_str())
                || !step_ids.contains(line.to.step.as_str())
            {
                return Err(format!(
                    "ValidLineEndpoints violated: line \"{}\" connects \"{}\" -> \"{}\"",
                    line.id, line.from.step, line.to.step
                ));
            }
            if line.from.step == line.to.step {
                return Err(format!(
                    "NoSelfLoops violated: line \"{}\" connects step \"{}\" to itself",
                    line.id, line.from.step
                ));
            }
            if !directed_pairs.insert((line.from.step.as_str(), line.to.step.as_str())) {
                return Err(format!(
                    "NoDuplicateDirectedLines violated: duplicate line \"{}\" -> \"{}\"",
                    line.from.step, line.to.step
                ));
            }
            if let Some(a) = line.from.anchor
                && !(MIN_ANCHOR_PERMILLE..=MAX_ANCHOR_PERMILLE).contains(&a)
            {
                return Err(format!(
                    "ValidLineAnchor violated: line \"{}\" from.anchor {a} outside {MIN_ANCHOR_PERMILLE}..={MAX_ANCHOR_PERMILLE}",
                    line.id
                ));
            }
            if let Some(a) = line.to.anchor
                && !(MIN_ANCHOR_PERMILLE..=MAX_ANCHOR_PERMILLE).contains(&a)
            {
                return Err(format!(
                    "ValidLineAnchor violated: line \"{}\" to.anchor {a} outside {MIN_ANCHOR_PERMILLE}..={MAX_ANCHOR_PERMILLE}",
                    line.id
                ));
            }
            if line.via.len() > MAX_LINE_WAYPOINTS {
                return Err(format!(
                    "BoundedWaypoints violated: line \"{}\" has {} waypoints (limit {MAX_LINE_WAYPOINTS})",
                    line.id,
                    line.via.len()
                ));
            }
            line.style.check_valid(&format!("line \"{}\"", line.id))?;
        }

        Ok(())
    }
}
