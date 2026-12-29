// SPDX-License-Identifier: AGPL-3.0-or-later
//! A v6 story in the bitmap face laid out in its text frame, in dots, as the
//! projection hands it to v5 and v5 lays it out (story E4-11): what the text
//! layout (`layout/bitmap.rs`) and the scene (`scene/bitmap.rs`) read.
//!
//! A story without runs is v5's text without runs ([`plain`](super::plain)),
//! its defaults styling the whole text; a story with runs is v5's text with
//! runs ([`lay_out`](super::lay_out)), each run styled by its own settings
//! over the defaults'. The defaults' `align` and `lineHeight` set a story
//! without runs and without a line feed, laid out dot for dot as v5 lays it
//! out. A story without runs whose text holds a line feed has one paragraph
//! per line feed, each laid out by v5's rules alone (decision 21 of the E4
//! stories, story E4-51), where v5 draws the line feed as an empty cell or,
//! wrapping, as the white space between two words. A paragraph's own
//! settings override the defaults' in a story with a line feed or with
//! runs, which v5 could not hold (the projection refuses such a story). A
//! `justify` paragraph is set left: v5 justifies nothing.
//!
//! Sizes and letter spacing are clamped to the schema's 10^8 µm, and line
//! heights to its 100 to 10,000 permille, so that a document validation
//! would refuse is still laid out without overflow.

// The text layout and the scene each read part of what this module lays
// out, and either may be built without the other.
#![cfg_attr(
    not(all(feature = "v5", feature = "text-layout", mb_studio_forks)),
    allow(dead_code)
)]

use std::ops::Range;

use super::{
    Align, BitmapFaces, BitmapStyle, End, Overflow, Settings, cell, dots, lay_out, paragraphs,
    plain, scale, text_size,
};
use crate::model::generated::{FontSource, ParagraphSettingsAlign, StoryDefaultsAlign};
use crate::model::{Font, Story};

/// The schema's largest length, in micrometres.
const MAX_LENGTH: i64 = 100_000_000;

/// Which faces a story's text is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoryFaces {
    /// Every run is in an outline face, a font resource.
    Outline,
    /// Every run is in the bitmap face.
    Bitmap,
    /// Some runs are in the bitmap face and some in an outline face.
    Mixed,
}

/// Which faces `story`'s text is in, its runs' fonts found in `fonts`; the
/// defaults' font for a story without runs and for each run without a font
/// of its own.
///
/// # Errors
///
/// The index of the first run whose font is not in `fonts`, or `None` when
/// that font is the defaults'.
pub(crate) fn story_faces(story: &Story, fonts: &[Font]) -> Result<StoryFaces, Option<usize>> {
    let bitmap = |id: &str, run: Option<usize>| {
        fonts
            .iter()
            .find(|font| font.id.as_str() == id)
            .map(|font| matches!(font.source, FontSource::Builtin(_)))
            .ok_or(run)
    };
    let defaults = story.defaults.font.as_str();
    if story.runs.is_empty() {
        return Ok(if bitmap(defaults, None)? {
            StoryFaces::Bitmap
        } else {
            StoryFaces::Outline
        });
    }
    let (mut some_bitmap, mut some_outline) = (false, false);
    for (index, run) in story.runs.iter().enumerate() {
        let id = run.font.as_ref().map_or(defaults, |font| font.as_str());
        // A run without a font of its own takes the defaults', which is then
        // the one missing.
        let at = run.font.as_ref().map(|_| index);
        if bitmap(id, at)? {
            some_bitmap = true;
        } else {
            some_outline = true;
        }
    }
    Ok(match (some_bitmap, some_outline) {
        (true, true) => StoryFaces::Mixed,
        (true, false) => StoryFaces::Bitmap,
        _ => StoryFaces::Outline,
    })
}

/// A text frame as the bitmap face lays a story out in it: its content box,
/// in whole dots at `dpi` and at least one each way, as v5 places an
/// element's box (`v5/render.rs`, `placement_px`), how it fits the story and
/// where it places the lines it keeps.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) width: i64,
    pub(crate) height: i64,
    pub(crate) overflow: Overflow,
    pub(crate) vertical: Align,
    pub(crate) dpi: u16,
}

