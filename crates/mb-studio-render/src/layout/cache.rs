// SPDX-License-Identifier: AGPL-3.0-or-later
//! The paragraph cache: each paragraph's layout under a key of all that
//! changes it, the least recently used dropped first. What a shrink-to-fit
//! search (story E4-10) measured of a paragraph at a scale it tried, its
//! [`Fit`], goes in a second cache of the same kind, with bounds of its own
//! ([`Cache::fits`]), so that a search never pushes a layout out.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::paragraph::Fit;
use super::types::{Align, Cluster, Glyph, GlyphRun, Line, ParagraphLayout, Span};

/// How many paragraph layouts the cache keeps at most.
pub const MAX_CACHED_PARAGRAPHS: usize = 4096;

/// About how many bytes of layouts the cache keeps at most. A paragraph
/// whose layout alone is larger is laid out every time.
pub const MAX_CACHED_BYTES: usize = 16 * 1024 * 1024;

/// How many fits the cache of fits keeps at most: about as many as 40
/// searches of a story of 10 paragraphs.
const MAX_CACHED_FITS: usize = 4096;

/// About how many bytes the cache of fits keeps at most, its keys' texts
/// counted.
const MAX_CACHED_FIT_BYTES: usize = 4 * 1024 * 1024;

/// One span as the key holds it: what of a run changes the layout.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct SpanKey {
    /// The span's length in bytes.
    pub(super) len: u32,
    /// The SHA-256 of its face, or `bitmap-8x8` for the built-in bitmap
    /// face.
    pub(super) face: Arc<str>,
    /// Micrometres, before the scale.
    pub(super) size: u64,
    /// Micrometres.
    pub(super) letter_spacing: i64,
}

/// All that a paragraph's layout depends on: its text as laid out, its
/// spans, its settings, the box's width, the wrap and the scale, and for a
/// paragraph with a span in the bitmap face, the dpi of its cells. Colour,
/// underline and italic are not in it, since they do not move a glyph.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) text: Box<str>,
    pub(super) spans: Box<[SpanKey]>,
    pub(super) align: Align,
    pub(super) line_height: Option<i64>,
    /// The bits of the width, in micrometres, and of the scale.
    pub(super) width: u32,
    pub(super) scale: u32,
    pub(super) wrap: bool,
    /// The dpi of a paragraph with a span in the bitmap face (story E4-51),
    /// none for one without.
    pub(super) dpi: Option<u16>,
}

impl Key {
    fn bytes(&self) -> usize {
        size_of::<Self>()
            + self.text.len()
            + self.spans.len() * size_of::<SpanKey>()
            + self.spans.iter().map(|span| span.face.len()).sum::<usize>()
    }
}

/// What the cache holds under a key.
#[derive(Debug, Clone)]
pub(super) enum Cached {
    /// The paragraph's layout.
    Layout(Arc<ParagraphLayout>),
    /// What a shrink-to-fit search measured of it, which its layout gives
    /// too ([`Fit::of`]).
    Fit(Fit),
}

#[derive(Debug)]
struct Entry {
    value: Cached,
    /// When it was last used.
    tick: u64,
    bytes: usize,
}

/// A bounded least-recently-used cache of paragraph layouts, or of fits.
#[derive(Debug)]
pub(super) struct Cache {
    entries: HashMap<Arc<Key>, Entry>,
    /// The keys by when they were last used, oldest first.
    order: BTreeMap<u64, Arc<Key>>,
    tick: u64,
    bytes: usize,
    /// Its bounds, in entries and in bytes.
    max_entries: usize,
    max_bytes: usize,
}

impl Default for Cache {
    /// The cache of layouts, within [`MAX_CACHED_PARAGRAPHS`] and
    /// [`MAX_CACHED_BYTES`].
    fn default() -> Self {
        Self::bounded(MAX_CACHED_PARAGRAPHS, MAX_CACHED_BYTES)
    }
}

impl Cache {
    /// The cache of fits, within its own bounds, so that the fits a search
    /// keeps never push a layout out of the cache of layouts.
    pub(super) fn fits() -> Self {
        Self::bounded(MAX_CACHED_FITS, MAX_CACHED_FIT_BYTES)
    }

