// SPDX-License-Identifier: AGPL-3.0-or-later
//! A story read for layout: its runs resolved against its defaults, its
//! paragraphs and their settings, and each paragraph's cache key.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use super::bitmap::FACE as BITMAP_FACE;
use super::error::{LayoutError, LayoutErrorCode};
use super::types::{Align, TextOffset};
use crate::model::generated::{FontSource, ParagraphSettingsAlign, StoryDefaultsAlign};
use crate::model::{Font, Story};

const SOFT_HYPHEN: char = '\u{00AD}';
/// U+034F COMBINING GRAPHEME JOINER: zero width, default ignorable, no
/// break opportunity before it, and as long as a soft hyphen in UTF-8 (two
/// bytes) and in UTF-16 (one unit).
const GRAPHEME_JOINER: char = '\u{034F}';

/// One run of the story, resolved against its defaults, with its byte range
/// in the story's text: what the layout reads of it.
#[derive(Debug, Clone)]
pub(super) struct ResolvedRun {
    pub(super) range: Range<usize>,
    /// The index of its font in the fonts the layout was given.
    pub(super) font: usize,
    /// The SHA-256 of that font's resource, or for a run in the built-in
    /// bitmap face, `bitmap-8x8`.
    pub(super) face: Arc<str>,
    /// Whether the run is in the built-in bitmap face (story E4-51).
    pub(super) bitmap: bool,
    /// Micrometres.
    pub(super) size: u64,
    /// Micrometres.
    pub(super) letter_spacing: i64,
}

impl ResolvedRun {
    /// The part of the run in `range`, a paragraph's range; empty at the
    /// paragraph's end for a run that does not meet it.
    pub(super) fn within(&self, range: &Range<usize>) -> Range<usize> {
        self.range.start.clamp(range.start, range.end)..self.range.end.clamp(range.start, range.end)
    }
}

/// The story's runs, resolved; the defaults as one run when the story has
/// none. Each run's font must be a face of `fonts`: an outline face, or the
/// built-in bitmap face when `bitmap` lets the layout lay it out (story
/// E4-51), which it can only at a dpi ([`LayoutErrorCode::BitmapNoDpi`]).
pub(super) fn resolve_runs(
    story: &Story,
    fonts: &[Font],
    bitmap: bool,
) -> Result<Vec<ResolvedRun>, LayoutError> {
    let text = story.text.as_str();
    let defaults = &story.defaults;
    // One face for all the runs in a font.
    let mut faces: Vec<Option<Arc<str>>> = vec![None; fonts.len()];
    let mut resolve = |range: Range<usize>,
                       index: Option<usize>,
                       font: Option<&str>,
                       size: Option<u64>,
                       letter_spacing: Option<i64>| {
        let error = |code| LayoutError {
            run: index,
            ..LayoutError::new(code)
        };
        let id = font.unwrap_or(defaults.font.as_str());
        let font = fonts
            .iter()
            .position(|candidate| candidate.id.as_str() == id)
            .ok_or(error(LayoutErrorCode::UnknownFont))?;
        let (face, in_bitmap) = match &fonts[font].source {
            FontSource::Resource(sha256) => (
                Arc::clone(faces[font].get_or_insert_with(|| Arc::from(sha256.as_str()))),
                false,
            ),
            FontSource::Builtin(_) if bitmap => (
                Arc::clone(faces[font].get_or_insert_with(|| Arc::from(BITMAP_FACE))),
                true,
            ),
            FontSource::Builtin(_) => {
                return Err(LayoutError {
                    font: Some(font),
                    ..error(LayoutErrorCode::BitmapNoDpi)
                });
            }
        };
        Ok(ResolvedRun {
            range,
            font,
            face,
            bitmap: in_bitmap,
            size: size.unwrap_or(defaults.size.0.get()),
            letter_spacing: letter_spacing
                .or(defaults.letter_spacing.map(|spacing| spacing.0))
                .unwrap_or(0),
        })
    };
    if story.runs.is_empty() {
        return Ok(vec![resolve(0..text.len(), None, None, None, None)?]);
    }
    let mut at = 0;
    let mut runs = Vec::with_capacity(story.runs.len());
    for (index, run) in story.runs.iter().enumerate() {
        let end = at + run.text.len();
        if text.get(at..end) != Some(run.text.as_str()) {
            return Err(LayoutError::new(LayoutErrorCode::StoryRuns));
        }
        runs.push(resolve(
            at..end,
            Some(index),
            run.font.as_ref().map(|id| id.as_str()),
            run.size.map(|size| size.0.get()),
            run.letter_spacing.map(|spacing| spacing.0),
        )?);
        at = end;
    }
    if at != text.len() {
        return Err(LayoutError::new(LayoutErrorCode::StoryRuns));
    }
    Ok(runs)
}

