// SPDX-License-Identifier: AGPL-3.0-or-later
//! The built-in bitmap face, `bitmap-8x8`, laid out in whole dots as v5 lays
//! it out (story E4-11 of mb-studio's `docs/stories/e4-scene-backends.md`),
//! and the breakers of v5's text, which v5's renderer and the v6 text layout
//! share, so that the two cannot drift while v5 lives (until C2).
//!
//! The story asks for `layout/bitmap.rs`. The rules live here instead, beside
//! `woff`, because v5 builds without the `layout` module: the crate archive
//! leaves `src/layout/` out and tests `v5` without `text-layout` (decision 8
//! of the E4 stories), and mb-printer-cli takes `v5` alone. `layout/bitmap.rs`
//! turns what this module lays out into a text frame's layout, and
//! `scene/bitmap.rs` into the scene's [`BitmapText`](crate::scene::BitmapText).
//!
//! v5's rules, in dots at the output's dpi (`v5/render.rs`, `text`, and
//! `v5/render/runs.rs`):
//!
//! - **Sizes** are rounded to dots, halves away from zero, with a minimum of
//!   8 ([`text_size`]). The face's 8 by 8 glyphs are drawn at a whole scale,
//!   `size / 8` and at least 1 ([`scale`]), each bit `scale` dots square. A
//!   character takes a cell of `8 x scale` dots plus the letter spacing in
//!   dots, at least 1 ([`cell`]); a character the face has no glyph for, any
//!   but ASCII, takes its cell and draws nothing. A cell's bottom is the
//!   baseline: the face has no descender.
//! - **Text without runs** ([`plain`]) breaks with [`wrap`], which counts
//!   characters: words, split at white space, joined by one space, as many
//!   characters to a line as whole cells fit across the box, a word longer
//!   than that split. Lines that do not wrap are the text's first characters
//!   that whole cells hold, its line feeds drawn as empty cells; when the
//!   text wraps, a line feed separates words as a space does. Lines are
//!   `8 x scale` dots apart, or that times the line height. Shrink-to-fit
//!   steps the scale down one at a time while the text, on one line, is
//!   wider than the box or a glyph is taller than it (`render.rs`, the cell
//!   rule of decision 16). The v6 layout calls them once per paragraph of a
//!   story whose text holds a line feed (decision 21 of the E4 stories,
//!   `frame.rs`); v5 calls them on its whole text.
//! - **Text with runs** ([`lay_out`]) is v5's runs path, which v5 also lays
//!   out embedded faces with ([`Faces`]): one paragraph per line feed, words
//!   measured run by run ([`build_lines`]), a line as tall as its largest
//!   run, and shrink-to-fit stepping every run's size down by one dot of the
//!   largest size at a time until the lines fit the box's width and their
//!   line boxes its height.
//! - **Kept lines.** Every overflow but `auto-height` keeps the lines whose
//!   baseline lies in the box, and always the first.
//! - **Alignment** ([`offset`]) places each line in the box's width, and the
//!   kept lines in its height, in whole dots, rounded towards zero.
//! - **Drawing** ([`glyph_dots`]): each lit bit of a glyph is `scale` by
//!   `scale` dots; a run set italic shifts each row of dots right by its
//!   height above the baseline times 213 / 1000, rounded towards zero.
//!
//! Lengths are `i64` dots here. v5 computes them in `i32`, which a size far
//! past any page can overflow; within `i32` the two give the same dots.

#[cfg(feature = "model")]
pub(crate) mod frame;

/// The side of the face's glyphs, in bits.
pub(crate) const GLYPH: i64 = 8;

/// v5's synthetic italic shears glyphs by 12 degrees, as browsers do:
/// tan(12°) is about 213 / 1000.
#[cfg(any(feature = "v5", feature = "text-layout"))]
pub(crate) const SLANT_PERMILLE: i32 = 213;

/// `micrometres` at `dpi`, in whole dots, halves away from zero (v5's
/// `micrometres_to_dots`).
pub(crate) fn dots(micrometres: i64, dpi: u16) -> i64 {
    let n = i128::from(micrometres) * i128::from(dpi);
    let rounded = i64::try_from((n.abs() + 12_700) / 25_400).unwrap_or(i64::MAX);
    if n < 0 { -rounded } else { rounded }
}

