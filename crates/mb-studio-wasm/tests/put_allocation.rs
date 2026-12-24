// SPDX-License-Identifier: AGPL-3.0-or-later
//! One allocation per put (story E2-46): `put_resource` keeps the vector it
//! is given, so putting a resource allocates no second block of its size,
//! and a put the store does not keep frees its argument before it returns.
//! In the WebAssembly module that vector is the block wasm-bindgen copies the
//! caller's `Uint8Array` into, so a put takes the memory of its bytes once.
//!
//! A counting global allocator watches every block of a mebibyte or more.
//! The file holds one test, so no other test thread allocates while it
//! counts.

use mb_studio_render::store::sha256_hex;
use mb_studio_wasm::ErrorCode;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The smallest block the allocator counts. The resources here are larger,
/// and nothing else a put does allocates that much.
const LARGE: usize = 1 << 20;

static LARGE_ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static LAST_LARGE_FREE: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every call is passed on to `System` unchanged; the counters are
// atomics and allocate nothing. `alloc_zeroed` and `realloc` keep their
// default bodies, which go through `alloc` and `dealloc`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= LARGE {
            LARGE_ALLOCATIONS.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: the caller's contract for `alloc`, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if layout.size() >= LARGE {
            LAST_LARGE_FREE.store(ptr as usize, Ordering::SeqCst);
        }
        // SAFETY: the caller's contract for `dealloc`, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The large blocks `put` allocates, and the address of the last large block
/// freed while it ran (0 for none).
fn counting<T>(put: impl FnOnce() -> T) -> (T, usize, usize) {
    LARGE_ALLOCATIONS.store(0, Ordering::SeqCst);
    LAST_LARGE_FREE.store(0, Ordering::SeqCst);
    let result = put();
    (
        result,
        LARGE_ALLOCATIONS.load(Ordering::SeqCst),
        LAST_LARGE_FREE.load(Ordering::SeqCst),
    )
}

#[test]
fn a_put_allocates_no_copy_of_its_bytes_and_frees_what_it_does_not_keep() {
    let bytes: Vec<u8> = (0..4 * LARGE).map(|index| (index % 251) as u8).collect();
    let sha256 = sha256_hex(&bytes);

    // A new resource: kept as given, so no large block is allocated and none
    // is freed.
    let first = bytes.clone();
    let (result, allocated, freed) =
        counting(|| mb_studio_wasm::put_resource(&sha256, "image/png", first));
    result.unwrap();
    assert_eq!((allocated, freed), (0, 0), "a new put copied its bytes");

    // The hash again: the bytes are compared with the held ones, nothing is
    // allocated, and the argument is freed.
    let again = bytes.clone();
    let block = again.as_ptr() as usize;
    let (result, allocated, freed) =
        counting(|| mb_studio_wasm::put_resource(&sha256, "image/png", again));
    result.unwrap();
    assert_eq!(
        (allocated, freed),
        (0, block),
        "a put of a held hash copied or kept its argument"
    );

    // Other bytes under the held hash: refused, and the argument is freed.
    let mut other = bytes.clone();
    other[0] ^= 1;
    let block = other.as_ptr() as usize;
    let (result, allocated, freed) =
        counting(|| mb_studio_wasm::put_resource(&sha256, "image/png", other));
    assert_eq!(result.unwrap_err().code(), ErrorCode::ResourceHashMismatch);
    assert_eq!((allocated, freed), (0, block));

    // Bytes that are not those of their hash, for a hash the store lacks:
    // hashed, refused, and the argument is freed.
    let unknown = sha256_hex(b"unknown");
    let wrong = bytes.clone();
    let block = wrong.as_ptr() as usize;
    let (result, allocated, freed) =
        counting(|| mb_studio_wasm::put_resource(&unknown, "image/png", wrong));
    assert_eq!(result.unwrap_err().code(), ErrorCode::ResourceHashMismatch);
    assert_eq!((allocated, freed), (0, block));
}
