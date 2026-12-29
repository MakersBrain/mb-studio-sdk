// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text with styled runs (document v5). Character settings (face, size, colour, italic,
//! underline, letter spacing) come from each run, falling back to the element; paragraph
//! settings (alignment, line height, overflow) come from the element. Lines wrap across run
//! boundaries, every run on a line shares one baseline, and a line is as tall as its largest
//! run. Elements without runs never come here, so their output is unchanged.
//!
//! The breakers, shrink-to-fit and the bitmap face's cells are the rules the text layout
//! shares (story E4-11, `bitmap.rs`); this module measures, places and paints.

use super::{
    Ink, RenderError, TextLayout, embedded_advance, glyph_within_canvas, horizontal,
    micrometres_to_dots, paint, paint_dot, sfnt_bytes, slant, underline_rule, vertical, within_i32,
};
use crate::bitmap::{self, Faces as _};
use crate::v5::document::{Document, FontStyle, TextRun};
use crate::v5::limits::ProcessingLimits;

/// What a text element contributes beyond its box: the defaults every run falls back to.
pub(super) struct Defaults<'a> {
    pub font_resource: Option<&'a String>,
    pub font_size: i64,
    pub color: Option<&'a String>,
    pub italic: bool,
    pub underline: bool,
    pub letter_spacing: i64,
}

/// The inks a text element's runs print in, each once, in order of first use. Drawing makes
/// one pass per ink so a rotated element can turn each colour onto the canvas separately.
pub(super) fn inks(defaults: &Defaults<'_>, runs: &[TextRun]) -> Vec<Ink> {
    let mut inks: Vec<Ink> = Vec::new();
    for run in runs {
        let ink = Ink::from_colour(run.color.as_ref().or(defaults.color));
        if !inks.contains(&ink) {
            inks.push(ink);
        }
    }
    inks
}

/// Draws the glyphs and underlines of the runs whose ink is `only` (all runs when `None`),
/// painted in `ink`: their own ink for printing, black for a mask or a layer to be rotated.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    canvas: &mut super::GrayRaster,
    layout: TextLayout,
    defaults: &Defaults<'_>,
    runs: &[TextRun],
    doc: &Document,
    limits: &ProcessingLimits,
    only: Option<Ink>,
    ink: Ink,
) -> Result<(), RenderError> {
    let fonts = Fonts::load(defaults, runs, doc, limits)?;
    let faces = fonts.faces()?;
    let styles = styles(defaults, runs, &fonts, &faces, doc.media.dpi);
    let laid = lay_out(layout, runs, &styles, &faces);
    let clip = Clip::of(layout);
    let mut top = i64::from(layout.y)
        + bitmap::offset(vertical(layout.vertical), i64::from(layout.h) - laid.height);
    for line in &laid.lines[..laid.kept] {
        let baseline = within_i32(top + line.baseline);
        let mut pen = within_i32(
            i64::from(layout.x)
                + bitmap::offset(
                    horizontal(layout.horizontal),
                    i64::from(layout.w) - line.width,
                ),
        );
        for piece in &line.pieces {
            let style = &laid.styles[piece.style];
            let advance = advance(&faces[style.face], style, &piece.text);
            if only.is_none_or(|only| only == style.ink) {
                let painted = TextLayout {
                    size: style.size,
                    spacing: style.spacing,
                    italic: style.italic,
                    ink,
                    ..layout
                };
                match &faces[style.face] {
                    Face::Embedded { shaper, raster } => {
                        draw_embedded(
                            canvas,
                            painted,
                            clip,
                            shaper,
                            raster,
                            &piece.text,
                            pen,
                            baseline,
                        )?;
                        if style.underline {
                            let units = i64::from(shaper.units_per_em().max(1));
                            let (position, thickness) = shaper
                                .underline_metrics()
                                .map_or((-units / 10, units / 20), |m| {
                                    (i64::from(m.position), i64::from(m.thickness))
                                });
                            let scale = |value: i64| {
                                super::round_ratio(
                                    i128::from(value) * i128::from(style.size),
                                    i128::from(units),
                                ) as i32
                            };
                            underline_rule(
                                canvas,
                                painted,
                                pen,
                                advance,
                                baseline - scale(position),
                                scale(thickness).max(1),
                            );
                        }
                    }
                    Face::Bitmap => {
                        draw_bitmap(canvas, painted, clip, &piece.text, pen, baseline)?;
                        if style.underline {
                            let scale = within_i32(bitmap::scale(i64::from(style.size)));
                            underline_rule(canvas, painted, pen, advance, baseline, scale);
                        }
                    }
                }
            }
            pen += advance;
        }
        top += line.pitch;
    }
    Ok(())
}