/// The size of text `size` micrometres high at `dpi`, in dots, at least 8,
/// as v5 sizes every text, in any face.
pub(crate) fn text_size(size: i64, dpi: u16) -> i64 {
    dots(size, dpi).max(8)
}

/// The scale of the face's 8 by 8 glyphs at `size` dots: the dots each bit
/// covers across and down.
pub(crate) fn scale(size: i64) -> i64 {
    (size / GLYPH).max(1)
}

/// The advance of one character of the face at `scale`, with `spacing` dots
/// of letter spacing after it: at least one dot.
pub(crate) fn cell(scale: i64, spacing: i64) -> i64 {
    (GLYPH * scale + spacing).max(1)
}

/// How a box fits its text, as v5's breakers read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Overflow {
    NoWrap,
    WordWrap,
    Clip,
    ShrinkToFit,
    AutoHeight,
}

impl Overflow {
    /// Whether lines wrap in the box's width.
    pub(crate) fn wraps(self) -> bool {
        matches!(self, Self::WordWrap | Self::AutoHeight)
    }

    /// Whether only the lines whose baseline is in the box are kept, and
    /// the box clips the text at its bottom: every overflow but
    /// `auto-height`.
    pub(crate) fn clips(self) -> bool {
        self != Self::AutoHeight
    }
}

/// Where a line goes in the box's width, or the lines in its height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    /// Left, or top.
    Start,
    /// Centred.
    Middle,
    /// Right, or bottom.
    End,
}

/// Where something `room` dots narrower than its box starts in it: `room`
/// is negative when it is wider. A half dot is rounded towards zero, as v5
/// rounds it.
pub(crate) fn offset(align: Align, room: i64) -> i64 {
    match align {
        Align::Start => 0,
        Align::Middle => room / 2,
        Align::End => room,
    }
}

/// How many lines a box `height` dots high keeps when the first baseline is
/// `baseline` dots below its top and lines are `pitch` apart: every line
/// whose baseline lies inside it, and at least one, as v4 did (v5's
/// `lines_with_baseline_inside`). The box then clips what hangs below.
pub(crate) fn lines_with_baseline_inside(height: i64, baseline: i64, pitch: i64) -> usize {
    if height < baseline {
        1
    } else {
        usize::try_from((height - baseline) / pitch.max(1) + 1).unwrap_or(usize::MAX)
    }
}

/// A box of text, as the breakers read it: its size in dots, its overflow
/// and its line height in permille of the size, `None` for v4's stacked em
/// boxes, which [`plain`] reads ([`lay_out`] reads each paragraph's).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Settings {
    pub(crate) width: i64,
    pub(crate) height: i64,
    pub(crate) overflow: Overflow,
    pub(crate) line_height: Option<i64>,
}

/// Text without runs in the bitmap face, laid out ([`plain`]).
#[derive(Debug, Clone)]
pub(crate) struct Plain {
    /// The scale the glyphs are drawn at.
    pub(crate) scale: i64,
    /// The scale the size gives, before shrink-to-fit.
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) unshrunk: i64,
    /// The advance of one character.
    pub(crate) cell: i64,
    /// The height of a glyph, `8 x scale`.
    pub(crate) glyph: i64,
    /// The distance from one line's baseline to the next one's.
    pub(crate) pitch: i64,
    /// Each line's characters, with their byte offsets in the text.
    pub(crate) lines: Vec<Vec<(usize, char)>>,
    /// How many of the lines the box keeps.
    pub(crate) kept: usize,
    /// Whether a line that does not wrap lost characters past the box.
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) truncated: bool,
}

impl Plain {
    /// Where each line's baseline lies below the top of its line box: the
    /// glyph's cell centred in the box.
    pub(crate) fn baseline(&self) -> i64 {
        (self.pitch - self.glyph) / 2 + self.glyph
    }
}

