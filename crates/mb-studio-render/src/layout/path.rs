// SPDX-License-Identifier: AGPL-3.0-or-later
//! A story set along a path (story E4-13): laid out on one line, and each
//! of its characters placed along the path, from the frame's start offset,
//! by the middle of its advance, as SVG's `textPath` places characters
//! (SVG 2, "Text on a path") and as mb-studio's canvas sets such a frame
//! (`ui/canvas/ElementLayer.svelte`, a `<textPath>` whose `startOffset` is
//! the offset in percent, without `text-anchor` or `white-space`).
//!
//! - **One line.** The story's line feeds, carriage returns, tabs and line
//!   and paragraph separators (U+2028, U+2029) are laid out as spaces, one
//!   each, as Chromium 156 lays them out in SVG text in every `white-space`
//!   mode, and its paragraphs as one, left aligned and unwrapped: SVG sets
//!   a `textPath` from its start offset whatever the story's alignment,
//!   since the canvas gives it no `text-anchor`. The frame's box, inset,
//!   overflow and vertical alignment play no part, and a story is never
//!   shrunk: the canvas draws it at its own size. Spaces are kept as the
//!   story holds them, as the frames keep them and mb-studio's SVG export
//!   does (`white-space: pre`), so a carriage return and a line feed are two
//!   spaces. The other control characters keep the advance the text engine
//!   gives them, and the scene draws them as nothing, where Chromium draws
//!   the face's missing glyph for U+0001 and U+000B, leaves out U+000C and
//!   gives U+0085 no advance.
//! - **Characters** are the line's clusters in visual order, left to right,
//!   so a right-to-left run is set as Chromium sets it in a left-to-right
//!   `<text>`, its last character first (decision 11: right-to-left text is
//!   laid out, not tested). A ligature's clusters are one character, whose
//!   advance is theirs together, as SVG takes a ligature as one typographic
//!   character. A character's advance includes its letter spacing, as
//!   Chromium includes it.
//! - **Placement.** The first character starts at the offset, in permille
//!   of the path's length, and each starts where the one before it ends.
//!   A character whose middle lies past the path's end, on an open or a
//!   closed path alike, is not drawn, and the layout
//!   [`overflows`](PathLayout::overflows); one whose middle lies at the end
//!   is drawn. Chromium does not wrap text round a closed path, which SVG 2
//!   allows, and neither does the layout. On a path without length, nothing
//!   is drawn. The schema keeps the offset from 0 to 1000 permille, but a
//!   negative letter spacing can move a character's middle before the
//!   path's start: such a character is not drawn, as SVG hides it, the
//!   characters after it are, and the layout does not overflow for it.
//!
//! Where on the page each character lands, and how it turns, is the
//! scene's (`scene::build`).

use std::borrow::Cow;
use std::ops::Range;

use super::LayoutRequest;
use super::error::LayoutError;
use super::frame::FrameContext;
use super::types::{ClusterFlags, StoryLayout};
use crate::model::generated::{RunText, StoryText};
use crate::model::{Font, Story};

/// The path a story is set along: its length, and where the story starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlongPath {
    /// The length of the path, every subpath's, in micrometres, as the
    /// scene measures it (`scene::path_length`).
    pub length: f64,
    /// Where the story starts, in permille of the length: the frame's
    /// `path.offset`, from 0 to 1000; past 1000, 1000.
    pub offset: u16,
}

/// A story laid out along a path ([`layout_on_path`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PathLayout {
    /// The story's text as it is laid out: its line feeds, carriage
    /// returns, tabs and line and paragraph separators spaces, in which the
    /// layout's offsets count. Its UTF-16 offsets are the story's, a space
    /// being one code unit as each of them is; its UTF-8 offsets are the
    /// story's up to the first separator, three bytes, and two fewer after
    /// each.
    pub text: String,
    /// The story laid out on one line: one paragraph, left aligned and
    /// unwrapped. Its x count from the left of each line, its y from the
    /// paragraph's top.
    pub story: StoryLayout,
    /// [`AlongPath::length`].
    pub length: f64,
    /// The distance along the path where the story starts: the offset times
    /// the length.
    pub start: f64,
    /// Every character, line by line, each line's in visual order.
    pub characters: Vec<PathCharacter>,
    /// Whether a character's middle lies past the path's end, so that it is
    /// not drawn (`TextMetrics.overflows`).
    pub overflows: bool,
}

/// One character of a [`PathLayout`]: one cluster, or a ligature's.
#[derive(Debug, Clone, PartialEq)]
pub struct PathCharacter {
    /// Its paragraph, in the story's [`paragraphs`](StoryLayout::paragraphs).
    pub paragraph: usize,
    /// Its line, in the paragraph's layout.
    pub line: usize,
    /// Its clusters, in the paragraph layout's
    /// [`clusters`](super::ParagraphLayout::clusters), in visual order: one,
    /// or a ligature's, whose glyphs belong to one of them.
    pub clusters: Range<u32>,
    /// The x of its left edge in its paragraph's layout: the first cluster's.
    pub x: f32,
    /// The distance along the path of its left edge, in micrometres.
    pub at: f64,
    /// Its advance, letter spacing included: its clusters'.
    pub advance: f64,
    /// Whether its middle lies past the path's end, or the path has no
    /// length, so that it is not drawn.
    pub past_end: bool,
}

