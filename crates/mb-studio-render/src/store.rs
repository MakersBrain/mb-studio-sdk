// SPDX-License-Identifier: AGPL-3.0-or-later
//! The resource store by hash (story E2-35): the bytes of each resource the
//! engine holds, under their SHA-256, so that artwork and fonts cross into
//! the engine once and are hashed once.
//!
//! [`ResourceStore::put`] hashes the bytes it is given and keeps them under
//! that hash. A document then names a resource by its `sha256` and leaves
//! its data out: in a v5 document, an empty `dataBase64`, which
//! [`Document::resolve_resources`](crate::v5::Document::resolve_resources)
//! reads from the store. The store lives as long as its owner; it evicts
//! nothing (story E2-42 decides the eviction rule).

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// The most bytes one resource may have in the store: 50 MiB, the
/// `byteLength` limit of a v6 resource (`DocumentLimits::max_resource_bytes`
/// of the `model` feature). A v5 render still refuses a resource over its
/// own 8 MiB limit.
pub const MAX_RESOURCE_BYTES: usize = 50 * 1024 * 1024;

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
#[derive(Clone, PartialEq, Eq)]
pub struct StoredBytes(Arc<[u8]>);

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
}

impl StoreError {
    /// The engine error code (`docs/engine-api.md`).
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::HashMismatch => "resource.hash_mismatch",
            Self::TooLarge => "resource.too_large",
        }
    }

    /// The fixed English message of the code, which names no document data.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::HashMismatch => "The resource's bytes do not have the SHA-256 it was given.",
            Self::TooLarge => "The resource is larger than the engine accepts.",
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for StoreError {}

/// The resources an engine holds, by SHA-256.
#[derive(Debug, Default, Clone)]
pub struct ResourceStore {
    entries: HashMap<String, StoredResource>,
}

impl ResourceStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores `bytes` under `sha256`, with their media type.
    ///
    /// The bytes are hashed once: putting a hash the store already holds
    /// hashes nothing, and succeeds when the bytes are the ones it holds.
    /// Bytes that differ from them cannot have that hash, so they are
    /// refused as a mismatch without being hashed. So callers may put a
    /// resource whenever they are unsure the store holds it.
    ///
    /// # Errors
    ///
    /// [`StoreError::TooLarge`] for more than [`MAX_RESOURCE_BYTES`], checked
    /// first; [`StoreError::HashMismatch`] when `sha256` is not 64
    /// lower-case hex digits or is not the SHA-256 of `bytes`.
    pub fn put(&mut self, sha256: &str, media_type: &str, bytes: &[u8]) -> Result<(), StoreError> {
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
        if sha256_hex(bytes) != sha256 {
            return Err(StoreError::HashMismatch);
        }
        self.entries.insert(
            sha256.to_owned(),
            StoredResource {
                media_type: media_type.to_owned(),
                bytes: StoredBytes(Arc::from(bytes)),
            },
        );
        Ok(())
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
            store.put(EMPTY_SHA256, "image/png", b"abc"),
            Err(StoreError::HashMismatch)
        );
        assert_eq!(
            store.put("not a hash", "image/png", b"abc"),
            Err(StoreError::HashMismatch)
        );
        assert_eq!(
            store.put(&ABC.to_uppercase(), "image/png", b"abc"),
            Err(StoreError::HashMismatch)
        );
        assert!(store.is_empty());
        store.put(ABC, "image/png", b"abc").unwrap();
        // Twice succeeds; other bytes under the same hash do not.
        store.put(ABC, "font/ttf", b"abc").unwrap();
        assert_eq!(
            store.put(ABC, "image/png", b"abd"),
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
            store.put(EMPTY_SHA256, "image/png", &bytes),
            Err(StoreError::TooLarge)
        );
        // At the limit the size passes and the hash is checked.
        assert_eq!(
            store.put("not a hash", "image/png", &bytes[..MAX_RESOURCE_BYTES]),
            Err(StoreError::HashMismatch)
        );
        assert!(store.is_empty());
        assert_eq!(StoreError::TooLarge.code(), "resource.too_large");
        assert_eq!(StoreError::HashMismatch.code(), "resource.hash_mismatch");
    }

    #[cfg(feature = "hash-count")]
    #[test]
    fn hashes_each_resource_once() {
        let mut store = ResourceStore::new();
        let before = hash_count();
        store.put(ABC, "image/png", b"abc").unwrap();
        store.put(ABC, "image/png", b"abc").unwrap();
        let _ = store.put(ABC, "image/png", b"abd");
        let _ = store.put(EMPTY_SHA256, "image/png", &vec![0; MAX_RESOURCE_BYTES + 1]);
        assert_eq!(hash_count() - before, 1);
    }
}
