// SPDX-License-Identifier: AGPL-3.0-or-later
//! The text a page scene's glyph runs carry, in the order the page draws
//! them, which a PDF's text must give back (story E4-24): each glyph's text
//! runs from its cluster to the next greater cluster of its run, else to the
//! end of the run's text, as `scene::Glyph::cluster` says, and the glyphs of
//! one cluster carry its text once. A soft hyphen where no line breaks,
//! which draws nothing, is no glyph's text; one where a line breaks draws a
//! hyphen, which is its text. Text in the built-in bitmap face is dots,
//! which carry no text (decision 24): between two glyph runs of one line,
//! where a text extractor finds a gap, it reads as a space (story E4-51's
//! mixed frames).
//!
//! [`words`] compares two texts as a reader would, white space aside but
//! never the letters, the hyphens or where words break; [`unspaced`] is for
//! text set along a path, between whose turned glyphs a text extractor puts
//! spaces of its own.
//!
//! Include it with `#[path = "support/drawn_text.rs"] mod drawn_text;`. The
//! crate archive leaves out this folder (`Cargo.toml`, `exclude`).
#![allow(dead_code)]

use mb_studio_render::scene::{Glyph, GlyphRun, Item};

/// The soft hyphen.
const SOFT_HYPHEN: char = '\u{ad}';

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
/// once for each run of glyphs of its cluster, without the soft hyphens
/// that draw nothing.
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
        let own = &run.text[start..end];
        if own == "\u{ad}" {
            text.push(SOFT_HYPHEN);
        } else {
            text.extend(own.chars().filter(|&character| character != SOFT_HYPHEN));
        }
    }
    text
}

/// The sine and cosine of `millidegrees`.
fn turn(millidegrees: i64) -> (f64, f64) {
    (millidegrees as f64 / 1000.0).to_radians().sin_cos()
}

/// Whether `next`, the first glyph of a run, goes on from `last`, the last
/// glyph of the run before, on its line: turned alike, on its baseline
/// within a micrometre, and after it by at most twice `size`.
fn goes_on(last: &Glyph, next: &Glyph, size: f64) -> bool {
    if last.rotation != next.rotation {
        return false;
    }
    let (sin, cos) = turn(last.rotation);
    let (dx, dy) = (next.x - last.x, next.y - last.y);
    let (along, below) = (dx * cos + dy * sin, dy * cos - dx * sin);
    below.abs() <= 1.0 && along > 0.0 && along <= 2.0 * size
}

/// What `items` draw that a PDF's text reads, in the order they are drawn:
/// each glyph run, and text in the bitmap face, which is dots.
enum Drawn<'a> {
    Run(&'a GlyphRun),
    Dots,
}

/// The glyph runs and the bitmap text of `items`, inside groups too, in
/// the order they are drawn.
fn drawn(items: &[Item]) -> Vec<Drawn<'_>> {
    items
        .iter()
        .flat_map(|item| match item {
            Item::GlyphRun(run) => vec![Drawn::Run(run)],
            Item::BitmapText(_) => vec![Drawn::Dots],
            Item::Group(group) => drawn(&group.items),
            _ => Vec::new(),
        })
        .collect()
}

/// The text the glyph runs of `items` carry, in the order they are drawn:
/// a run that does not go on from the one before on its line starts a new
/// line, and one that does after text in the bitmap face, a word.
pub fn drawn_text(items: &[Item]) -> String {
    let mut text = String::new();
    let mut last: Option<(&Glyph, f64)> = None;
    let mut dots = false;
    for item in drawn(items) {
        let run = match item {
            Drawn::Run(run) => run,
            Drawn::Dots => {
                dots = true;
                continue;
            }
        };
        if let (Some((glyph, size)), Some(first)) = (last, run.glyphs.first()) {
            if !goes_on(glyph, first, size.max(run.size)) {
                text.push('\n');
            } else if dots {
                text.push(' ');
            }
        }
        text.push_str(&carried(run));
        if let Some(glyph) = run.glyphs.last() {
            last = Some((glyph, run.size));
            dots = false;
        }
    }
    text
}

/// `text`'s words, each white space between them one space: a hyphen a
/// break adds reads as "-", whether the PDF carries it as U+00AD or as the
/// face's U+002D draws it.
pub fn words(text: &str) -> String {
    text.replace(SOFT_HYPHEN, "-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` without white space, for text set along a path: a text extractor
/// puts spaces of its own between its turned glyphs, and breaks lines where
/// they turn.
pub fn unspaced(text: &str) -> String {
    text.replace(SOFT_HYPHEN, "-")
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}