/// v5's text without runs in the bitmap face (`v5/render.rs`, `text`): `text`
/// at `size` dots with `spacing` dots of letter spacing, in a box of
/// `settings`.
pub(crate) fn plain(text: &str, size: i64, spacing: i64, settings: Settings) -> Plain {
    let Settings {
        width,
        height,
        overflow,
        line_height,
    } = settings;
    let unshrunk = scale(size);
    let mut scale = unshrunk;
    if overflow == Overflow::ShrinkToFit {
        let count = i64::try_from(text.chars().count()).unwrap_or(i64::MAX);
        while scale > 1 && (count.saturating_mul(GLYPH * scale) > width || GLYPH * scale > height) {
            scale -= 1;
        }
    }
    let cell = cell(scale, spacing);
    let glyph = GLYPH * scale;
    let pitch = match line_height {
        Some(permille) => (glyph * permille / 1000).max(1),
        None => glyph,
    };
    let most = usize::try_from((width / cell).max(1)).unwrap_or(usize::MAX);
    let (lines, truncated) = if overflow.wraps() {
        (wrap(text, most), false)
    } else {
        let line: Vec<(usize, char)> = text.char_indices().take(most).collect();
        let truncated = text[line.last().map_or(0, |(at, c)| at + c.len_utf8())..]
            .chars()
            .next()
            .is_some();
        (vec![line], truncated)
    };
    let mut plain = Plain {
        scale,
        unshrunk,
        cell,
        glyph,
        pitch,
        lines,
        kept: 0,
        truncated,
    };
    plain.kept = if overflow.clips() {
        lines_with_baseline_inside(height, plain.baseline(), pitch).min(plain.lines.len())
    } else {
        plain.lines.len()
    };
    plain
}

/// v5's breaker of text without runs in the bitmap face (`v5/render.rs`,
/// `wrap`): the words of `text`, split at white space, on lines of at most
/// `most` characters, one space between two words on a line, a word longer
/// than a line split into lines of `most`. Each character comes with its
/// byte offset in `text`; the space between two words has the offset of the
/// first white space between them. A text without words is one empty line.
pub(crate) fn wrap(text: &str, most: usize) -> Vec<Vec<(usize, char)>> {
    let mut lines = Vec::new();
    let mut line: Vec<(usize, char)> = Vec::new();
    let mut characters = text.char_indices().peekable();
    loop {
        // The next word: the white space before it, then its characters.
        let mut gap = None;
        while let Some(&(at, character)) = characters.peek() {
            if !character.is_whitespace() {
                break;
            }
            gap.get_or_insert(at);
            characters.next();
        }
        let mut word = Vec::new();
        while let Some(&(at, character)) = characters.peek() {
            if character.is_whitespace() {
                break;
            }
            word.push((at, character));
            characters.next();
        }
        if word.is_empty() {
            break;
        }
        if !line.is_empty() && line.len() + 1 + word.len() > most {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            // Words on one line follow white space, so `gap` is set.
            line.push((gap.unwrap_or(0), ' '));
        }
        for character in word {
            if line.len() == most {
                lines.push(std::mem::take(&mut line));
            }
            line.push(character);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// What v5's breakers measure a run's text with: its faces. v5's runs path
/// lays out embedded faces beside the bitmap face, so it measures through
/// this too.
pub(crate) trait Faces {
    /// A run's settings as the breakers read them. Runs of equal styles
    /// share pieces.
    type Style: Copy + PartialEq;

    /// The style's size, in dots.
    fn size(&self, style: &Self::Style) -> i64;

    /// The style at `size` dots.
    fn resized(&self, style: &Self::Style, size: i64) -> Self::Style;

    /// The advance of `text` in the style, its letter spacing included.
    fn advance(&self, style: &Self::Style, text: &str) -> i64;

    /// The distance above and below the baseline that a line of the style
    /// holds.
    fn extent(&self, style: &Self::Style) -> (i64, i64);

    /// The em box a line of the style takes without a line height, as v4
    /// stacked them.
    fn em(&self, style: &Self::Style) -> i64;
}

/// The bitmap face, as v5's breakers measure it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BitmapFaces;

/// A run in the bitmap face: its size and letter spacing, in dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BitmapStyle {
    pub(crate) size: i64,
    pub(crate) spacing: i64,
}

impl Faces for BitmapFaces {
    type Style = BitmapStyle;

    fn size(&self, style: &BitmapStyle) -> i64 {
        style.size
    }

    fn resized(&self, style: &BitmapStyle, size: i64) -> BitmapStyle {
        BitmapStyle { size, ..*style }
    }

    fn advance(&self, style: &BitmapStyle, text: &str) -> i64 {
        let count = i64::try_from(text.chars().count()).unwrap_or(i64::MAX);
        count.saturating_mul(cell(scale(style.size), style.spacing))
    }

    fn extent(&self, style: &BitmapStyle) -> (i64, i64) {
        // The cell has no descender: its bottom is the baseline.
        (GLYPH * scale(style.size), 0)
    }

    fn em(&self, style: &BitmapStyle) -> i64 {
        GLYPH * scale(style.size)
    }
}

/// Text of one style on one line, or in one paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Piece {
    /// The style's index.
    pub(crate) style: usize,
    pub(crate) text: String,
    /// The byte offset of its text in the text the runs make.
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) start: usize,
}

