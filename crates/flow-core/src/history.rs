//! Undo/redo history stack with optional time-window coalescing for text edits.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Default coalescing window for rapid edits to the same inspector text field.
pub const DEFAULT_COALESCE_WINDOW: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone)]
pub struct History<T> {
    past: VecDeque<T>,
    present: T,
    future: Vec<T>,
    max_depth: usize,
    last_coalesce: Option<(String, Instant)>,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new(initial: T) -> Self {
        Self::with_capacity(initial, 200)
    }

    pub fn with_capacity(initial: T, max_depth: usize) -> Self {
        Self {
            past: VecDeque::new(),
            present: initial,
            future: Vec::new(),
            max_depth: max_depth.max(1),
            last_coalesce: None,
        }
    }

    pub fn current(&self) -> &T {
        &self.present
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Push a discrete snapshot if it differs from the current state. Returns true if changed.
    pub fn push(&mut self, next: T) -> bool {
        if next == self.present {
            return false;
        }
        let prev = std::mem::replace(&mut self.present, next);
        self.past.push_back(prev);
        while self.past.len() > self.max_depth {
            self.past.pop_front();
        }
        self.future.clear();
        self.last_coalesce = None;
        true
    }

    /// Push a snapshot that coalesces with the previous entry if `group` matches and
    /// `now` is within `window` of the previous coalesced edit.
    ///
    /// Typing a multi-character label or title therefore becomes a single undo step.
    pub fn push_coalesced(
        &mut self,
        group: impl Into<String>,
        next: T,
        now: Instant,
        window: Duration,
    ) -> bool {
        if next == self.present {
            return false;
        }
        let group_key = group.into();
        let can_merge = self
            .last_coalesce
            .as_ref()
            .is_some_and(|(prev_key, prev_at)| {
                prev_key == &group_key
                    && now.saturating_duration_since(*prev_at) <= window
                    && !self.past.is_empty()
            });

        if can_merge {
            self.future.clear();
            if self.past.back() == Some(&next) {
                // Coalesced edits returned to the pre-edit snapshot: drop the redundant past
                // entry so Undo never becomes a no-op (`NoAdjacentDuplicatePast`).
                self.past.pop_back();
                self.present = next;
                self.last_coalesce = None;
            } else {
                self.present = next;
                self.last_coalesce = Some((group_key, now));
            }
            return true;
        }

        let prev = std::mem::replace(&mut self.present, next);
        self.past.push_back(prev);
        while self.past.len() > self.max_depth {
            self.past.pop_front();
        }
        self.future.clear();
        self.last_coalesce = Some((group_key, now));
        true
    }

    /// Step backward in history. Returns true if undone.
    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.past.pop_back() else {
            return false;
        };
        let curr = std::mem::replace(&mut self.present, prev);
        self.future.push(curr);
        self.last_coalesce = None;
        true
    }

    /// Step forward in history. Returns true if redone.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        let curr = std::mem::replace(&mut self.present, next);
        self.past.push_back(curr);
        self.last_coalesce = None;
        true
    }

    /// Replace the document and clear all undo/redo history (e.g., on New or Open).
    pub fn reset(&mut self, value: T) {
        self.past.clear();
        self.future.clear();
        self.present = value;
        self.last_coalesce = None;
    }
}
