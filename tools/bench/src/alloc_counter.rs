//! Thread-local counting global allocator for `simpul-bench`.
//!
//! Wraps [`std::alloc::System`] so every benchmark iteration records exact heap allocation
//! counts and requested bytes on the benchmark thread, matching `procwatch::alloc::Counting`.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCS: Cell<u64> = const { Cell::new(0) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
}

pub struct CountingAlloc;

#[inline]
fn record(size: usize) {
    let _ = ALLOCS.try_with(|c| c.set(c.get().saturating_add(1)));
    let _ = BYTES.try_with(|c| c.set(c.get().saturating_add(size as u64)));
}

// SAFETY: Every method delegates directly to `std::alloc::System` with identical arguments.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        // SAFETY: Delegates directly to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        // SAFETY: Delegates directly to `System::alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Delegates directly to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record(new_size);
        // SAFETY: Delegates directly to `System::realloc`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Snapshot `(alloc_count, alloc_bytes)` requested on the current thread so far.
#[inline]
pub fn snapshot() -> (u64, u64) {
    let allocs = ALLOCS.try_with(Cell::get).unwrap_or(0);
    let bytes = BYTES.try_with(Cell::get).unwrap_or(0);
    (allocs, bytes)
}

/// Run `f` and return `(output, allocs, alloc_bytes)` requested on the current thread.
#[inline]
pub fn measure<R>(f: impl FnOnce() -> R) -> (R, u64, u64) {
    let (a0, b0) = snapshot();
    let out = f();
    let (a1, b1) = snapshot();
    (out, a1.saturating_sub(a0), b1.saturating_sub(b0))
}