/// One paragraph of runs: the text between two line feeds.
#[derive(Debug, Clone)]
pub(crate) struct Paragraph {
    /// Its text, run by run.
    pub(crate) pieces: Vec<Piece>,
    /// The style an empty paragraph takes its height from.
    pub(crate) style: usize,
    /// Its line height in permille of the size, `None` for v4's stacked em
    /// boxes. v5 sets every paragraph of a text alike.
    pub(crate) line_height: Option<i64>,
    /// The byte offset where it starts in the text the runs make.
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) start: usize,
}

/// Why a line ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// Its paragraph ends.
    Paragraph,
    /// It wraps.
    Wrap,
}

/// One line of runs, as v5's breaker gives it.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    pub(crate) pieces: Vec<Piece>,
    /// The advance of the pieces, without the spaces a wrap left at its end.
    pub(crate) width: i64,
    /// The distance from its baseline to the next line's.
    pub(crate) pitch: i64,
    /// Where its baseline lies below its top.
    pub(crate) baseline: i64,
    /// The index of its paragraph.
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) paragraph: usize,
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) end: End,
}

/// The paragraphs of `runs`, each its text and the index of its style, one
/// per line feed (v5's `paragraphs`): each paragraph's pieces, and the style
/// an empty one takes its height from, the last run's that touches it, each
/// with the line height `line_height`.
pub(crate) fn paragraphs<'t>(
    runs: impl IntoIterator<Item = (&'t str, usize)>,
    line_height: Option<i64>,
) -> Vec<Paragraph> {
    let mut paragraphs = vec![Paragraph {
        pieces: Vec::new(),
        style: 0,
        line_height,
        start: 0,
    }];
    let mut at = 0;
    for (text, style) in runs {
        for (index, part) in text.split('\n').enumerate() {
            if index > 0 {
                // The line feed before this part.
                at += 1;
                paragraphs.push(Paragraph {
                    pieces: Vec::new(),
                    style,
                    line_height,
                    start: at,
                });
            }
            let current = paragraphs.last_mut().expect("starts with one paragraph");
            if current.pieces.is_empty() {
                current.style = style;
            }
            if !part.is_empty() {
                current.pieces.push(Piece {
                    style,
                    text: part.to_owned(),
                    start: at,
                });
            }
            at += part.len();
        }
    }
    paragraphs
}

/// Words and the spaces between them, each split where the style changes.
fn tokens(pieces: &[Piece]) -> Vec<(bool, Vec<Piece>)> {
    let mut tokens: Vec<(bool, Vec<Piece>)> = Vec::new();
    for piece in pieces {
        for (at, character) in piece.text.char_indices() {
            let space = character.is_whitespace();
            if tokens.last().is_none_or(|(kind, _)| *kind != space) {
                tokens.push((space, Vec::new()));
            }
            let parts = &mut tokens.last_mut().expect("just pushed").1;
            match parts.last_mut() {
                Some(last) if last.style == piece.style => last.text.push(character),
                _ => parts.push(Piece {
                    style: piece.style,
                    text: character.to_string(),
                    start: piece.start + at,
                }),
            }
        }
    }
    tokens
}

