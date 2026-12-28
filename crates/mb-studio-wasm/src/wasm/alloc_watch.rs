// SPDX-License-Identifier: AGPL-3.0-or-later
//! The PDF module's allocator (story E3-51): the platform's own, which also
//! notes that an allocation failed, so that the module's exports can tell a
//! PDF that needs more than the module's 512 MiB of memory from one that is
//! malformed. A failed allocation reaches the exports in three ways: an
//! infallible one aborts the module, which traps (the package's wrapper reads
//! that trap as memory); a fallible one whose caller unwraps it panics, as
//! hayro does when its image scaler (pic-scale) runs out; and one whose caller
//! goes on without it would leave a result short of what it should hold. The
//! exports answer `pdf.too_large` with `details.limit` `"memory"` for the last
//! two (`pdf_bindings.rs`).
//!
//! The one unsafe code of the crate, and only in the PDF module's build: the
//! allocator forwards each call to `System` unchanged and reads its result.
#![allow(unsafe_code)]
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether an allocation has failed since the last `reset`.
static FAILED: AtomicBool = AtomicBool::new(false);

/// Forgets the allocations that failed before.
pub(crate) fn reset() {
    FAILED.store(false, Ordering::Relaxed);
}

/// Whether an allocation failed since the last `reset`.
pub(crate) fn failed() -> bool {
    FAILED.load(Ordering::Relaxed)
}

/// `System`, noting each null pointer it returns.
struct Watched;

/// Notes a null pointer, and returns the pointer.
fn noted(pointer: *mut u8) -> *mut u8 {
    if pointer.is_null() {
        FAILED.store(true, Ordering::Relaxed);
    }
    pointer
}

// SAFETY: each method calls the same method of `System` with the arguments it
// was given, under the contract its caller met, and returns what `System`
// returns; `noted` only reads the pointer.
unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        noted(unsafe { System.alloc(layout) })
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        noted(unsafe { System.alloc_zeroed(layout) })
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        noted(unsafe { System.realloc(pointer, layout, new_size) })
    }
}

#[global_allocator]
static ALLOCATOR: Watched = Watched;
