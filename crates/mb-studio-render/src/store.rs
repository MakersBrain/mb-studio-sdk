// SPDX-License-Identifier: AGPL-3.0-or-later
//! The resource store by hash (story E2-35): the bytes of each resource the
//! engine holds, under their SHA-256, so that artwork and fonts cross into
//! the engine once and are hashed once.
//!
//! [`ResourceStore::put`] hashes the bytes it is given and keeps them under
//! that hash. A document then names a resource by its `sha256` and leaves
//! its data out: in a v5 document, an empty `dataBase64`, which
//! [`Document::resolve_resources`](crate::v5::Document::resolve_resources)
//! reads from the store.
//!
//! The store keeps a resource until [`ResourceStore::retain`] leaves its hash
//! out (story E2-47): the editor sends the hashes its open documents and
//! running jobs use, and the store drops the others. It also holds at most
//! [`MAX_STORE_BYTES`] in all, and refuses a put that would take it over
//! them, so that open documents with many large images cannot grow the
//! engine's memory until it fails.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

/// The most bytes one resource may have in the store: 50 MiB, the
/// `byteLength` limit of a v6 resource (`DocumentLimits::max_resource_bytes`
/// of the `model` feature). A v5 render still refuses a resource over its
/// own 8 MiB limit.
pub const MAX_RESOURCE_BYTES: usize = 50 * 1024 * 1024;

/// The most bytes a store made by [`ResourceStore::new`] holds in all:
/// 256 MiB (story E2-47, the ceiling of decision D3 of the E2-42 record). A
/// put that would take the bytes held over it is refused with
/// [`StoreError::Full`]. It counts the resources' bytes, not the memory they
/// take: WebAssembly memory never shrinks, and freed blocks are reused only
/// by puts that fit them, so the memory can reach about twice the bytes
/// held.
pub const MAX_STORE_BYTES: usize = 256 * 1024 * 1024;

/// The SHA-256 of zero bytes. A resource with this hash and no data is a
/// real empty resource, never one to read from the store.
pub const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Whether `text` is a SHA-256 as documents write it: 64 lower-case hex
/// digits.
#[must_use]
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The SHA-256 of a resource's bytes, as 64 lower-case hex digits. Every
/// hash of a resource goes through here, the store's and a document
/// validation's, so that a test build can count them ([`hash_count`]).
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    #[cfg(feature = "hash-count")]
    HASHES.with(|count| count.set(count.get() + 1));
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(feature = "hash-count")]
thread_local! {
    static HASHES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many resources [`sha256_hex`] has hashed on this thread: the store's
/// puts and the hash checks of document validation. Only in a test build,
/// with the `hash-count` feature.
#[cfg(feature = "hash-count")]
#[must_use]
pub fn hash_count() -> u64 {
    HASHES.with(std::cell::Cell::get)
}

/// The bytes of a stored resource, shared by the store and every document
/// that reads them: cloning copies no byte.
///
/// They are the vector given to [`ResourceStore::put`], kept as it is: an
/// `Arc<Vec<u8>>` rather than an `Arc<[u8]>`, because making an `Arc<[u8]>`
/// from a vector copies its bytes into a new block (story E2-46).
#[derive(Clone, PartialEq, Eq)]
pub struct StoredBytes(Arc<Vec<u8>>);

impl std::ops::Deref for StoredBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for StoredBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "StoredBytes({} bytes)", self.0.len())
    }
}

/// A resource the store holds: its bytes and the media type it was put
/// with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredResource {
    /// The media type given to [`ResourceStore::put`]. A document's own
    /// `mediaType` decides how its resource is read.
    pub media_type: String,
    /// The bytes, whose SHA-256 is the key they are stored under.
    pub bytes: StoredBytes,
}

/// Why [`ResourceStore::put`] refused a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    /// The bytes do not have the SHA-256 they were put under, or that
    /// SHA-256 is not 64 lower-case hex digits.
    HashMismatch,
    /// More than [`MAX_RESOURCE_BYTES`].
    TooLarge,
    /// The bytes would take the store over its ceiling ([`MAX_STORE_BYTES`]
    /// for a store made by [`ResourceStore::new`]).
    Full,
}

