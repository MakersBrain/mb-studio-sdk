// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text in the bitmap face in the scene (story E4-11; see "Text in the
//! bitmap face" in the module documentation of [`scene`](super)): a text
//! frame whose every run is in `bitmap-8x8`, laid out on whole dots as v5
//! lays it out (`bitmap.rs`), as [`BitmapText`] items: the scene's dots, or
//! in a scene without a dpi those of decision 20's. [`Cells`] holds what
//! the cells of a frame that mixes the face with an outline face are drawn
//! on, the same way (story E4-51).

use super::SceneErrorCode;
use super::code::{Dots, Placed, on_dots, placement};
use super::types::{BitmapCell, BitmapText, Colour, DotClip, DotRect, Item};
use crate::bitmap::frame::{Frame, FramePiece, lay_out_frame};
use crate::bitmap::{self, Align, Overflow};
use crate::model::Story;

/// A text frame as the bitmap face reads it: its content box, how it fits
/// its story and where it places the lines it keeps.
pub(super) struct TextFrame<'p> {
    /// The frame's box, which clips its text (decision 22 of the E4
    /// stories), in the document's micrometres.
    pub(super) frame: &'p Placed,
    /// The content box, its box less its inset on each side, in the
    /// document's micrometres: the box its story is laid out in.
    pub(super) content: &'p Placed,
    pub(super) overflow: Overflow,
    pub(super) vertical: Align,
}

/// The page a text frame is drawn on, in the document's micrometres: v5
/// draws text on a canvas of the page in dots, refuses a glyph whose cell
/// has more dots than the canvas (`v5/render.rs`, `glyph_within_canvas`),
/// and draws nothing off it.
pub(super) struct Page {
    pub(super) width: u64,
    pub(super) height: u64,
    /// How far the artwork runs past the page on each side.
    pub(super) bleed: u64,
}

/// The items of `story`, every run of which is in the bitmap face, in
/// `frame` on `page`, on the dots of `dpi`: one [`BitmapText`] per colour,
/// scale and slant of what each line draws, in v5's order, holding the
/// cells that light a dot and can show on the page. `colours` holds each
/// run's colour, or for a story without runs its defaults'.
///
/// # Errors
///
/// [`SceneErrorCode::Limit`] for a glyph that lights a dot and whose cell
/// has more dots than the page, wherever it lies, as v5 refuses it
/// (`render.too_large`); [`SceneErrorCode::OutOfRange`] when a length is
/// past what the scene holds.
pub(super) fn text(
    story: &Story,
    frame: &TextFrame<'_>,
    page: &Page,
    dpi: u16,
    colours: &[Colour],
    alpha: u16,
) -> Result<Vec<Item>, SceneErrorCode> {
    let out_of_range = SceneErrorCode::OutOfRange;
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
    let dot = on_dots(1, dpi).ok_or(out_of_range)?;
    // v5's canvas: the page's width by its height in dots, each rounded as
    // v5 rounds them (`micrometres_to_dots`).
    let length = |micrometres: u64| {
        u128::try_from(bitmap::dots(
            i64::try_from(micrometres).unwrap_or(i64::MAX),
            dpi,
        ))
        .unwrap_or(0)
    };
    let canvas = length(page.width).saturating_mul(length(page.height));
    let shown = shown(page, dpi, &content, frame.content.turned);
    // The frame's box on dots, its inset included: the inset moves the
    // lines and clips nothing (decision 22).
    let edges = placement(frame.frame, dpi);
    let clip = DotClip {
        x: edges.x,
        y: edges.y,
        width: edges.width,
        height: frame.overflow.clips().then_some(edges.height),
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
                let colour = colours.get(piece.run.unwrap_or(0)).ok_or(out_of_range)?;
                if grey(colour) != pass {
                    continue;
                }
                let (cells, rules) = drawn(piece, content.x, content.y + line.baseline);
                let side = bitmap::GLYPH.saturating_mul(piece.scale);
                let square = u128::try_from(side).unwrap_or(0).saturating_pow(2);
                if !cells.is_empty() && square > canvas {
                    return Err(SceneErrorCode::Limit);
                }
                let scale = u32::try_from(piece.scale).map_err(|_| out_of_range)?;
                let slant = if piece.italic {
                    u16::try_from(bitmap::SLANT_PERMILLE).map_err(|_| out_of_range)?
                } else {
                    0
                };
                // A cell lights dots up to `side` dots right of it, and a
                // slanted one further by its top row's shift.
                let reach = side.saturating_add(side.saturating_mul(i64::from(slant)) / 1000);
                let cells: Vec<BitmapCell> = cells
                    .into_iter()
                    .filter(|cell| {
                        cell.x < shown.right
                            && cell.x.saturating_add(reach) > shown.left
                            && cell.y < shown.bottom
                            && cell.y.saturating_add(side) > shown.top
                    })
                    .collect();
                if cells.is_empty() && rules.is_empty() {
                    continue;
                }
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
    Ok(texts.into_iter().map(Item::BitmapText).collect())
}

/// What the cells of a text frame that mixes the bitmap face with an
/// outline face are drawn on (story E4-51), as [`text`] draws a frame all
/// in the face: its content box on dots, which its layout's cells count
/// from, the frame's box on dots, which clips them (decision 22), and the
/// page, which refuses a cell larger than itself and shows only some.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub(super) struct Cells {
    /// One dot, as each item holds it.
    dot: f64,
    /// The content box on dots.
    pub(super) content: Dots,
    clip: DotClip,
    canvas: u128,
    shown: Shown,
}