/// A story in the bitmap face laid out in its frame ([`lay_out_frame`]), in
/// dots from the content box's top left corner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrameText {
    /// Every line, top first, the ones the frame drops included, which
    /// continue below the kept ones.
    pub(crate) lines: Vec<FrameLine>,
    /// How many of the lines the frame keeps, which v5 draws.
    pub(crate) kept: usize,
    /// The height of every line.
    pub(crate) height: i64,
    /// A shrink-to-fit frame's scale in permille, from 1 to 1000: the scale
    /// it drew the glyphs at over the scale its size gives, or the largest
    /// size it kept over its largest size; `None` for another overflow.
    pub(crate) scale: Option<u16>,
    /// Whether shrink-to-fit made the text smaller.
    pub(crate) shrunk: bool,
    /// Whether a line of a story without runs that does not wrap lost the
    /// characters that whole cells do not hold across the box.
    pub(crate) truncated: bool,
    /// How many times the lines were broken.
    pub(crate) layouts: u32,
    /// Whether the lines follow the story's paragraphs, each line's
    /// [`FrameLine::paragraph`] the index of its own: false for a story
    /// without runs and without a line feed, whose lines v5 breaks in its
    /// whole text.
    pub(crate) by_paragraph: bool,
    /// How each run's characters are drawn, as laid out; one for a story
    /// without runs.
    pub(crate) styles: Vec<RunCells>,
}

/// How a run's characters are drawn in a [`FrameText`]: the scale of its
/// glyphs, its letter spacing in dots, and whether it is slanted and
/// underlined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunCells {
    pub(crate) scale: i64,
    pub(crate) spacing: i64,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
}

impl RunCells {
    /// The advance of each character: [`cell`] at its scale and spacing.
    pub(crate) fn cell(&self) -> i64 {
        cell(self.scale, self.spacing)
    }
}

/// One line of a [`FrameText`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrameLine {
    /// The index of its paragraph, 0 in a story without runs and without a
    /// line feed.
    pub(crate) paragraph: usize,
    /// The byte range of its characters in the story's text.
    pub(crate) range: Range<usize>,
    /// The top of its line box.
    pub(crate) top: i64,
    /// Its line box's height, the distance to the next line's baseline.
    pub(crate) pitch: i64,
    /// Its baseline, the bottom of its cells.
    pub(crate) baseline: i64,
    /// Where its first cell starts.
    pub(crate) x: i64,
    /// The advance of its cells.
    pub(crate) width: i64,
    /// Why it ends.
    pub(crate) end: End,
    /// Its characters, run by run.
    pub(crate) pieces: Vec<FramePiece>,
}

/// Characters of one run on one line of a [`FrameText`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FramePiece {
    /// The index of its run in the story's runs; `None` in a story without
    /// runs.
    pub(crate) run: Option<usize>,
    /// The size it is set at, in dots, shrink-to-fit's included.
    pub(crate) size: i64,
    /// The scale of its glyphs.
    pub(crate) scale: i64,
    /// The advance of each character.
    pub(crate) cell: i64,
    /// Its letter spacing.
    pub(crate) spacing: i64,
    /// Whether its glyphs are slanted.
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    /// Where its first cell starts.
    pub(crate) x: i64,
    /// Its characters, each with its byte range in the story's text, one
    /// cell each from `x`. A space between two words of a story without
    /// runs that wraps stands for the white space between them.
    pub(crate) characters: Vec<(Range<usize>, char)>,
}

impl FramePiece {
    /// The advance of its characters.
    pub(crate) fn advance(&self) -> i64 {
        i64::try_from(self.characters.len())
            .unwrap_or(i64::MAX)
            .saturating_mul(self.cell)
    }
}

/// The style a run, or a story without runs, sets its text in.
#[derive(Debug, Clone, Copy)]
struct Style {
    face: BitmapStyle,
    italic: bool,
    underline: bool,
}

