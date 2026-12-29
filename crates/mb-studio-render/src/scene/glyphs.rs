// SPDX-License-Identifier: AGPL-3.0-or-later
//! The outlines of a glyph run's glyphs (story E4-12), which every backend
//! fills, so that the dots, the RGBA raster, the PDF and the SVG draw the
//! same curves.

use read_fonts::model::Font;
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, OutlineGlyphs, PathSink};
use read_fonts::types::GlyphId;

use super::build::point;
use super::paint::sin_cos;
use super::types::{Glyph, GlyphRun, PathCommand, Point};

/// The glyph outlines of one face, read unhinted from its font file with
/// the font model of read-fonts 0.47, the read-fonts that the parley fork
/// lays text out with, as skrifa 0.50 draws an unhinted glyph. A backend
/// keeps one per face, by the SHA-256 that [`GlyphRun::font`] names, from
/// the face's bytes as the layout read them
/// ([`TextEngine::face_data`](crate::layout::TextEngine::face_data)).
pub struct GlyphOutlines {
    font: Font,
    units_per_em: f64,
}

impl std::fmt::Debug for GlyphOutlines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphOutlines")
            .field("units_per_em", &self.units_per_em)
            .finish_non_exhaustive()
    }
}

impl GlyphOutlines {
    /// The outlines of the face `sfnt`, a TrueType or OpenType face on its
    /// own, as [`TextEngine::face_data`](crate::layout::TextEngine::face_data)
    /// gives it: `None` when it is not one, or its em is 0 units.
    #[must_use]
    pub fn new(sfnt: &[u8]) -> Option<Self> {
        let font = Font::new(sfnt.to_vec(), 0)?;
        let units_per_em = f64::from(font.units_per_em());
        (units_per_em > 0.0).then_some(Self { font, units_per_em })
    }

    /// The right edge of the box the face's `head` table gives for every
    /// glyph, in ems: how far right of its origin any glyph of the face may
    /// reach. 1 for a face without a `head` table, or an empty box, as
    /// krilla takes the box then.
    #[must_use]
    pub fn right(&self) -> f64 {
        let bounds = self.font.metrics().bounds;
        if bounds.x_max > bounds.x_min {
            bounds.x_max.to_f64() / self.units_per_em
        } else {
            1.0
        }
    }

    /// The face's glyph for `character`, from its character map, if it has
    /// one.
    #[must_use]
    pub fn glyph_for(&self, character: char) -> Option<u32> {
        self.font
            .charmap()
            .map_unicode(character)
            .map(|glyph| glyph.to_u32())
    }

    /// The outline of the glyph `id` at the size `size`, the em in
    /// micrometres, its origin at (0, 0) on its baseline, x to the right and
    /// y down. Empty for a glyph without an outline, such as a space, or
    /// that the face cannot draw.
    #[must_use]
    pub fn glyph(&self, id: u32, size: f64) -> Vec<PathCommand> {
        let glyph = Glyph {
            id,
            x: 0.0,
            y: 0.0,
            cluster: 0,
            rotation: 0,
        };
        self.draw(&self.font.outline_glyphs(), &glyph, size, 0)
    }

    /// The outlines of every glyph of `run`, each at its origin, at the
    /// run's size, slanted by its [`slant`](GlyphRun::slant) about its
    /// baseline (each point moved right by its height above the baseline
    /// times the slant, as v5 slants, `v5/render.rs`, `slant`), then turned
    /// about its origin by its [`rotation`](Glyph::rotation), with the sine
    /// and cosine of the gradients, exact at each quarter turn (story
    /// E4-13): the path a backend fills, with the nonzero rule, in the run's
    /// colour. Each
    /// point is rounded to whole nanometres, as the scene's are; a glyph
    /// whose points would lie further from the page than
    /// [`MAX_COORDINATE`](super::MAX_COORDINATE) is left out.
    #[must_use]
    pub fn run(&self, run: &GlyphRun) -> Vec<PathCommand> {
        // The face's outline source, found once for the run: it borrows the
        // font, so it is not kept beside it.
        let outlines = self.font.outline_glyphs();
        let mut path = Vec::new();
        for glyph in &run.glyphs {
            path.extend(self.draw(&outlines, glyph, run.size, run.slant));
        }
        path
    }