#[cfg(all(feature = "text-layout", mb_studio_forks))]
impl Cells {
    /// What `frame`, whose box clips its cells where `clips`, draws its
    /// cells on, on `page` at `dpi`.
    pub(super) fn new(
        frame: &Placed,
        content: &Placed,
        clips: bool,
        page: &Page,
        dpi: u16,
    ) -> Result<Self, SceneErrorCode> {
        let content_dots = placement(content, dpi);
        let length = |micrometres: u64| {
            u128::try_from(bitmap::dots(
                i64::try_from(micrometres).unwrap_or(i64::MAX),
                dpi,
            ))
            .unwrap_or(0)
        };
        let edges = placement(frame, dpi);
        Ok(Self {
            dot: on_dots(1, dpi).ok_or(SceneErrorCode::OutOfRange)?,
            shown: shown(page, dpi, &content_dots, content.turned),
            content: content_dots,
            clip: DotClip {
                x: edges.x,
                y: edges.y,
                width: edges.width,
                height: clips.then_some(edges.height),
            },
            canvas: length(page.width).saturating_mul(length(page.height)),
        })
    }

    /// The item that draws `cells`, which light a dot, and `rules`, at
    /// `scale` and `slant`, in `colour` at `alpha`: only the cells that can
    /// show on the page; `None` when nothing is left.
    ///
    /// # Errors
    ///
    /// [`SceneErrorCode::Limit`] when a cell has more dots than the page, as
    /// [`text`] refuses it.
    pub(super) fn item(
        &self,
        cells: Vec<BitmapCell>,
        rules: Vec<DotRect>,
        scale: u32,
        slant: u16,
        colour: Colour,
        alpha: u16,
    ) -> Result<Option<BitmapText>, SceneErrorCode> {
        let side = bitmap::GLYPH.saturating_mul(i64::from(scale));
        let square = u128::try_from(side).unwrap_or(0).saturating_pow(2);
        if !cells.is_empty() && square > self.canvas {
            return Err(SceneErrorCode::Limit);
        }
        let reach = side.saturating_add(side.saturating_mul(i64::from(slant)) / 1000);
        let shown = &self.shown;
        let cells: Vec<BitmapCell> = cells
            .into_iter()
            .filter(|cell| {
                cell.x < shown.right
                    && cell.x.saturating_add(reach) > shown.left
                    && cell.y < shown.bottom
                    && cell.y.saturating_add(side) > shown.top
            })
            .collect();
        if cells.is_empty() && rules.is_empty() {
            return Ok(None);
        }
        Ok(Some(BitmapText {
            dot: self.dot,
            scale,
            colour,
            slant,
            cells,
            rules,
            clip: Some(self.clip),
            alpha,
        }))
    }
}

/// The dots a page shows, from `left` and `top` to `right` and `bottom`, the
/// latter excluded.
struct Shown {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

/// The dots on which a cell of a frame whose content box is `content` can
/// show: the page's bleed box at `dpi`, rounded out to whole dots, as v5
/// draws nothing off its canvas; for a `turned` frame, every dot that its
/// turn about the centre of its box can bring onto that box, as the
/// backends turn the frame's group.
fn shown(page: &Page, dpi: u16, content: &Dots, turned: bool) -> Shown {
    let dpi = i128::from(dpi);
    let bleed = i128::from(page.bleed);
    let floor = |micrometres: i128| (micrometres * dpi).div_euclid(25_400);
    let ceil = |micrometres: i128| -(-micrometres * dpi).div_euclid(25_400);
    let (mut left, mut top) = (floor(-bleed), floor(-bleed));
    let mut right = ceil(i128::from(page.width) + bleed);
    let mut bottom = ceil(i128::from(page.height) + bleed);
    if turned {
        // Twice the centre, and the reach to the farthest corner, in half
        // dots, a dot more for the centre's rounding.
        let x = 2 * i128::from(content.x) + i128::from(content.width);
        let y = 2 * i128::from(content.y) + i128::from(content.height);
        let across = (x - 2 * left).abs().max((2 * right - x).abs());
        let down = (y - 2 * top).abs().max((2 * bottom - y).abs());
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let reach = ((across * across + down * down) as f64).sqrt() as i128 / 2 + 2;
        (left, right) = (x / 2 - reach, x / 2 + reach);
        (top, bottom) = (y / 2 - reach, y / 2 + reach);
    }
    let clamp =
        |value: i128| i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX });
    Shown {
        left: clamp(left),
        top: clamp(top),
        right: clamp(right),
        bottom: clamp(bottom),
    }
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
