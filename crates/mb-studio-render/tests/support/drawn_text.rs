// SPDX-License-Identifier: AGPL-3.0-or-later
//! The text a page scene's glyph runs carry, in the order the page draws
//! them, which a PDF's text must give back (story E4-24): each glyph's text
//! runs from its cluster to the next greater cluster of its run, else to the
//! end of the run's text, as `scene::Glyph::cluster` says, and the glyphs of
//! one cluster carry its text once.
//!
//! Include it with `#[path = "support/drawn_text.rs"] mod drawn_text;`. The
//! crate archive leaves out this folder (`Cargo.toml`, `exclude`).
#![allow(dead_code)]

use mb_studio_render::scene::{GlyphRun, Item};

/// The glyph runs of `items`, inside groups too, in the order they are
/// drawn.
pub fn glyph_runs(items: &[Item]) -> Vec<&GlyphRun> {
    items
        .iter()
        .flat_map(|item| match item {
            Item::GlyphRun(run) => vec![run],
            Item::Group(group) => glyph_runs(&group.items),
            _ => Vec::new(),
        })
        .collect()
}

/// The text the glyphs of `run` carry, in their order: each glyph's text
/// once for each run of glyphs of its cluster.
pub fn carried(run: &GlyphRun) -> String {
    let mut clusters: Vec<usize> = run
        .glyphs
        .iter()
        .map(|glyph| glyph.cluster as usize)
        .collect();
    clusters.sort_unstable();
    clusters.dedup();
    let mut text = String::new();
    let mut last = None;
    for glyph in &run.glyphs {
        let start = glyph.cluster as usize;
        if last == Some(start) {
            continue;
        }
        last = Some(start);
        let next = clusters.partition_point(|&cluster| cluster <= start);
        let end = clusters.get(next).copied().unwrap_or(run.text.len());
        text.push_str(&run.text[start..end]);
    }
    text
}

/// The text the glyph runs of `items` carry, in the order they are drawn.
pub fn drawn_text(items: &[Item]) -> String {
    glyph_runs(items).into_iter().map(carried).collect()
}

/// `text` without white space and soft hyphens, which a PDF's text
/// extraction lays out its own way: what is left must match character for
/// character.
pub fn letters(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_whitespace() && *character != '\u{ad}')
        .collect()
}