/// The height the runs need in a box of `width` dots, for auto-height text.
pub(super) fn height(
    layout: TextLayout,
    defaults: &Defaults<'_>,
    runs: &[TextRun],
    doc: &Document,
    limits: &ProcessingLimits,
) -> Result<i32, RenderError> {
    let fonts = Fonts::load(defaults, runs, doc, limits)?;
    let faces = fonts.faces()?;
    let styles = styles(defaults, runs, &fonts, &faces, doc.media.dpi);
    Ok(within_i32(lay_out(layout, runs, &styles, &faces).height))
}

/// The decoded font resources the runs use, in the order `Style::face` counts them (after the
/// built-in bitmap face at index 0).
struct Fonts {
    ids: Vec<String>,
    bytes: Vec<Vec<u8>>,
}
impl Fonts {
    fn load(
        defaults: &Defaults<'_>,
        runs: &[TextRun],
        doc: &Document,
        limits: &ProcessingLimits,
    ) -> Result<Self, RenderError> {
        let mut fonts = Self {
            ids: Vec::new(),
            bytes: Vec::new(),
        };
        let wanted = defaults.font_resource.into_iter().chain(
            runs.iter()
                .filter_map(|run| run.font_resource.as_ref()?.as_ref()),
        );
        for id in wanted {
            if fonts.ids.contains(id) {
                continue;
            }
            let resource = doc
                .resources
                .iter()
                .find(|resource| resource.id == *id)
                .ok_or_else(|| RenderError::Resource(id.clone()))?;
            let bytes = sfnt_bytes(
                resource
                    .decoded_bytes_with_limits(limits)
                    .map_err(|_| RenderError::Font(id.clone()))?,
                limits,
            )?;
            fonts.ids.push(id.clone());
            fonts.bytes.push(bytes);
        }
        Ok(fonts)
    }
    fn faces(&self) -> Result<Vec<Face<'_>>, RenderError> {
        let mut faces = vec![Face::Bitmap];
        for bytes in &self.bytes {
            faces.push(Face::Embedded {
                shaper: Box::new(
                    rustybuzz::Face::from_slice(bytes, 0)
                        .ok_or_else(|| RenderError::Font("cannot parse OpenType face".into()))?,
                ),
                raster: Box::new(
                    fontdue::Font::from_bytes(bytes.as_slice(), fontdue::FontSettings::default())
                        .map_err(|e| RenderError::Font(e.to_string()))?,
                ),
            });
        }
        Ok(faces)
    }
    /// Index into `faces()` for a resource id; 0, the bitmap face, when there is none.
    fn index(&self, id: Option<&String>) -> usize {
        id.and_then(|id| self.ids.iter().position(|known| known == id))
            .map_or(0, |at| at + 1)
    }
}

