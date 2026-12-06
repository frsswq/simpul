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

    pub fn past(&self) -> &VecDeque<T> {
        &self.past
    }

    pub fn future(&self) -> &[T] {
        &self.future
    }

    pub fn last_coalesce_group(&self) -> Option<&str> {
        self.last_coalesce.as_ref().map(|(g, _)| g.as_str())
    }

    pub fn last_coalesce_at(&self) -> Option<Instant> {
        self.last_coalesce.as_ref().map(|(_, at)| *at)
    }

    /// Verify the history invariants modeled in `specs/UndoHistory.tla`.
    pub fn check_invariants(&self) -> Result<(), String> {
        if self.past.len() > self.max_depth {
            return Err(format!(
                "BoundedPast violated: past.len()={} > max_depth={}",
                self.past.len(),
                self.max_depth
            ));
        }
        if self.past.len() + self.future.len() > self.max_depth {
            return Err(format!(
                "TotalDepthBound violated: past({}) + future({}) > max_depth({})",
                self.past.len(),
                self.future.len(),
                self.max_depth
            ));
        }
        if self.past.back() == Some(&self.present) {
            return Err("NoAdjacentDuplicatePast violated: past.back() == present".to_owned());
        }
        for index in 1..self.past.len() {
            if self.past[index - 1] == self.past[index] {
                return Err("NoAdjacentDuplicatePast violated inside past stack".to_owned());
            }
        }
        if self.future.last() == Some(&self.present) {
            return Err("NoAdjacentDuplicateFuture violated: future.last() == present".to_owned());
        }
        for pair in self.future.windows(2) {
            if pair[0] == pair[1] {
                return Err("NoAdjacentDuplicateFuture violated inside future stack".to_owned());
            }
        }
        if self.last_coalesce.is_some() && self.past.is_empty() {
            return Err(
                "CoalesceRequiresNonEmptyPast violated: active coalesce group with empty past"
                    .to_owned(),
            );
        }
        if self.last_coalesce.is_some() && !self.future.is_empty() {
            return Err(
                "CoalesceImpliesEmptyFuture violated: active coalesce group with non-empty future"
                    .to_owned(),
            );
        }
        Ok(())
    }

    fn debug_check(&self) {
        debug_assert!(
            self.check_invariants().is_ok(),
            "History invariant violated: {:?}",
            self.check_invariants()
        );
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
        self.debug_check();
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
            self.debug_check();
            return true;
        }

        let prev = std::mem::replace(&mut self.present, next);
        self.past.push_back(prev);
        while self.past.len() > self.max_depth {
            self.past.pop_front();
        }
        self.future.clear();
        self.last_coalesce = Some((group_key, now));
        self.debug_check();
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
        self.debug_check();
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
        self.debug_check();
        true
    }

    /// Replace the document and clear all undo/redo history (e.g., on New or Open).
    pub fn reset(&mut self, value: T) {
        self.past.clear();
        self.future.clear();
        self.present = value;
        self.last_coalesce = None;
        self.debug_check();
    }
}