/// Micrometres within the schema's bounds.
fn length(micrometres: i64) -> i64 {
    micrometres.clamp(-MAX_LENGTH, MAX_LENGTH)
}

/// A size in micrometres, as the schema's unsigned positive length.
fn size(micrometres: u64) -> i64 {
    length(i64::try_from(micrometres).unwrap_or(i64::MAX))
}

/// A line height within the schema's bounds.
fn line_height(permille: Option<i64>) -> Option<i64> {
    permille.map(|permille| permille.clamp(100, 10_000))
}

fn align(align: Option<StoryDefaultsAlign>) -> Align {
    match align {
        Some(StoryDefaultsAlign::Center) => Align::Middle,
        Some(StoryDefaultsAlign::Right) => Align::End,
        _ => Align::Start,
    }
}

/// `story`, every run of which is in the bitmap face, laid out in `frame`
/// as v5 lays it out (see the module documentation).
pub(crate) fn lay_out_frame(story: &Story, frame: Frame) -> FrameText {
    let defaults = &story.defaults;
    let dpi = frame.dpi;
    let style = |size_um: u64,
                 spacing_um: Option<i64>,
                 italic: Option<bool>,
                 underline: Option<bool>| Style {
        face: BitmapStyle {
            size: text_size(size(size_um), dpi),
            spacing: dots(length(spacing_um.unwrap_or(0)), dpi),
        },
        italic: italic.unwrap_or(false),
        underline: underline.unwrap_or(false),
    };
    let story_style = style(
        defaults.size.0.get(),
        defaults.letter_spacing.map(|spacing| spacing.0),
        defaults.italic,
        defaults.underline,
    );
    let settings = Settings {
        width: frame.width,
        height: frame.height,
        overflow: frame.overflow,
        line_height: line_height(defaults.line_height),
    };
    if story.runs.is_empty() {
        let text = story.text.as_str();
        if !text.contains('\n') {
            return plain_frame(text, story_style, settings, frame, defaults);
        }
        return plain_paragraphs(story, story_style, settings, frame);
    }
    let styles: Vec<Style> = story
        .runs
        .iter()
        .map(|run| {
            style(
                run.size.map_or(defaults.size.0.get(), |size| size.0.get()),
                run.letter_spacing
                    .or(defaults.letter_spacing)
                    .map(|spacing| spacing.0),
                run.italic.or(defaults.italic),
                run.underline.or(defaults.underline),
            )
        })
        .collect();
    // One style per run: the face's advances add up character by character,
    // so lines break as where v5 joins runs of one style.
    let faces: Vec<BitmapStyle> = styles.iter().map(|style| style.face).collect();
    let mut paragraphs = paragraphs(
        story
            .runs
            .iter()
            .map(|run| run.text.as_str())
            .zip(0..story.runs.len()),
        None,
    );
    let mut aligns = Vec::with_capacity(paragraphs.len());
    for (index, paragraph) in paragraphs.iter_mut().enumerate() {
        let own = story.paragraphs.get(index);
        paragraph.line_height = line_height(
            own.and_then(|settings| settings.line_height)
                .or(defaults.line_height),
        );
        aligns.push(match own.and_then(|settings| settings.align) {
            Some(ParagraphSettingsAlign::Center) => Align::Middle,
            Some(ParagraphSettingsAlign::Right) => Align::End,
            Some(ParagraphSettingsAlign::Left | ParagraphSettingsAlign::Justify) => Align::Start,
            None => align(defaults.align),
        });
    }
    let laid = lay_out(settings, &paragraphs, &faces, &BitmapFaces);
    let mut top = super::offset(frame.vertical, frame.height - laid.height);
    let mut lines = Vec::with_capacity(laid.lines.len());
    let mut fallback = 0;
    for line in &laid.lines {
        let x = super::offset(aligns[line.paragraph], frame.width - line.width);
        let baseline = top + line.baseline;
        let mut pen = x;
        let mut pieces = Vec::with_capacity(line.pieces.len());
        for piece in &line.pieces {
            let face = laid.styles[piece.style];
            let run = &styles[piece.style];
            let piece_scale = scale(face.size);
            let characters: Vec<(Range<usize>, char)> = piece
                .text
                .char_indices()
                .map(|(at, character)| {
                    let start = piece.start + at;
                    (start..start + character.len_utf8(), character)
                })
                .collect();
            let laid_piece = FramePiece {
                run: Some(piece.style),
                size: face.size,
                scale: piece_scale,
                cell: cell(piece_scale, face.spacing),
                spacing: face.spacing,
                italic: run.italic,
                underline: run.underline,
                x: pen,
                characters,
            };
            pen = pen.saturating_add(laid_piece.advance());
            pieces.push(laid_piece);
        }
        let range = super::line_range(
            line,
            paragraphs
                .get(line.paragraph)
                .map_or(fallback, |paragraph| paragraph.start),
        );
        fallback = range.end;
        lines.push(FrameLine {
            paragraph: line.paragraph,
            range,
            top,
            pitch: line.pitch,
            baseline,
            x,
            width: line.width,
            end: line.end,
            pieces,
        });
        top = top.saturating_add(line.pitch);
    }
    let (kept_size, largest) = laid.sizes;
    let shrinks = frame.overflow == Overflow::ShrinkToFit;
    FrameText {
        lines,
        kept: laid.kept,
        height: laid
            .lines
            .iter()
            .map(|line| line.pitch)
            .fold(0, i64::saturating_add),
        scale: shrinks.then(|| permille(kept_size, largest)),
        shrunk: kept_size < largest,
        truncated: false,
        layouts: laid.layouts,
        by_paragraph: true,
        styles: laid
            .styles
            .iter()
            .zip(&styles)
            .map(|(face, style)| RunCells {
                scale: scale(face.size),
                spacing: face.spacing,
                italic: style.italic,
                underline: style.underline,
            })
            .collect(),
    }
}