/// v5's breaker of text with runs (`v5/render/runs.rs`, `build_lines`):
/// `paragraphs` broken into lines `width` dots wide when `wrap`, else one
/// line per paragraph, in `styles` measured by `faces`. Spaces are kept
/// inside a line, as `white-space: pre-wrap` does; where a line wraps, the
/// spaces at the break are dropped. A line is as tall as its largest style:
/// with its paragraph's line height, its largest size times it, the tallest
/// ascent and descent centred in it as CSS centres them; without, the
/// largest em, its baseline at its bottom.
pub(crate) fn build_lines<F: Faces>(
    paragraphs: &[Paragraph],
    styles: &[F::Style],
    faces: &F,
    width: i64,
    wrap: bool,
) -> Vec<Line> {
    let measure = |pieces: &[Piece]| -> i64 {
        pieces
            .iter()
            .map(|piece| faces.advance(&styles[piece.style], &piece.text))
            .fold(0, i64::saturating_add)
    };
    let mut lines = Vec::new();
    for (number, paragraph) in paragraphs.iter().enumerate() {
        let mut rows: Vec<Vec<Piece>> = Vec::new();
        if !wrap {
            let mut row = Vec::new();
            append(&mut row, paragraph.pieces.clone());
            rows.push(row);
        } else {
            // Rows are measured whole, as drawn.
            let mut row: Vec<Piece> = Vec::new();
            let mut spaces: Vec<Piece> = Vec::new();
            let mut first = true;
            for (space, parts) in tokens(&paragraph.pieces) {
                if space {
                    spaces = parts;
                    continue;
                }
                let gap = std::mem::take(&mut spaces);
                if first {
                    // The paragraph's leading spaces stay.
                    first = false;
                    append(&mut row, gap);
                    break_word(parts, &mut row, &mut rows, width, &measure);
                    continue;
                }
                let mut candidate = row.clone();
                append(&mut candidate, gap);
                append(&mut candidate, parts.clone());
                if !row.is_empty() && measure(&candidate) <= width {
                    row = candidate;
                    continue;
                }
                if !row.is_empty() {
                    rows.push(std::mem::take(&mut row));
                }
                break_word(parts, &mut row, &mut rows, width, &measure);
            }
            rows.push(row);
        }
        let last = rows.len().saturating_sub(1);
        for (index, row) in rows.into_iter().enumerate() {
            let used: Vec<usize> = if row.is_empty() {
                vec![paragraph.style]
            } else {
                row.iter().map(|piece| piece.style).collect()
            };
            let size = used
                .iter()
                .map(|&style| faces.size(&styles[style]))
                .max()
                .unwrap_or(1);
            let (ascent, descent) = used.iter().fold((0, 0), |(a, d), &style| {
                let (sa, sd) = faces.extent(&styles[style]);
                (a.max(sa), d.max(sd))
            });
            let (pitch, baseline) = match paragraph.line_height {
                // CSS centres the tallest ascent plus descent in the line box
                // (half-leading).
                Some(permille) => {
                    let pitch = (size.saturating_mul(permille) / 1000).max(1);
                    (pitch, (pitch - ascent - descent) / 2 + ascent)
                }
                // Stacked em boxes with the baseline at their bottom, as v4
                // printed.
                None => {
                    let em = used
                        .iter()
                        .map(|&style| faces.em(&styles[style]))
                        .max()
                        .unwrap_or(1)
                        .max(1);
                    (em, em)
                }
            };
            let width = measure(&row);
            lines.push(Line {
                pieces: row,
                width,
                pitch,
                baseline,
                paragraph: number,
                end: if index == last {
                    End::Paragraph
                } else {
                    End::Wrap
                },
            });
        }
    }
    lines
}

/// Places a word character by character, starting new rows where it
/// overflows.
fn break_word(
    parts: Vec<Piece>,
    row: &mut Vec<Piece>,
    rows: &mut Vec<Vec<Piece>>,
    width: i64,
    measure: &impl Fn(&[Piece]) -> i64,
) {
    let mut whole = row.clone();
    append(&mut whole, parts.clone());
    if measure(&whole) <= width {
        *row = whole;
        return;
    }
    for piece in parts {
        for (at, character) in piece.text.char_indices() {
            let single = vec![Piece {
                style: piece.style,
                text: character.to_string(),
                start: piece.start + at,
            }];
            let mut candidate = row.clone();
            append(&mut candidate, single.clone());
            if !row.is_empty() && measure(&candidate) > width {
                rows.push(std::mem::take(row));
                *row = single;
            } else {
                *row = candidate;
            }
        }
    }
}