    /// The outline of `glyph` in `outlines`, this face's, at `size`, at its
    /// origin, slanted by `slant` permille about its baseline and turned by
    /// its rotation.
    fn draw(
        &self,
        outlines: &OutlineGlyphs<'_>,
        glyph: &Glyph,
        size: f64,
        slant: u16,
    ) -> Vec<PathCommand> {
        let Some(outline) = outlines.get(GlyphId::new(glyph.id)) else {
            return Vec::new();
        };
        let mut sink = Sink {
            scale: size / self.units_per_em,
            x: glyph.x,
            y: glyph.y,
            slant: f64::from(slant) / 1000.0,
            turn: (glyph.rotation.rem_euclid(360_000) != 0).then(|| sin_cos(glyph.rotation)),
            commands: Vec::new(),
            out_of_range: false,
        };
        // In font units, scaled here in `f64`, so that every backend and
        // platform gets the same points.
        let drawn = outline.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut sink);
        if drawn.is_err() || sink.out_of_range {
            return Vec::new();
        }
        sink.commands
    }
}

/// Collects a glyph's outline, drawn in font units with y up, as scene
/// commands in micrometres with y down.
struct Sink {
    /// Micrometres per font unit.
    scale: f64,
    x: f64,
    y: f64,
    /// The slant, as a ratio.
    slant: f64,
    /// The sine and cosine of the glyph's rotation, unless it is 0.
    turn: Option<(f64, f64)>,
    commands: Vec<PathCommand>,
    out_of_range: bool,
}

impl Sink {
    fn point(&mut self, x: f32, y: f32) -> Point {
        let up = f64::from(y) * self.scale;
        let across = f64::from(x) * self.scale + up * self.slant;
        // Turned clockwise on the page, whose y runs down: along the
        // baseline by `across`, and up, square to it, by `up`.
        let (x, y) = match self.turn {
            None => (self.x + across, self.y - up),
            Some((sin, cos)) => (
                self.x + across * cos + up * sin,
                self.y + across * sin - up * cos,
            ),
        };
        point(x, y).unwrap_or_else(|| {
            self.out_of_range = true;
            Point { x: 0.0, y: 0.0 }
        })
    }
}

impl PathSink for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.commands.push(PathCommand::MoveTo(to));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.commands.push(PathCommand::LineTo(to));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let control = self.point(cx0, cy0);
        let to = self.point(x, y);
        self.commands.push(PathCommand::QuadTo(control, to));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let first = self.point(cx0, cy0);
        let second = self.point(cx1, cy1);
        let to = self.point(x, y);
        self.commands.push(PathCommand::CubicTo(first, second, to));
    }

    fn close(&mut self) {
        self.commands.push(PathCommand::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::GlyphOutlines;

    fn dejavu() -> Vec<u8> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/fixtures/layout/fonts/dejavu-sans-400.ttf"
        ))
        .unwrap()
    }

    /// `sfnt` with its `head` table's box from `x_min` to `x_max`.
    fn with_box(sfnt: &[u8], x_min: i16, x_max: i16) -> Vec<u8> {
        let tables = usize::from(u16::from_be_bytes([sfnt[4], sfnt[5]]));
        let record = (0..tables)
            .map(|table| 12 + 16 * table)
            .find(|&record| &sfnt[record..record + 4] == b"head")
            .unwrap();
        let at = usize::try_from(u32::from_be_bytes(
            sfnt[record + 8..record + 12].try_into().unwrap(),
        ))
        .unwrap();
        let mut patched = sfnt.to_vec();
        patched[at + 36..at + 38].copy_from_slice(&x_min.to_be_bytes());
        patched[at + 40..at + 42].copy_from_slice(&x_max.to_be_bytes());
        patched
    }

    /// A face reaches as far right as its `head` box: DejaVu Sans 3673
    /// units of its 2048 to the em; one whose box is empty, 1 em.
    #[test]
    fn a_face_reaches_as_far_right_as_its_box() {
        let sfnt = dejavu();
        assert_eq!(
            GlyphOutlines::new(&sfnt).unwrap().right(),
            3_673.0 / 2_048.0
        );
        assert_eq!(
            GlyphOutlines::new(&with_box(&sfnt, -2_090, 1_024))
                .unwrap()
                .right(),
            0.5
        );
        for (x_min, x_max) in [(0, 0), (512, 512), (1_024, 512)] {
            assert_eq!(
                GlyphOutlines::new(&with_box(&sfnt, x_min, x_max))
                    .unwrap()
                    .right(),
                1.0,
                "{x_min}..{x_max}"
            );
        }
    }
}