/// `part` of `whole` in permille, from 1 to 1000.
fn permille(part: i64, whole: i64) -> u16 {
    let permille = i128::from(part) * 1000 / i128::from(whole.max(1));
    u16::try_from(permille.clamp(1, 1000)).unwrap_or(1000)
}

/// A story without runs and without a line feed: v5's [`plain`].
fn plain_frame(
    text: &str,
    style: Style,
    settings: Settings,
    frame: Frame,
    defaults: &crate::model::generated::StoryDefaults,
) -> FrameText {
    let laid = plain(text, style.face.size, style.face.spacing, settings);
    let total = i64::try_from(laid.kept)
        .unwrap_or(i64::MAX)
        .saturating_mul(laid.pitch);
    let mut top = super::offset(frame.vertical, frame.height - total);
    let horizontal = align(defaults.align);
    let count = laid.lines.len();
    let mut lines = Vec::with_capacity(count);
    for (index, characters) in laid.lines.iter().enumerate() {
        // Each character's range runs to the next one's, so that the space
        // standing for the white space between two words covers all of it.
        let mut ranged = Vec::with_capacity(characters.len());
        for (at, &(start, character)) in characters.iter().enumerate() {
            let end = characters.get(at + 1).map_or_else(
                || start + text[start..].chars().next().map_or(0, char::len_utf8),
                |next| next.0,
            );
            ranged.push((start..end, character));
        }
        let piece = FramePiece {
            run: None,
            size: style.face.size,
            scale: laid.scale,
            cell: laid.cell,
            spacing: style.face.spacing,
            italic: style.italic,
            underline: style.underline,
            x: 0,
            characters: ranged,
        };
        let width = piece.advance();
        let x = super::offset(horizontal, frame.width - width);
        let range = match (piece.characters.first(), piece.characters.last()) {
            (Some(first), Some(last)) => first.0.start..last.0.end,
            _ => 0..0,
        };
        lines.push(FrameLine {
            paragraph: 0,
            range,
            top,
            pitch: laid.pitch,
            baseline: top + laid.baseline(),
            x,
            width,
            end: if index + 1 == count {
                End::Paragraph
            } else {
                End::Wrap
            },
            pieces: vec![FramePiece { x, ..piece }],
        });
        top = top.saturating_add(laid.pitch);
    }
    FrameText {
        lines,
        kept: laid.kept,
        height: i64::try_from(count)
            .unwrap_or(i64::MAX)
            .saturating_mul(laid.pitch),
        scale: (settings.overflow == Overflow::ShrinkToFit)
            .then(|| permille(laid.scale, laid.unshrunk)),
        shrunk: laid.scale < laid.unshrunk,
        truncated: laid.truncated,
        layouts: 1,
        by_paragraph: false,
        styles: vec![RunCells {
            scale: laid.scale,
            spacing: style.face.spacing,
            italic: style.italic,
            underline: style.underline,
        }],
    }
}

