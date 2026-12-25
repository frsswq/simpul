//! Flowchart exporters for `.drawio`, `.vsdx`, `.json` (`jalur`), `.svg`, `.png`, and `.pdf`.

use std::collections::HashSet;
use std::fmt::Write as _;

pub(crate) mod drawio;
pub(crate) mod jalur;
pub(crate) mod render;
pub(crate) mod vsdx;

/// Safe stack-allocated buffer for formatting numbers without heap allocation.
pub(crate) struct NumBuf {
    buf: [u8; 32],
    len: usize,
}

impl NumBuf {
    fn new() -> Self {
        Self {
            buf: [0; 32],
            len: 0,
        }
    }

    pub(crate) fn format_rounded(value: f64, scale: f64) -> Self {
        let mut out = Self::new();
        if !value.is_finite() {
            out.buf[0] = b'0';
            out.len = 1;
            return out;
        }
        let rounded = (value * scale).round() / scale;
        let normalized = if rounded == 0.0 { 0.0 } else { rounded };
        let _ = write!(&mut out, "{normalized}");
        out
    }

    pub(crate) fn format_usize(value: usize) -> Self {
        let mut out = Self::new();
        let _ = write!(&mut out, "{value}");
        out
    }

    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("0")
    }
}

impl std::fmt::Write for NumBuf {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let avail = self.buf.len().saturating_sub(self.len);
        let take = bytes.len().min(avail);
        self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
        self.len += take;
        Ok(())
    }
}

/// Write `s` to `out` with XML 1.0 attribute escaping (zero heap allocations).
pub(crate) fn write_xml_attr(out: &mut impl std::io::Write, s: &str) -> std::io::Result<()> {
    let bytes = s.as_bytes();
    let mut last = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let esc: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&quot;",
            b'\'' => b"&apos;",
            _ => continue,
        };
        if i > last {
            out.write_all(&bytes[last..i])?;
        }
        out.write_all(esc)?;
        last = i + 1;
    }
    if last < bytes.len() {
        out.write_all(&bytes[last..])?;
    }
    Ok(())
}

/// Compute `(shift_x, shift_y)` to align imported lanes and steps to `(body_min_x, top_y)`.
pub(crate) fn compute_frame_offset_rects(
    first_lane: Option<crate::model::Rect>,
    step_rects: impl Iterator<Item = crate::model::Rect>,
    top_y: f64,
    body_min_x: f64,
    align_lane_x: bool,
) -> (f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    for r in step_rects {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
    }
    if let Some(lane) = first_lane {
        let shift_y = if (lane.y - top_y).abs() < 0.5 {
            0.0
        } else {
            top_y - lane.y
        };
        let base_shift_x = if align_lane_x && lane.x.abs() >= 0.5 {
            -lane.x
        } else {
            0.0
        };
        let min_step_x = min_x + base_shift_x;
        let shift_x = if min_step_x.is_finite() && min_step_x < body_min_x {
            base_shift_x + (body_min_x + 32.0) - min_step_x
        } else {
            base_shift_x
        };
        (shift_x, shift_y)
    } else {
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

/// Format a split-page header title (`"<title> - Page X of Y"`, or `"Page X of Y"` if blank).
pub(crate) fn split_page_title(base_title: &str, page_number: usize, total_pages: usize) -> String {
    let trimmed = base_title.trim();
    if trimmed.is_empty() {
        format!("Page {page_number} of {total_pages}")
    } else {
        format!("{trimmed} - Page {page_number} of {total_pages}")
    }
}

/// Allocate a unique ID by preserving `raw` (trimmed) if unused, or appending `_2`, `_3`, ...
pub(crate) fn unique_id(raw: &str, fallback: &str, used: &mut HashSet<String>) -> String {
    let trimmed = raw.trim();
    let base = if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    };
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// Choose the swimlane ID containing `center_y`, or the nearest lane band by midpoint.
pub(crate) fn nearest_lane_band(lane_bands: &[(String, f64, f64)], center_y: f64) -> String {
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