impl StoreError {
    /// The engine error code (`docs/engine-api.md`).
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::HashMismatch => "resource.hash_mismatch",
            Self::TooLarge => "resource.too_large",
            Self::Full => "resource.store_full",
        }
    }

    /// The fixed English message of the code, which names no document data.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::HashMismatch => "The resource's bytes do not have the SHA-256 it was given.",
            Self::TooLarge => "The resource is larger than the engine accepts.",
            Self::Full => "The resource store has no room for the resource's bytes.",
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for StoreError {}

/// The resources an engine holds, by SHA-256, within a ceiling on the bytes
/// held in all.
#[derive(Debug, Clone)]
pub struct ResourceStore {
    entries: HashMap<String, StoredResource>,
    /// The bytes of every resource held.
    held: usize,
    /// The most bytes the store holds in all.
    ceiling: usize,
}

impl Default for ResourceStore {
    fn default() -> Self {
        Self::with_ceiling(MAX_STORE_BYTES)
    }
}

impl ResourceStore {
    /// An empty store that holds at most [`MAX_STORE_BYTES`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty store that holds at most `ceiling` bytes in all: for tests
    /// and test builds that reach the ceiling with small resources.
    #[must_use]
    pub fn with_ceiling(ceiling: usize) -> Self {
        Self {
            entries: HashMap::new(),
            held: 0,
            ceiling,
        }
    }

    /// A copy of this store that holds at most `ceiling` bytes in all. It
    /// shares every resource's bytes with this store, so making it copies
    /// no byte, and a put into either leaves the other as it was. The v6
    /// export (story E3-05) puts a document's inline resources into such a
    /// copy, so that every page it projects shares their bytes.
    #[must_use]
    pub fn clone_with_ceiling(&self, ceiling: usize) -> Self {
        Self {
            entries: self.entries.clone(),
            held: self.held,
            ceiling,
        }
    }

    /// Stores `bytes` under `sha256`, with their media type.
    ///
    /// The store keeps the vector it is given, without copying its bytes
    /// (story E2-46): in the WebAssembly module, the block wasm-bindgen copies
    /// the caller's array into is the block the store holds, so a put takes
    /// the memory of its bytes once. A vector with spare capacity is first
    /// shrunk to its length, which may move it; one made by wasm-bindgen,
    /// `to_vec` or `vec!` has none. A vector the store does not keep, because
    /// it holds the hash already or refuses the put, is dropped before `put`
    /// returns.
    ///
    /// The bytes are hashed once: putting a hash the store already holds
    /// hashes nothing, and succeeds when the bytes are the ones it holds.
    /// Bytes that differ from them cannot have that hash, so they are
    /// refused as a mismatch without being hashed. So callers may put a
    /// resource whenever they are unsure the store holds it.
    ///
    /// A new resource whose bytes would take the bytes held over the
    /// store's ceiling is refused before it is hashed (story E2-47). A put
    /// of a hash the store holds adds no bytes, so the ceiling never refuses
    /// it. [`ResourceStore::retain`] frees room.
    ///
    /// # Errors
    ///
    /// [`StoreError::TooLarge`] for more than [`MAX_RESOURCE_BYTES`], checked
    /// first; [`StoreError::HashMismatch`] when `sha256` is not 64
    /// lower-case hex digits or is not the SHA-256 of `bytes`;
    /// [`StoreError::Full`] when the store does not hold `sha256` and the
    /// bytes would take it over its ceiling, checked before the hash.
    pub fn put(
        &mut self,
        sha256: &str,
        media_type: &str,
        mut bytes: Vec<u8>,
    ) -> Result<(), StoreError> {
        if bytes.len() > MAX_RESOURCE_BYTES {
            return Err(StoreError::TooLarge);
        }
        if !is_sha256(sha256) {
            return Err(StoreError::HashMismatch);
        }
        if let Some(held) = self.entries.get(sha256) {
            return if *held.bytes == *bytes {
                Ok(())
            } else {
                Err(StoreError::HashMismatch)
            };
        }
        if bytes.len() > self.ceiling.saturating_sub(self.held) {
            return Err(StoreError::Full);
        }
        if sha256_hex(&bytes) != sha256 {
            return Err(StoreError::HashMismatch);
        }
        bytes.shrink_to_fit();
        self.held += bytes.len();
        self.entries.insert(
            sha256.to_owned(),
            StoredResource {
                media_type: media_type.to_owned(),
                bytes: StoredBytes(Arc::new(bytes)),
            },
        );
        Ok(())
    }