/// Adds pieces to a row, joining neighbours of one style so they are shaped
/// together.
fn append(row: &mut Vec<Piece>, pieces: Vec<Piece>) {
    for piece in pieces {
        match row.last_mut() {
            Some(last) if last.style == piece.style => last.text.push_str(&piece.text),
            _ => row.push(piece),
        }
    }
}

/// Text with runs, laid out ([`lay_out`]).
#[derive(Debug, Clone)]
pub(crate) struct Laid<S> {
    /// Every line, the ones the box drops included.
    pub(crate) lines: Vec<Line>,
    /// How many of the lines the box keeps.
    pub(crate) kept: usize,
    /// The height of the kept lines.
    pub(crate) height: i64,
    /// The styles the lines were laid out with; shrink-to-fit scales their
    /// sizes.
    pub(crate) styles: Vec<S>,
    /// The largest size shrink-to-fit kept, and the largest size before it:
    /// equal unless the text was shrunk.
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) sizes: (i64, i64),
    /// How many times the lines were broken: once, and once per size
    /// shrink-to-fit tried.
    #[cfg_attr(not(feature = "model"), allow(dead_code))]
    pub(crate) layouts: u32,
}

/// v5's text with runs (`v5/render/runs.rs`, `lay_out`): `paragraphs`, in
/// `styles` measured by `faces`, in a box of `settings`, each paragraph at
/// its own line height.
pub(crate) fn lay_out<F: Faces>(
    settings: Settings,
    paragraphs: &[Paragraph],
    styles: &[F::Style],
    faces: &F,
) -> Laid<F::Style> {
    let Settings {
        width,
        height,
        overflow,
        ..
    } = settings;
    let mut styles = styles.to_vec();
    let largest = styles
        .iter()
        .map(|style| faces.size(style))
        .max()
        .unwrap_or(1);
    let mut kept_size = largest;
    let mut layouts = 0;
    if overflow == Overflow::ShrinkToFit {
        // Every run shrinks by the same factor, a dot of the largest size at
        // a time.
        for target in (1..=largest).rev() {
            let scaled: Vec<F::Style> = styles
                .iter()
                .map(|style| {
                    let size =
                        i128::from(faces.size(style)) * i128::from(target) / i128::from(largest);
                    faces.resized(style, i64::try_from(size).unwrap_or(i64::MAX).max(1))
                })
                .collect();
            let lines = build_lines(paragraphs, &scaled, faces, width, false);
            layouts += 1;
            let wide = lines.iter().any(|line| line.width > width);
            let tall = lines
                .iter()
                .map(|line| line.pitch)
                .fold(0, i64::saturating_add)
                > height;
            if target == 1 || !(wide || tall) {
                styles = scaled;
                kept_size = target;
                break;
            }
        }
    }
    let lines = build_lines(paragraphs, &styles, faces, width, overflow.wraps());
    layouts += 1;
    let kept = if overflow.clips() {
        // A clipped box keeps every line whose baseline lies inside it, and
        // at least one.
        let mut top = 0i64;
        let mut keep = 0;
        for line in &lines {
            if keep > 0 && top.saturating_add(line.baseline) > height {
                break;
            }
            top = top.saturating_add(line.pitch);
            keep += 1;
        }
        keep
    } else {
        lines.len()
    };
    let height = lines[..kept]
        .iter()
        .map(|line| line.pitch)
        .fold(0, i64::saturating_add);
    Laid {
        lines,
        kept,
        height,
        styles,
        sizes: (kept_size, largest),
        layouts,
    }
}

/// The byte range of the text a line's pieces hold, in the text the runs
/// make; empty at `fallback` for a line without pieces.
#[cfg(feature = "model")]
pub(crate) fn line_range(line: &Line, fallback: usize) -> std::ops::Range<usize> {
    match (line.pieces.first(), line.pieces.last()) {
        (Some(first), Some(last)) => first.start..last.start + last.text.len(),
        _ => fallback..fallback,
    }
}

