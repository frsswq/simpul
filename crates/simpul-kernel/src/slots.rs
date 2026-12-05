//! Per-window typed state slots for decoupled feature state.
//!
//! Each feature declares a static [`Slot<T>`] handle and stores its state inside
//! [`StateSlots`] rather than adding flat fields to the root editor struct.
//! Indices are assigned once per process via an atomic counter for O(1) array
//! lookup with zero `TypeId` hashing.

use std::any::{Any, type_name};
use std::fmt;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicUsize, Ordering};

const UNASSIGNED: usize = usize::MAX;
static NEXT_SLOT: AtomicUsize = AtomicUsize::new(0);

/// Static typed handle identifying one entry inside [`StateSlots`].
pub struct Slot<T: 'static> {
    index: AtomicUsize,
    // Invariant in `T` and unconditionally `Send + Sync` even for `!Send` UI state.
    _marker: PhantomData<fn(T) -> T>,
}

impl<T: 'static> Slot<T> {
    /// Create an unassigned slot handle suitable for a `static` item.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            index: AtomicUsize::new(UNASSIGNED),
            _marker: PhantomData,
        }
    }

    /// Return this slot's dense `Vec` index, assigning one on first use.
    #[inline]
    pub fn index(&self) -> usize {
        let idx = self.index.load(Ordering::Relaxed);
        if idx != UNASSIGNED {
            return idx;
        }
        self.assign()
    }

    #[cold]
    fn assign(&self) -> usize {
        let candidate = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
        match self.index.compare_exchange(
            UNASSIGNED,
            candidate,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => candidate,
            Err(existing) => existing,
        }
    }
}

impl<T: 'static> Default for Slot<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: 'static> fmt::Debug for Slot<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let idx = self.index.load(Ordering::Relaxed);
        f.debug_struct("Slot")
            .field("type", &type_name::<T>())
            .field("index", &(idx != UNASSIGNED).then_some(idx))
            .finish()
    }
}

/// Heterogeneous per-window store indexed by static [`Slot<T>`] handles.
#[derive(Default)]
pub struct StateSlots {
    entries: Vec<Option<Box<dyn Any>>>,
    count: usize,
}

impl StateSlots {
    /// Create an empty slot store.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            count: 0,
        }
    }

    /// Number of populated slots.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether no slots have been inserted yet.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Insert or replace the value stored at `slot`.
    pub fn insert<T: 'static>(&mut self, slot: &'static Slot<T>, value: T) {
        let idx = slot.index();
        if idx >= self.entries.len() {
            self.entries.resize_with(idx + 1, || None);
        }
        if self.entries[idx].is_none() {
            self.count += 1;
        }
        self.entries[idx] = Some(Box::new(value));
    }

    /// Read a shared reference to a registered slot, returning `None` if absent.
    #[inline]
    #[must_use]
    pub fn get<T: 'static>(&self, slot: &'static Slot<T>) -> Option<&T> {
        let idx = slot.index();
        self.entries
            .get(idx)
            .and_then(Option::as_deref)
            .and_then(<dyn Any>::downcast_ref::<T>)
    }

    /// Read a mutable reference to a registered slot, returning `None` if absent.
    #[inline]
    #[must_use]
    pub fn get_mut<T: 'static>(&mut self, slot: &'static Slot<T>) -> Option<&mut T> {
        let idx = slot.index();
        self.entries
            .get_mut(idx)
            .and_then(Option::as_deref_mut)
            .and_then(<dyn Any>::downcast_mut::<T>)
    }

    /// Mutate `slot` in place, seeding it with `T::default()` if absent.
    ///
    /// Takes and restores the owned `Box<T>` so no panicking unwrap calls are
    /// needed while keeping `StateSlots` 100% safe Rust.
    pub fn update<T: Default + 'static, R>(
        &mut self,
        slot: &'static Slot<T>,
        f: impl FnOnce(&mut T) -> R,
    ) -> R {
        let idx = slot.index();
        if idx >= self.entries.len() {
            self.entries.resize_with(idx + 1, || None);
        }
        let existing = self.entries[idx].take();
        if existing.is_none() {
            self.count += 1;
        }
        let mut boxed = existing
            .and_then(|entry| entry.downcast::<T>().ok())
            .unwrap_or_else(|| Box::new(T::default()));
        let output = f(&mut boxed);
        self.entries[idx] = Some(boxed);
        output
    }
}

impl fmt::Debug for StateSlots {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StateSlots")
            .field("count", &self.count)
            .field("capacity", &self.entries.len())
            .finish()
    }
}