impl PathCharacter {
    /// The distance along the path of its middle, where the path's tangent
    /// turns it.
    #[must_use]
    pub fn middle(&self) -> f64 {
        self.at + self.advance / 2.0
    }
}

/// Lays out `story`, whose runs name `fonts`, along a path (see the module
/// documentation), with the engine and the fonts' sources of `context`,
/// whose `scale` it ignores.
///
/// # Errors
///
/// What [`TextEngine::lay_out`](super::TextEngine::lay_out) refuses: a run in
/// the bitmap face (`layout.bitmap_no_dpi`), which the scene sets straight
/// in its frame instead (E1 decision T8), a font whose bytes are missing or unreadable, and on a
/// story that validation refuses first, runs that do not join to the text
/// or a font not among `fonts`.
pub fn layout_on_path(
    story: &Story,
    fonts: &[Font],
    context: &mut FrameContext<'_>,
    path: AlongPath,
) -> Result<PathLayout, LayoutError> {
    let line = one_line(story);
    let request = LayoutRequest {
        story: &line,
        fonts,
        sources: context.sources,
        width: 0.0,
        wrap: false,
        scale: 1.0,
    };
    let laid = context.engine.lay_out(&request)?;
    let length = if path.length.is_finite() {
        path.length.max(0.0)
    } else {
        0.0
    };
    let start = length * f64::from(path.offset.min(1000)) / 1000.0;
    let characters = place(&laid, start, length);
    Ok(PathLayout {
        text: line.text.to_string(),
        overflows: characters.iter().any(|character| character.past_end),
        story: laid,
        length,
        start,
        characters,
    })
}

/// The characters laid out along a path as spaces, as Chromium lays them
/// out in SVG text: a line feed, a carriage return, a tab, and a line and a
/// paragraph separator.
const SPACES: [char; 5] = ['\n', '\r', '\t', '\u{2028}', '\u{2029}'];

/// `story` as it is laid out along a path: its [`SPACES`] spaces, in its text
/// and its runs', with no paragraph settings and no alignment.
fn one_line(story: &Story) -> Cow<'_, Story> {
    let aligned = story.defaults.align.is_some() || !story.paragraphs.is_empty();
    let spaced = story.text.contains(SPACES);
    if !spaced && !aligned {
        return Cow::Borrowed(story);
    }
    let mut line = story.clone();
    line.defaults.align = None;
    line.paragraphs.clear();
    if spaced {
        // A space for each, one code unit in UTF-16 as each is, so the text
        // keeps its UTF-16 length and the runs their characters.
        if let Ok(text) = StoryText::try_from(story.text.replace(SPACES, " ").as_str()) {
            line.text = text;
        }
        for run in &mut line.runs {
            if let Ok(text) = RunText::try_from(run.text.replace(SPACES, " ").as_str()) {
                run.text = text;
            }
        }
    }
    Cow::Owned(line)
}

/// The characters of `laid`, each line's in visual order, the first from
/// `start` along a path `length` long.
///
/// The story is laid out unwrapped, every separator a space, so it has one
/// paragraph of one line: the engine breaks no line at the other characters
/// Unicode breaks a line at (U+000B, U+000C, U+0085). Should it ever break
/// one, the next line starts where the one before it ends, as the pen says.
fn place(laid: &StoryLayout, start: f64, length: f64) -> Vec<PathCharacter> {
    let mut characters = Vec::new();
    let mut pen = start;
    for (paragraph_index, paragraph) in laid.paragraphs.iter().enumerate() {
        let layout = &paragraph.layout;
        for (line_index, line) in layout.lines.iter().enumerate() {
            let clusters =
                &layout.clusters[line.clusters.start as usize..line.clusters.end as usize];
            let Some(first) = clusters.first() else {
                continue;
            };
            let left = first.x;
            let right = clusters
                .iter()
                .map(|cluster| cluster.x + cluster.advance)
                .fold(left, f32::max);
            let continues = |index: usize, rtl: bool| {
                clusters.get(index).is_some_and(|cluster| {
                    cluster.flags.contains(ClusterFlags::LIGATURE_CONTINUATION)
                        && cluster.flags.contains(ClusterFlags::RTL) == rtl
                })
            };
            let mut index = 0;
            while index < clusters.len() {
                let group_start = index;
                // A ligature's continuations come before its first cluster
                // in a right-to-left run, and after it in a left-to-right one.
                while continues(index, true) {
                    index += 1;
                }
                index = (index + 1).min(clusters.len());
                while continues(index, false) {
                    index += 1;
                }
                let group = &clusters[group_start..index];
                let x = group[0].x;
                let advance: f64 = group.iter().map(|cluster| f64::from(cluster.advance)).sum();
                let at = pen + f64::from(x - left);
                characters.push(PathCharacter {
                    paragraph: paragraph_index,
                    line: line_index,
                    clusters: line.clusters.start + group_start as u32
                        ..line.clusters.start + index as u32,
                    x,
                    at,
                    advance,
                    past_end: length <= 0.0 || at + advance / 2.0 > length,
                });
            }
            pen += f64::from(right - left);
        }
    }
    characters
}
