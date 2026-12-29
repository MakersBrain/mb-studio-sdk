// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text in the bitmap face in the scene (story E4-11; see "Text in the
//! bitmap face" in the module documentation of [`scene`](super)): a text
//! frame whose every run is in `bitmap-8x8`, laid out on whole dots as v5
//! lays it out (`bitmap.rs`), as [`BitmapText`] items: the scene's dots, or
//! in a scene without a dpi those of decision 20's.

use super::code::{Placed, on_dots, placement};
use super::types::{BitmapCell, BitmapText, Colour, DotClip, DotRect, Item};
use crate::bitmap::frame::{Frame, FramePiece, lay_out_frame};
use crate::bitmap::{self, Align, Overflow};
use crate::model::Story;

/// A text frame as the bitmap face reads it: its content box, how it fits
/// its story and where it places the lines it keeps.
pub(super) struct TextFrame<'p> {
    /// The content box, its box less its inset on each side, in the
    /// document's micrometres.
    pub(super) content: &'p Placed,
    pub(super) overflow: Overflow,
    pub(super) vertical: Align,
}

/// The items of `story`, every run of which is in the bitmap face, in
/// `frame` on the dots of `dpi`: one [`BitmapText`] per colour, scale and
/// slant of what each line draws, in v5's order. `colours` holds each run's
/// colour, or for a story without runs its defaults'. `None` when a length
/// is past what the scene holds.
pub(super) fn text(
    story: &Story,
    frame: &TextFrame<'_>,
    dpi: u16,
    colours: &[Colour],
    alpha: u16,
) -> Option<Vec<Item>> {
    let content = placement(frame.content, dpi);
    let laid = lay_out_frame(
        story,
        Frame {
            width: content.width,
            height: content.height,
            overflow: frame.overflow,
            vertical: frame.vertical,
            dpi,
        },
    );
    let dot = on_dots(1, dpi)?;
    let clip = DotClip {
        x: content.x,
        y: content.y,
        width: content.width,
        height: frame.overflow.clips().then_some(content.height),
    };
    // v5 draws a text's runs in one pass per grey, the greys in the order
    // the runs first print in them (`v5/render/runs.rs`, `inks`), so where
    // two runs' dots meet, the later pass's grey is printed.
    let mut greys: Vec<u8> = Vec::new();
    for colour in colours {
        if !greys.contains(&grey(colour)) {
            greys.push(grey(colour));
        }
    }
    let mut texts: Vec<BitmapText> = Vec::new();
    for pass in greys {
        for line in &laid.lines[..laid.kept] {
            for piece in &line.pieces {
                let colour = colours.get(piece.run.unwrap_or(0))?;
                if grey(colour) != pass {
                    continue;
                }
                let (cells, rules) = drawn(piece, content.x, content.y + line.baseline);
                if cells.is_empty() && rules.is_empty() {
                    continue;
                }
                let scale = u32::try_from(piece.scale).ok()?;
                let slant = if piece.italic {
                    u16::try_from(bitmap::SLANT_PERMILLE).ok()?
                } else {
                    0
                };
                match texts.last_mut() {
                    Some(last)
                        if last.colour == *colour && last.scale == scale && last.slant == slant =>
                    {
                        last.cells.extend(cells);
                        last.rules.extend(rules);
                    }
                    _ => texts.push(BitmapText {
                        dot,
                        scale,
                        colour: colour.clone(),
                        slant,
                        cells,
                        rules,
                        clip: Some(clip),
                        alpha,
                    }),
                }
            }
        }
    }
    Some(texts.into_iter().map(Item::BitmapText).collect())
}

/// The cells of `piece` that light a dot, from `left` on `baseline`, the
/// cells standing on it, and its underline (`v5/render/runs.rs`, `draw`):
/// from its first cell's left edge across its advance, `scale` dots from the
/// baseline down.
fn drawn(piece: &FramePiece, left: i64, baseline: i64) -> (Vec<BitmapCell>, Vec<DotRect>) {
    let x = left.saturating_add(piece.x);
    let top = baseline.saturating_sub(bitmap::GLYPH.saturating_mul(piece.scale));
    let cells = (0_i64..)
        .zip(&piece.characters)
        .filter_map(|(at, (_, character))| {
            let rows = bitmap::glyph(*character)?;
            rows.iter().any(|bits| *bits != 0).then(|| BitmapCell {
                x: x.saturating_add(at.saturating_mul(piece.cell)),
                y: top,
                rows,
            })
        })
        .collect();
    let rules = if piece.underline {
        vec![DotRect {
            x,
            y: baseline,
            width: piece.advance(),
            height: piece.scale,
        }]
    } else {
        Vec::new()
    };
    (cells, rules)
}

/// The grey v5 prints a colour in: its Rec. 709 luma, rounded down
/// (`v5/resources.rs`, `rec709_luma`).
fn grey(colour: &Colour) -> u8 {
    let [r, g, b, _] = colour.rgba.map(u32::from);
    u8::try_from((2126 * r + 7152 * g + 722 * b) / 10_000).unwrap_or(u8::MAX)
}