/// One paragraph of a story: its text and the runs that style it.
#[derive(Debug)]
pub(super) struct Paragraph<'s> {
    /// Its byte range in the story's text, without the line feed.
    pub(super) range: Range<usize>,
    /// Where it starts in the story's text.
    pub(super) start: TextOffset,
    /// The index of its first run in the resolved runs, and how many runs
    /// style it: the runs its text overlaps, or for an empty paragraph the
    /// run of the line feed that ends it (else of the one before it).
    pub(super) runs: Range<usize>,
    /// Its text as parley lays it out (see [`collapse_soft_hyphens`]).
    pub(super) text: Cow<'s, str>,
    pub(super) align: Align,
    /// Permille of the font size, or `None` for the v4 layout.
    pub(super) line_height: Option<i64>,
}

/// The story's paragraphs, split at line feeds, with their settings: a
/// paragraph's own `align` and `lineHeight` override the defaults', field by
/// field.
pub(super) fn paragraphs<'s>(story: &'s Story, runs: &[ResolvedRun]) -> Vec<Paragraph<'s>> {
    let text = story.text.as_str();
    let defaults = &story.defaults;
    let mut paragraphs = Vec::new();
    let mut start = TextOffset::default();
    let mut byte = 0;
    for (index, part) in text.split('\n').enumerate() {
        let range = byte..byte + part.len();
        let settings = story.paragraphs.get(index);
        let align = settings
            .and_then(|settings| settings.align)
            .map(|align| match align {
                ParagraphSettingsAlign::Left => Align::Left,
                ParagraphSettingsAlign::Center => Align::Center,
                ParagraphSettingsAlign::Right => Align::Right,
                ParagraphSettingsAlign::Justify => Align::Justify,
            })
            .or(defaults.align.map(|align| match align {
                StoryDefaultsAlign::Left => Align::Left,
                StoryDefaultsAlign::Center => Align::Center,
                StoryDefaultsAlign::Right => Align::Right,
                StoryDefaultsAlign::Justify => Align::Justify,
            }))
            .unwrap_or_default();
        let line_height = settings
            .and_then(|settings| settings.line_height)
            .or(defaults.line_height);
        paragraphs.push(Paragraph {
            runs: paragraph_runs(runs, &range, text.len()),
            start,
            text: collapse_soft_hyphens(part),
            range,
            align,
            line_height,
        });
        let utf16 = part.encode_utf16().count() as u32;
        start = TextOffset {
            byte: start.byte + part.len() as u32 + 1,
            utf16: start.utf16 + utf16 + 1,
        };
        byte += part.len() + 1;
    }
    paragraphs
}

/// The runs that style the paragraph at `range` of a text `len` bytes long.
fn paragraph_runs(runs: &[ResolvedRun], range: &Range<usize>, len: usize) -> Range<usize> {
    if range.is_empty() {
        // The run of the line feed that ends the paragraph, else, at the
        // text's end, of the one that ends the paragraph before it.
        let at = range.start.min(len.saturating_sub(1));
        let index = runs
            .iter()
            .position(|run| run.range.contains(&at))
            .unwrap_or(0);
        return index..index + 1;
    }
    let first = runs
        .iter()
        .position(|run| run.range.end > range.start)
        .unwrap_or(0);
    let last = runs[first..]
        .iter()
        .position(|run| run.range.start >= range.end)
        .map_or(runs.len(), |count| first + count);
    first..last.max(first + 1)
}

/// The paragraph's text with each run of two or more soft hyphens collapsed
/// to its last (story E4-09: such runs still pass the box in frames of 8 to
/// 11 mm, spike S2). The ones before the last become U+034F COMBINING
/// GRAPHEME JOINER rather than going, so that every offset into the text
/// stays the story's: it is as long as a soft hyphen in UTF-8 and UTF-16,
/// draws nothing, joins the grapheme before it, and offers no break, so the
/// run keeps one break opportunity, after its last soft hyphen, which draws
/// the hyphen there.
pub(super) fn collapse_soft_hyphens(text: &str) -> Cow<'_, str> {
    if !text.contains("\u{AD}\u{AD}") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == SOFT_HYPHEN && characters.peek() == Some(&SOFT_HYPHEN) {
            out.push(GRAPHEME_JOINER);
        } else {
            out.push(character);
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_of_soft_hyphens_keep_their_last_and_their_length() {
        assert!(matches!(
            collapse_soft_hyphens("in\u{AD}ter"),
            Cow::Borrowed(_)
        ));
        let text = "in\u{AD}\u{AD}ter\u{AD}\u{AD}\u{AD}na\u{AD}";
        let collapsed = collapse_soft_hyphens(text);
        assert_eq!(collapsed, "in\u{34F}\u{AD}ter\u{34F}\u{34F}\u{AD}na\u{AD}");
        assert_eq!(collapsed.len(), text.len());
        assert_eq!(
            collapsed.encode_utf16().count(),
            text.encode_utf16().count()
        );
    }
}