    fn bounded(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: BTreeMap::new(),
            tick: 0,
            bytes: 0,
            max_entries,
            max_bytes,
        }
    }

    /// The layout under `key`, which becomes the most recently used; `None`
    /// when the cache holds no layout under it, a fit alone included.
    pub(super) fn get(&mut self, key: &Key) -> Option<Arc<ParagraphLayout>> {
        match self.lookup(key)? {
            Cached::Layout(layout) => Some(layout),
            Cached::Fit(_) => None,
        }
    }

    /// What the cache holds under `key`, which becomes the most recently
    /// used.
    pub(super) fn lookup(&mut self, key: &Key) -> Option<Cached> {
        let entry = self.entries.get_mut(key)?;
        let stored = self.order.remove(&entry.tick)?;
        self.tick += 1;
        entry.tick = self.tick;
        self.order.insert(self.tick, stored);
        Some(entry.value.clone())
    }

    /// Keeps `layout` under `key`, in place of what the cache held under it,
    /// dropping the least recently used entries past the bounds.
    pub(super) fn insert(&mut self, key: Key, layout: Arc<ParagraphLayout>) {
        let bytes = key.bytes() + layout_bytes(&layout);
        self.keep(key, Cached::Layout(layout), bytes);
    }

    /// Keeps `fit` under `key`, unless the cache holds the layout there.
    pub(super) fn insert_fit(&mut self, key: Key, fit: Fit) {
        if self.entries.contains_key(&key) {
            return;
        }
        let bytes = key.bytes() + size_of::<Entry>();
        self.keep(key, Cached::Fit(fit), bytes);
    }

    fn keep(&mut self, key: Key, value: Cached, bytes: usize) {
        if bytes > self.max_bytes {
            return;
        }
        let key = Arc::new(key);
        self.tick += 1;
        if let Some(old) = self.entries.insert(
            Arc::clone(&key),
            Entry {
                value,
                tick: self.tick,
                bytes,
            },
        ) {
            self.order.remove(&old.tick);
            self.bytes -= old.bytes;
        }
        self.order.insert(self.tick, key);
        self.bytes += bytes;
        while self.entries.len() > self.max_entries || self.bytes > self.max_bytes {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                self.bytes -= entry.bytes;
            }
        }
    }

    /// How many layouts and fits it keeps.
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// About how many bytes its layouts, fits and keys take.
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    /// Drops every layout and fit.
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.bytes = 0;
    }
}

/// About how many bytes `layout` takes.
fn layout_bytes(layout: &ParagraphLayout) -> usize {
    size_of::<ParagraphLayout>()
        + layout.spans.len() * size_of::<Span>()
        + layout.lines.len() * size_of::<Line>()
        + layout.clusters.len() * size_of::<Cluster>()
        + layout.glyphs.len() * size_of::<Glyph>()
        + layout.glyph_runs.len() * size_of::<GlyphRun>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> Key {
        Key {
            text: text.into(),
            spans: Box::new([]),
            align: Align::Left,
            line_height: None,
            width: 0,
            scale: 0,
            wrap: true,
            dpi: None,
        }
    }

    fn layout() -> Arc<ParagraphLayout> {
        Arc::new(ParagraphLayout {
            spans: Vec::new(),
            lines: Vec::new(),
            clusters: Vec::new(),
            glyphs: Vec::new(),
            glyph_runs: Vec::new(),
            align: Align::Left,
            height: 0.0,
        })
    }

    #[test]
    fn the_least_recently_used_layout_goes_first() {
        let mut cache = Cache::default();
        for index in 0..MAX_CACHED_PARAGRAPHS {
            cache.insert(key(&index.to_string()), layout());
        }
        // Using the first keeps it; the second is then the oldest.
        assert!(cache.get(&key("0")).is_some());
        cache.insert(key("new"), layout());
        assert_eq!(cache.len(), MAX_CACHED_PARAGRAPHS);
        assert!(cache.get(&key("0")).is_some());
        assert!(cache.get(&key("1")).is_none());
        assert!(cache.get(&key("new")).is_some());
    }

    #[test]
    fn a_fit_never_replaces_a_layout_and_a_layout_replaces_a_fit() {
        let mut cache = Cache::default();
        let fit = Fit {
            widest: 1.0,
            height: 2.0,
            lead: 0.0,
            text_bottom: 2.0,
            baseline: 2.0,
            later_baseline: 0.0,
        };
        cache.insert_fit(key("measured"), fit);
        assert!(cache.get(&key("measured")).is_none());
        assert!(matches!(cache.lookup(&key("measured")), Some(Cached::Fit(held)) if held == fit));
        cache.insert(key("measured"), layout());
        cache.insert_fit(key("measured"), fit);
        assert!(cache.get(&key("measured")).is_some());
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn the_cache_of_fits_keeps_to_its_own_bounds() {
        let mut fits = Cache::fits();
        let fit = Fit {
            widest: 1.0,
            height: 2.0,
            lead: 0.0,
            text_bottom: 2.0,
            baseline: 2.0,
            later_baseline: 0.0,
        };
        for index in 0..=MAX_CACHED_FITS {
            fits.insert_fit(key(&index.to_string()), fit);
        }
        assert_eq!(fits.len(), MAX_CACHED_FITS);
        assert!(fits.lookup(&key("0")).is_none());
        let big = "x".repeat(MAX_CACHED_FIT_BYTES / 3);
        for index in 0..4 {
            fits.insert_fit(key(&format!("{index}{big}")), fit);
        }
        assert!(fits.bytes() <= MAX_CACHED_FIT_BYTES);
    }

    #[test]
    fn the_cache_keeps_to_its_bytes() {
        let mut cache = Cache::default();
        let big = "x".repeat(MAX_CACHED_BYTES / 3);
        for index in 0..4 {
            cache.insert(key(&format!("{index}{big}")), layout());
        }
        assert!(cache.bytes() <= MAX_CACHED_BYTES);
        assert_eq!(cache.len(), 2);
        // Too large to keep at all.
        cache.insert(key(&"x".repeat(MAX_CACHED_BYTES)), layout());
        assert_eq!(cache.len(), 2);
        cache.clear();
        assert_eq!((cache.len(), cache.bytes()), (0, 0));
    }
}