enum Face<'a> {
    Embedded {
        shaper: Box<rustybuzz::Face<'a>>,
        raster: Box<fontdue::Font>,
    },
    /// The built-in 8x8 face of elements without a font resource.
    Bitmap,
}
impl Face<'_> {
    /// Distance above and below the baseline at `size` dots.
    fn extent(&self, size: i32) -> (i32, i32) {
        match self {
            Self::Embedded { shaper, .. } => {
                let units = i64::from(shaper.units_per_em().max(1));
                let size = i64::from(size);
                (
                    (i64::from(shaper.ascender()) * size / units) as i32,
                    (-i64::from(shaper.descender()) * size / units) as i32,
                )
            }
            Self::Bitmap => {
                let (ascent, descent) = bitmap::BitmapFaces.extent(&bitmap::BitmapStyle {
                    size: i64::from(size),
                    spacing: 0,
                });
                (within_i32(ascent), within_i32(descent))
            }
        }
    }
    /// The em box a line of this face takes without a line height, as v4 stacked them.
    fn em(&self, size: i32) -> i32 {
        match self {
            Self::Embedded { .. } => size,
            Self::Bitmap => within_i32(bitmap::BitmapFaces.em(&bitmap::BitmapStyle {
                size: i64::from(size),
                spacing: 0,
            })),
        }
    }
}

/// A run's settings resolved against the element, in dots.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Style {
    face: usize,
    size: i32,
    ink: Ink,
    /// Slant the glyphs: italic was asked for and the face is upright.
    italic: bool,
    underline: bool,
    spacing: i32,
}
fn styles(
    defaults: &Defaults<'_>,
    runs: &[TextRun],
    fonts: &Fonts,
    faces: &[Face<'_>],
    dpi: u16,
) -> Vec<Style> {
    runs.iter()
        .map(|run| {
            // Absent: the element's face; null: the built-in one.
            let id = match &run.font_resource {
                None => defaults.font_resource,
                Some(id) => id.as_ref(),
            };
            let face = fonts.index(id);
            let italic = run
                .font_style
                .map_or(defaults.italic, |style| style == FontStyle::Italic);
            let upright = match &faces[face] {
                Face::Embedded { shaper, .. } => !shaper.is_italic(),
                Face::Bitmap => true,
            };
            Style {
                face,
                size: bitmap::text_size(run.font_size.unwrap_or(defaults.font_size), dpi) as i32,
                ink: Ink::from_colour(run.color.as_ref().or(defaults.color)),
                italic: italic && upright,
                underline: run.underline.unwrap_or(defaults.underline),
                spacing: micrometres_to_dots(
                    run.letter_spacing.unwrap_or(defaults.letter_spacing),
                    dpi,
                ) as i32,
            }
        })
        .collect()
}

fn advance(face: &Face<'_>, style: &Style, text: &str) -> i32 {
    match face {
        Face::Embedded { shaper, .. } => embedded_advance(shaper, text, style.size, style.spacing),
        Face::Bitmap => within_i32(bitmap::BitmapFaces.advance(
            &bitmap::BitmapStyle {
                size: i64::from(style.size),
                spacing: i64::from(style.spacing),
            },
            text,
        )),
    }
}

/// The element's faces, as the shared breakers measure them.
struct Measured<'f, 'a> {
    faces: &'f [Face<'a>],
}
impl bitmap::Faces for Measured<'_, '_> {
    type Style = Style;
    fn size(&self, style: &Style) -> i64 {
        i64::from(style.size)
    }
    fn resized(&self, style: &Style, size: i64) -> Style {
        Style {
            size: within_i32(size),
            ..*style
        }
    }
    fn advance(&self, style: &Style, text: &str) -> i64 {
        i64::from(advance(&self.faces[style.face], style, text))
    }
    fn extent(&self, style: &Style) -> (i64, i64) {
        let (ascent, descent) = self.faces[style.face].extent(style.size);
        (i64::from(ascent), i64::from(descent))
    }
    fn em(&self, style: &Style) -> i64 {
        i64::from(self.faces[style.face].em(style.size))
    }
}