    /// Keeps only the resources whose SHA-256 is in `keep`, and drops the
    /// others (story E2-47). A dropped resource's bytes are freed once no
    /// document that read them holds them any more; a later put of its hash
    /// stores it again. A hash in `keep` that the store does not hold changes
    /// nothing.
    pub fn retain(&mut self, keep: &HashSet<String>) {
        let held = &mut self.held;
        self.entries.retain(|sha256, resource| {
            let kept = keep.contains(sha256);
            if !kept {
                *held -= resource.bytes.len();
            }
            kept
        });
    }

    /// The bytes of every resource the store holds.
    #[must_use]
    pub fn held_bytes(&self) -> usize {
        self.held
    }

    /// The most bytes the store holds in all.
    #[must_use]
    pub fn ceiling(&self) -> usize {
        self.ceiling
    }

    /// The resource stored under `sha256`, if any.
    #[must_use]
    pub fn get(&self, sha256: &str) -> Option<&StoredResource> {
        self.entries.get(sha256)
    }

    /// Whether the store holds `sha256`.
    #[must_use]
    pub fn contains(&self, sha256: &str) -> bool {
        self.entries.contains_key(sha256)
    }

    /// How many resources the store holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the store holds no resource.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn stores_bytes_under_their_hash_and_refuses_others() {
        let mut store = ResourceStore::new();
        assert_eq!(sha256_hex(b""), EMPTY_SHA256);
        assert_eq!(
            store.put(EMPTY_SHA256, "image/png", b"abc".to_vec()),
            Err(StoreError::HashMismatch)
        );
        assert_eq!(
            store.put("not a hash", "image/png", b"abc".to_vec()),
            Err(StoreError::HashMismatch)
        );
        assert_eq!(
            store.put(&ABC.to_uppercase(), "image/png", b"abc".to_vec()),
            Err(StoreError::HashMismatch)
        );
        assert!(store.is_empty());
        store.put(ABC, "image/png", b"abc".to_vec()).unwrap();
        // Twice succeeds; other bytes under the same hash do not.
        store.put(ABC, "font/ttf", b"abc".to_vec()).unwrap();
        assert_eq!(
            store.put(ABC, "image/png", b"abd".to_vec()),
            Err(StoreError::HashMismatch)
        );
        assert_eq!(store.len(), 1);
        let held = store.get(ABC).unwrap();
        assert_eq!(
            (held.media_type.as_str(), &*held.bytes),
            ("image/png", &b"abc"[..])
        );
        assert_eq!(format!("{:?}", held.bytes), "StoredBytes(3 bytes)");
        assert!(store.contains(ABC) && !store.contains(EMPTY_SHA256));
    }

    #[test]
    fn refuses_more_than_fifty_mebibytes_before_hashing() {
        let mut store = ResourceStore::new();
        let bytes = vec![0; MAX_RESOURCE_BYTES + 1];
        assert_eq!(
            store.put(EMPTY_SHA256, "image/png", bytes.clone()),
            Err(StoreError::TooLarge)
        );
        // At the limit the size passes and the hash is checked.
        assert_eq!(
            store.put(
                "not a hash",
                "image/png",
                bytes[..MAX_RESOURCE_BYTES].to_vec()
            ),
            Err(StoreError::HashMismatch)
        );
        assert!(store.is_empty());
        assert_eq!(StoreError::TooLarge.code(), "resource.too_large");
        assert_eq!(StoreError::HashMismatch.code(), "resource.hash_mismatch");
        assert_eq!(StoreError::Full.code(), "resource.store_full");
    }

    /// The bytes of `seed` repeated `length` times, and their hash.
    fn resource(seed: u8, length: usize) -> (String, Vec<u8>) {
        let bytes = vec![seed; length];
        (sha256_hex(&bytes), bytes)
    }

    #[test]
    fn a_new_store_holds_at_most_two_hundred_and_fifty_six_mebibytes() {
        assert_eq!(MAX_STORE_BYTES, 256 * 1024 * 1024);
        assert_eq!(ResourceStore::new().ceiling(), MAX_STORE_BYTES);
        assert_eq!(ResourceStore::default().ceiling(), MAX_STORE_BYTES);
        assert_eq!(ResourceStore::new().held_bytes(), 0);
    }

    #[test]
    fn refuses_a_put_over_the_ceiling_until_a_retain_frees_room() {
        let mut store = ResourceStore::with_ceiling(1024);
        let (first, first_bytes) = resource(1, 600);
        let (second, second_bytes) = resource(2, 424);
        let (third, third_bytes) = resource(3, 425);
        store.put(&first, "image/png", first_bytes.clone()).unwrap();
        store.put(&second, "image/png", second_bytes).unwrap();
        // Exactly at the ceiling: 600 + 424 = 1024.
        assert_eq!(store.held_bytes(), 1024);
        assert_eq!(
            store.put(&third, "image/png", third_bytes.clone()),
            Err(StoreError::Full)
        );
        // A put of a hash held adds nothing, so a full store accepts it.
        store.put(&first, "image/png", first_bytes).unwrap();
        // The ceiling is checked before the hash: the refusal hashes nothing.
        assert_eq!(
            store.put(ABC, "image/png", vec![0; 1]),
            Err(StoreError::Full)
        );
        assert_eq!((store.len(), store.held_bytes()), (2, 1024));
        // Dropping the second frees its 424 bytes, which still leaves no
        // room for 425 more; dropping the first too does.
        store.retain(&HashSet::from([first.clone(), third.clone()]));
        assert_eq!((store.len(), store.held_bytes()), (1, 600));
        assert!(store.contains(&first) && !store.contains(&second));
        assert_eq!(
            store.put(&third, "image/png", third_bytes.clone()),
            Err(StoreError::Full)
        );
        store.retain(&HashSet::new());
        assert!(store.is_empty());
        assert_eq!(store.held_bytes(), 0);
        store.put(&third, "image/png", third_bytes).unwrap();
        assert_eq!(store.held_bytes(), 425);
    }

    #[test]
    fn retain_keeps_the_hashes_listed_and_ignores_others() {
        let mut store = ResourceStore::new();
        store.put(ABC, "image/png", b"abc".to_vec()).unwrap();
        let shared = store.get(ABC).unwrap().bytes.clone();
        // A hash the store lacks changes nothing.
        store.retain(&HashSet::from([ABC.to_owned(), EMPTY_SHA256.to_owned()]));
        assert_eq!((store.len(), store.held_bytes()), (1, 3));
        store.retain(&HashSet::from([EMPTY_SHA256.to_owned()]));
        assert!(store.is_empty() && !store.contains(ABC));
        assert_eq!(store.held_bytes(), 0);
        // A document that read the bytes still holds them.
        assert_eq!(&*shared, b"abc");
        // Put again, the resource is stored and hashed again.
        store.put(ABC, "image/png", b"abc".to_vec()).unwrap();
        assert_eq!(store.held_bytes(), 3);
    }

    #[cfg(feature = "hash-count")]
    #[test]
    fn hashes_each_resource_once() {
        let mut store = ResourceStore::new();
        let before = hash_count();
        store.put(ABC, "image/png", b"abc".to_vec()).unwrap();
        store.put(ABC, "image/png", b"abc".to_vec()).unwrap();
        let _ = store.put(ABC, "image/png", b"abd".to_vec());
        let _ = store.put(EMPTY_SHA256, "image/png", vec![0; MAX_RESOURCE_BYTES + 1]);
        assert_eq!(hash_count() - before, 1);
    }

    #[test]
    fn keeps_the_vector_it_is_given_without_copying_it() {
        let mut store = ResourceStore::new();
        let bytes = b"abc".to_vec();
        let block = bytes.as_ptr();
        store.put(ABC, "image/png", bytes).unwrap();
        // The stored bytes are the argument's block, not a copy of it.
        assert_eq!(store.get(ABC).unwrap().bytes.as_ptr(), block);
        // A put of the hash held compares, keeps the first block, and drops
        // its own.
        let again = b"abc".to_vec();
        let other_block = again.as_ptr();
        assert_ne!(other_block, block);
        store.put(ABC, "image/png", again).unwrap();
        assert_eq!(store.get(ABC).unwrap().bytes.as_ptr(), block);
        // A document's clone of the bytes shares the block too.
        let shared = store.get(ABC).unwrap().bytes.clone();
        assert_eq!(shared.as_ptr(), block);
    }
}