/// The 8 by 8 glyph of `character`, its rows top first, the least
/// significant bit leftmost, as font8x8 gives them; `None` for a character
/// outside ASCII, which the face lacks. The scene draws it (`v5` with
/// `model`), and the text layout gives it to each piece in the face (story
/// E4-14), so both features bring font8x8.
#[cfg(any(feature = "v5", feature = "text-layout"))]
pub(crate) fn glyph(character: char) -> Option<[u8; 8]> {
    use font8x8::{BASIC_FONTS, UnicodeFonts};
    BASIC_FONTS.get(character)
}

/// Calls `dot` with each dot the glyph `rows` lights, its top-left bit's
/// top-left dot at `left`, `top`, each bit `scale` dots square: rows top
/// first, the least significant bit leftmost, as font8x8 gives them. With a
/// `slant` in permille, each row of dots moves right by its height above the
/// baseline, the cell's bottom edge, times `slant / 1000`, rounded towards
/// zero, as v5 slants an italic run.
#[cfg(feature = "v5")]
pub(crate) fn glyph_dots(
    rows: &[u8; 8],
    left: i64,
    top: i64,
    scale: i64,
    slant: i64,
    mut dot: impl FnMut(i64, i64),
) {
    let baseline = top + GLYPH * scale;
    for (row, bits) in (0..).zip(rows) {
        for column in 0..GLYPH {
            if bits & (1 << column) == 0 {
                continue;
            }
            for down in 0..scale {
                let y = top + row * scale + down;
                let shift = (baseline - y) * slant / 1000;
                for across in 0..scale {
                    dot(left + column * scale + across + shift, y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_round_halves_away_from_zero() {
        // 1 dot at 254 dpi is 100 µm.
        assert_eq!(dots(150, 254), 2);
        assert_eq!(dots(149, 254), 1);
        assert_eq!(dots(-150, 254), -2);
        assert_eq!(text_size(100, 203), 8);
        assert_eq!(text_size(3_000, 203), 24);
    }

    #[test]
    fn wrap_counts_characters_and_keeps_offsets() {
        let text = "ab  cd\nefghij";
        let lines = wrap(text, 4);
        let strings: Vec<String> = lines
            .iter()
            .map(|line| line.iter().map(|(_, c)| c).collect())
            .collect();
        assert_eq!(strings, ["ab", "cd", "efgh", "ij"]);
        let lines = wrap(text, 5);
        let strings: Vec<String> = lines
            .iter()
            .map(|line| line.iter().map(|(_, c)| c).collect())
            .collect();
        assert_eq!(strings, ["ab cd", "efghi", "j"]);
        // The space between `ab` and `cd` stands for the first of the two.
        assert_eq!(lines[0][2], (2, ' '));
        assert_eq!(lines[0][3], (4, 'c'));
        assert_eq!(wrap("   ", 3), [Vec::new()]);
    }

    /// Every text is at least 8 dots, as v5 sizes it (`.max(8)`): a line
    /// height in permille scales those 8 dots, not the size's own 6.
    #[test]
    fn a_size_under_8_dots_is_8() {
        // 800 µm at 203 dpi is 6 dots.
        assert_eq!(dots(800, 203), 6);
        let size = text_size(800, 203);
        assert_eq!(size, 8);
        let styles = [BitmapStyle { size, spacing: 0 }];
        let lines = build_lines(
            &paragraphs([("a", 0)], Some(1500)),
            &styles,
            &BitmapFaces,
            100,
            false,
        );
        assert_eq!(lines[0].pitch, 12);
    }

    /// Where a line, or the lines, start in a box: a half dot rounded
    /// towards zero, as v5 rounds `(w - line_width) / 2`, also for a line
    /// wider than the box.
    #[test]
    fn a_centred_line_rounds_its_half_dot_towards_zero() {
        assert_eq!(offset(Align::Middle, 3), 1);
        assert_eq!(offset(Align::Middle, -3), -1);
        assert_eq!(offset(Align::End, -3), -3);
        assert_eq!(offset(Align::Start, -3), 0);
    }

    /// Shrink-to-fit without runs keeps a scale whose line fits the box
    /// exactly, across and down, and steps down where it passes it by a
    /// dot, as v5's `> w` and `> h` do.
    #[test]
    fn shrink_without_runs_keeps_an_exact_fit() {
        let settings = |width, height| Settings {
            width,
            height,
            overflow: Overflow::ShrinkToFit,
            line_height: None,
        };
        // `AB` at 24 dots, a scale of 3: two cells of 24 dots, 24 high.
        assert_eq!(plain("AB", 24, 0, settings(48, 24)).scale, 3);
        assert_eq!(plain("AB", 24, 0, settings(47, 24)).scale, 2);
        assert_eq!(plain("AB", 24, 0, settings(48, 23)).scale, 2);
    }

    /// The runs' breaker keeps a word on a row that it fills exactly, and
    /// breaks a word longer than a row where a character would pass the
    /// row's width, as v5's `<= width` and `> width` do.
    #[test]
    fn runs_wrap_and_break_words_at_an_exact_fit() {
        let styles = [BitmapStyle {
            size: 8,
            spacing: 0,
        }];
        let rows = |text: &str, width: i64| -> Vec<String> {
            build_lines(
                &paragraphs([(text, 0)], None),
                &styles,
                &BitmapFaces,
                width,
                true,
            )
            .iter()
            .map(|line| {
                line.pieces
                    .iter()
                    .map(|piece| piece.text.as_str())
                    .collect()
            })
            .collect()
        };
        // Cells of 8 dots: `ab cd` is 40.
        assert_eq!(rows("ab cd", 40), ["ab cd"]);
        assert_eq!(rows("ab cd", 39), ["ab", "cd"]);
        // `abcdef` is 48, broken into rows that three cells fill exactly.
        assert_eq!(rows("abcdef", 24), ["abc", "def"]);
        assert_eq!(rows("abcdef", 23), ["ab", "cd", "ef"]);
    }

    /// A clipped box with runs keeps a line whose baseline lies on its
    /// bottom edge, and drops it from a box a dot shorter, as v5's `> h`
    /// does.
    #[test]
    fn runs_keep_a_line_whose_baseline_is_on_the_box_bottom() {
        let styles = [BitmapStyle {
            size: 8,
            spacing: 0,
        }];
        let paragraphs = paragraphs([("a\nb", 0)], None);
        let kept = |height| {
            let settings = Settings {
                width: 100,
                height,
                overflow: Overflow::Clip,
                line_height: None,
            };
            lay_out(settings, &paragraphs, &styles, &BitmapFaces).kept
        };
        // Lines of 8 dots, each baseline at its bottom: the second's at 16.
        assert_eq!(kept(16), 2);
        assert_eq!(kept(15), 1);
    }

    /// v5's slant, 213 permille: the dot 61 rows above the baseline moves
    /// 12 dots right, 12.993 rounded towards zero, where 214 would move it
    /// 13.
    #[cfg(feature = "v5")]
    #[test]
    fn an_italic_row_moves_by_213_permille_of_its_height() {
        let mut rows = [0u8; 8];
        rows[0] = 1;
        let mut lit = Vec::new();
        glyph_dots(&rows, 0, 0, 8, i64::from(SLANT_PERMILLE), |x, y| {
            lit.push((x, y));
        });
        let left = |row: i64| lit.iter().filter(|(_, y)| *y == row).map(|(x, _)| *x).min();
        // The top row of bits covers the rows of dots 0 to 7, 64 to 57 dots
        // above the baseline at 64.
        assert_eq!(left(0), Some(13));
        assert_eq!(left(3), Some(12));
    }

    #[cfg(feature = "v5")]
    #[test]
    fn a_glyph_slants_about_its_cell_bottom() {
        let mut rows = [0u8; 8];
        rows[0] = 1;
        rows[7] = 1;
        let mut lit = Vec::new();
        glyph_dots(&rows, 10, 20, 2, 213, |x, y| lit.push((x, y)));
        // Row 0 is 16 and 15 dots above the baseline at 36: shifted by 3.
        // Row 7 is 2 and 1 dots above it: not shifted.
        assert_eq!(
            lit,
            [
                (13, 20),
                (14, 20),
                (13, 21),
                (14, 21),
                (10, 34),
                (11, 34),
                (10, 35),
                (11, 35)
            ]
        );
    }
}