/// The runs laid out in the box by the breakers the text layout shares ([`bitmap::lay_out`]).
fn lay_out(
    layout: TextLayout,
    runs: &[TextRun],
    styles: &[Style],
    faces: &[Face<'_>],
) -> bitmap::Laid<Style> {
    // Runs that resolve to the same style share one index, so they join and shape as one.
    let same: Vec<usize> = styles
        .iter()
        .map(|style| styles.iter().position(|other| other == style).unwrap_or(0))
        .collect();
    let paragraphs = bitmap::paragraphs(
        runs.iter().map(|run| run.text.as_str()).zip(same),
        layout.line_height_permille.map(i64::from),
    );
    bitmap::lay_out(layout.settings(), &paragraphs, styles, &Measured { faces })
}

/// The box glyphs are clipped to; auto-height text may run below it.
#[derive(Clone, Copy)]
struct Clip {
    x: i64,
    y: i64,
    right: i64,
    bottom: Option<i64>,
}
impl Clip {
    fn of(layout: TextLayout) -> Self {
        let (x, y) = (i64::from(layout.x), i64::from(layout.y));
        Self {
            x,
            y,
            right: x + i64::from(layout.w),
            bottom: layout
                .settings()
                .overflow
                .clips()
                .then_some(y + i64::from(layout.h)),
        }
    }
    fn contains(self, x: i64, y: i64) -> bool {
        x >= self.x && x < self.right && y >= self.y && self.bottom.is_none_or(|bottom| y < bottom)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_embedded(
    canvas: &mut super::GrayRaster,
    layout: TextLayout,
    clip: Clip,
    shaper: &rustybuzz::Face<'_>,
    raster: &fontdue::Font,
    text: &str,
    origin: i32,
    baseline: i32,
) -> Result<(), RenderError> {
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    let shaped = rustybuzz::shape(shaper, &[], buffer);
    let units = i128::from(shaper.units_per_em());
    let scale =
        |value: i64| super::round_ratio(i128::from(value) * i128::from(layout.size), units) as i32;
    let mut pen_units = 0i64;
    let mut pen_spacing = 0i32;
    for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let (metrics, bitmap) = super::glyph_coverage(
            layout.page_pixels,
            raster,
            info.glyph_id as u16,
            layout.size,
        )?;
        let gx =
            origin + pen_spacing + scale(pen_units + i64::from(position.x_offset)) + metrics.xmin;
        let gy =
            baseline - scale(i64::from(position.y_offset)) - metrics.height as i32 - metrics.ymin;
        for yy in 0..metrics.height {
            for xx in 0..metrics.width {
                let py = gy + yy as i32;
                let px = gx + xx as i32 + slant(layout.italic, baseline, py);
                let alpha = bitmap[yy * metrics.width + xx];
                if alpha > 0 && clip.contains(i64::from(px), i64::from(py)) {
                    paint(canvas, px, py, layout.ink, alpha)
                }
            }
        }
        pen_units += i64::from(position.x_advance);
        pen_spacing += layout.spacing;
    }
    Ok(())
}

/// Draws `text` in the bitmap face from `origin` on `baseline`, each character in its cell
/// ([`bitmap::glyph_dots`]).
fn draw_bitmap(
    canvas: &mut super::GrayRaster,
    layout: TextLayout,
    clip: Clip,
    text: &str,
    origin: i32,
    baseline: i32,
) -> Result<(), RenderError> {
    let scale = bitmap::scale(i64::from(layout.size));
    let cell = bitmap::cell(scale, i64::from(layout.spacing));
    let top = i64::from(baseline) - bitmap::GLYPH * scale;
    let slant = if layout.italic {
        i64::from(bitmap::SLANT_PERMILLE)
    } else {
        0
    };
    let mut x = i64::from(origin);
    for character in text.chars() {
        if let Some(glyph) = bitmap::glyph(character) {
            if glyph.iter().any(|bits| *bits != 0) {
                let side = u64::try_from(bitmap::GLYPH * scale).unwrap_or(0);
                glyph_within_canvas(layout.page_pixels, side, side)?;
            }
            bitmap::glyph_dots(&glyph, x, top, scale, slant, |px, py| {
                if clip.contains(px, py) {
                    paint_dot(canvas, px, py, layout.ink)
                }
            });
        }
        x += cell;
    }
    Ok(())
}