/// One paragraph of a story without runs ([`plain_paragraphs`]): where it
/// starts in the story's text, its text, and its settings.
struct PlainParagraph<'t> {
    start: usize,
    text: &'t str,
    align: Align,
    line_height: Option<i64>,
}

/// The distance between two baselines of glyphs `glyph` dots high at
/// `line_height`, as [`plain`] spaces its lines.
fn pitch(glyph: i64, line_height: Option<i64>) -> i64 {
    match line_height {
        Some(permille) => (glyph.saturating_mul(permille) / 1000).max(1),
        None => glyph,
    }
}

/// Whether the paragraphs fit a shrink-to-fit box of `settings` at the
/// glyph scale `scale`, one line each (decision 21 of the E4 stories): the
/// widest, of `widest` characters, across by v5's count, each character 8
/// times the scale; and down as decision 16 has it, from the first line's
/// cell top to the last line's baseline no taller than the box, and no line
/// after the first with its baseline below it, so that none is dropped.
fn paragraphs_fit(
    paragraphs: &[PlainParagraph<'_>],
    scale: i64,
    widest: i64,
    settings: Settings,
) -> bool {
    let glyph = super::GLYPH.saturating_mul(scale);
    if widest.saturating_mul(glyph) > settings.width {
        return false;
    }
    let (mut top, mut first_cell_top, mut last_baseline) = (0i64, 0i64, 0i64);
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let pitch = pitch(glyph, paragraph.line_height);
        let lead = (pitch - glyph) / 2;
        let baseline = top.saturating_add(lead + glyph);
        if index == 0 {
            first_cell_top = top + lead;
        } else if baseline > settings.height {
            return false;
        }
        last_baseline = baseline;
        top = top.saturating_add(pitch);
    }
    last_baseline.saturating_sub(first_cell_top) <= settings.height
}

/// A story without runs whose text holds a line feed (decision 21 of the E4
/// stories, story E4-51): one paragraph per line feed, as every other story
/// has, each laid out alone by v5's [`plain`] and its [`wrap`](super::wrap),
/// which v5 keeps calling unchanged: wrapped alone, or the first characters
/// that whole cells hold when the frame does not wrap. Its lines follow the
/// paragraph before, an empty paragraph is one empty line, and a
/// paragraph's own `align` and `lineHeight` override the defaults'.
/// Shrink-to-fit steps the glyphs' scale down one at a time, as v5 does,
/// until the paragraphs fit ([`paragraphs_fit`]). The lines kept are the
/// first and each after it whose baseline is in the box, placed by the
/// frame's vertical alignment as [`plain_frame`] places them.
fn plain_paragraphs(story: &Story, style: Style, settings: Settings, frame: Frame) -> FrameText {
    let defaults = &story.defaults;
    let text = story.text.as_str();
    let mut paragraphs = Vec::new();
    let mut start = 0;
    for (index, part) in text.split('\n').enumerate() {
        let own = story.paragraphs.get(index);
        paragraphs.push(PlainParagraph {
            start,
            text: part,
            align: match own.and_then(|settings| settings.align) {
                Some(ParagraphSettingsAlign::Center) => Align::Middle,
                Some(ParagraphSettingsAlign::Right) => Align::End,
                Some(ParagraphSettingsAlign::Left | ParagraphSettingsAlign::Justify) => {
                    Align::Start
                }
                None => align(defaults.align),
            },
            line_height: line_height(
                own.and_then(|settings| settings.line_height)
                    .or(defaults.line_height),
            ),
        });
        start += part.len() + 1;
    }
    let unshrunk = scale(style.face.size);
    let mut glyph_scale = unshrunk;
    let shrinks = settings.overflow == Overflow::ShrinkToFit;
    if shrinks {
        let widest = paragraphs
            .iter()
            .map(|paragraph| i64::try_from(paragraph.text.chars().count()).unwrap_or(i64::MAX))
            .max()
            .unwrap_or(0);
        while glyph_scale > 1 && !paragraphs_fit(&paragraphs, glyph_scale, widest, settings) {
            glyph_scale -= 1;
        }
    }
    // Each paragraph at the scale found, without `plain`'s own steps: a
    // shrink-to-fit frame does not wrap.
    let overflow = if shrinks {
        Overflow::NoWrap
    } else {
        settings.overflow
    };
    let size = super::GLYPH.saturating_mul(glyph_scale);
    let mut lines = Vec::new();
    let mut truncated = false;
    let mut top = 0i64;
    for (index, paragraph) in paragraphs.iter().enumerate() {
        let laid = plain(
            paragraph.text,
            size,
            style.face.spacing,
            Settings {
                overflow,
                line_height: paragraph.line_height,
                ..settings
            },
        );
        truncated |= laid.truncated;
        let count = laid.lines.len();
        for (at, characters) in laid.lines.iter().enumerate() {
            let mut ranged = Vec::with_capacity(characters.len());
            for (next, &(offset, character)) in characters.iter().enumerate() {
                let end = characters.get(next + 1).map_or_else(
                    || {
                        offset
                            + paragraph.text[offset..]
                                .chars()
                                .next()
                                .map_or(0, char::len_utf8)
                    },
                    |following| following.0,
                );
                ranged.push((paragraph.start + offset..paragraph.start + end, character));
            }
            let piece = FramePiece {
                run: None,
                size: style.face.size,
                scale: laid.scale,
                cell: laid.cell,
                spacing: style.face.spacing,
                italic: style.italic,
                underline: style.underline,
                x: 0,
                characters: ranged,
            };
            let width = piece.advance();
            let x = super::offset(paragraph.align, frame.width - width);
            let range = match (piece.characters.first(), piece.characters.last()) {
                (Some(first), Some(last)) => first.0.start..last.0.end,
                _ => paragraph.start..paragraph.start,
            };
            lines.push(FrameLine {
                paragraph: index,
                range,
                top,
                pitch: laid.pitch,
                baseline: top + laid.baseline(),
                x,
                width,
                end: if at + 1 == count {
                    End::Paragraph
                } else {
                    End::Wrap
                },
                pieces: vec![FramePiece { x, ..piece }],
            });
            top = top.saturating_add(laid.pitch);
        }
    }
    // The first line, and each after it whose baseline is in the box.
    let kept = if settings.overflow.clips() {
        1 + lines[1..]
            .iter()
            .take_while(|line| line.baseline <= settings.height)
            .count()
    } else {
        lines.len()
    };
    let total = lines[..kept]
        .iter()
        .map(|line| line.pitch)
        .fold(0, i64::saturating_add);
    let shift = super::offset(frame.vertical, frame.height - total);
    for line in &mut lines {
        line.top = line.top.saturating_add(shift);
        line.baseline = line.baseline.saturating_add(shift);
    }
    FrameText {
        kept,
        height: top,
        scale: shrinks.then(|| permille(glyph_scale, unshrunk)),
        shrunk: glyph_scale < unshrunk,
        truncated,
        layouts: 1,
        by_paragraph: true,
        styles: vec![RunCells {
            scale: glyph_scale,
            spacing: style.face.spacing,
            italic: style.italic,
            underline: style.underline,
        }],
        lines,
    }
}
