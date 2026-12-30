// SPDX-License-Identifier: AGPL-3.0-or-later
//! A scene's items drawn on a PDF page.

use krilla::geom::{Path, PathBuilder, Rect as PdfRect, Size, Transform as PdfTransform};
use krilla::mask::{Mask, MaskType};
use krilla::num::NormalizedF32;
use krilla::paint::{
    Fill, FillRule as PdfFillRule, LineCap, LineJoin, Stroke as PdfStroke, StrokeDash,
};
use krilla::surface::Surface;

use crate::backend::geometry::{Area, bands, bitmap_pitch, commands_area};
use crate::scene::{
    BitmapText, Cap, Clip, Colour, DotRect, FillRule, Group, Image, Item, Join, PageScene, Paint,
    PathCommand, Rect, Shape, Stroke, Transform, sin_cos,
};

use super::POINTS_PER_MICROMETRE;
use super::paint::{Layer, layers, solid};
use super::resources::Resources;

/// Draws `scene` on the page `surface` draws, whose size is the scene's
/// bleed box in points.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn page(surface: &mut Surface<'_>, scene: &PageScene, resources: &Resources) {
    let scale = POINTS_PER_MICROMETRE as f32;
    let shift = (scene.bleed * POINTS_PER_MICROMETRE) as f32;
    surface.push_transform(&PdfTransform::from_row(
        scale, 0.0, 0.0, scale, shift, shift,
    ));
    if let Some(background) = &scene.background {
        let bleed = scene.bleed_box();
        if let Some(path) = rect_path(bleed) {
            fill(
                surface,
                &path,
                PdfFillRule::NonZero,
                background,
                Some(area(bleed)),
            );
        }
    }
    for item in &scene.items {
        // Each element's group composited once at its alpha, which every
        // one of its items carries.
        let Some(alpha) = first_alpha(item) else {
            continue;
        };
        if alpha == 0 {
            continue;
        }
        let composited = alpha < 1000;
        if composited {
            surface.push_opacity(permille(alpha));
        }
        draw(surface, item, resources);
        if composited {
            surface.pop();
        }
    }
    surface.pop();
}

/// An alpha in permille, from 0 to 1.
fn permille(alpha: u16) -> NormalizedF32 {
    NormalizedF32::new(f32::from(alpha.min(1000)) / 1000.0).unwrap_or(NormalizedF32::ONE)
}

/// The alpha of the first item of `item` that draws, its element's; none
/// for a group that holds none.
fn first_alpha(item: &Item) -> Option<u16> {
    match item {
        Item::Shape(shape) => Some(shape.alpha),
        Item::Image(image) => Some(image.alpha),
        Item::GlyphRun(run) => Some(run.alpha),
        Item::BitmapText(text) => Some(text.alpha),
        Item::Group(group) => group.items.iter().find_map(first_alpha),
    }
}

/// Draws one item, opaque: its element's alpha is its group's.
fn draw(surface: &mut Surface<'_>, item: &Item, resources: &Resources) {
    match item {
        Item::Shape(shape) => draw_shape(surface, shape),
        Item::Image(image) => draw_image(surface, image, resources),
        Item::GlyphRun(run) => draw_glyphs(surface, run, resources),
        Item::BitmapText(text) => draw_bitmap(surface, text),
        Item::Group(group) => draw_group(surface, group, resources),
    }
}

/// Pops `count` of what was pushed.
fn pop(surface: &mut Surface<'_>, count: usize) {
    for _ in 0..count {
        surface.pop();
    }
}

/// A group: its transform, then its clip, then a placed SVG's own opacity,
/// then its items.
fn draw_group(surface: &mut Surface<'_>, group: &Group, resources: &Resources) {
    let mut pushed = 0;
    if let Some(transform) = &group.transform {
        surface.push_transform(&pdf_transform(transform));
        pushed += 1;
    }
    if let Some(clip) = &group.clip {
        match push_clip(surface, clip) {
            Some(count) => pushed += count,
            None => {
                // The clip keeps nothing.
                pop(surface, pushed);
                return;
            }
        }
    }
    match group.opacity {
        Some(0) => {
            pop(surface, pushed);
            return;
        }
        Some(opacity) if opacity < 1000 => {
            surface.push_opacity(permille(opacity));
            pushed += 1;
        }
        _ => {}
    }
    for item in &group.items {
        draw(surface, item, resources);
    }
    pop(surface, pushed);
}

/// krilla's transform of the scene's: `x' = sx x + kx y + tx`,
/// `y' = ky x + sy y + ty`.
#[allow(clippy::cast_possible_truncation)]
fn pdf_transform(transform: &Transform) -> PdfTransform {
    match *transform {
        Transform::Rotate {
            millidegrees,
            centre,
        } => {
            // Clockwise on the page, y down: x' = cos x - sin y, y' = sin x
            // + cos y, about the centre.
            let (sin, cos) = sin_cos(millidegrees);
            PdfTransform::from_row(
                cos as f32,
                sin as f32,
                -sin as f32,
                cos as f32,
                (centre.x - cos * centre.x + sin * centre.y) as f32,
                (centre.y - sin * centre.x - cos * centre.y) as f32,
            )
        }
        Transform::Matrix { a, b, c, d, e, f } => {
            PdfTransform::from_row(a as f32, b as f32, c as f32, d as f32, e as f32, f as f32)
        }
    }
}

/// krilla's fill rule.
fn pdf_rule(rule: FillRule) -> PdfFillRule {
    match rule {
        FillRule::Nonzero => PdfFillRule::NonZero,
        FillRule::Evenodd => PdfFillRule::EvenOdd,
    }
}

/// Clips to `clip`, and how many pushes that took; `None`, with nothing
/// pushed, when the clip keeps nothing.
fn push_clip(surface: &mut Surface<'_>, clip: &Clip) -> Option<usize> {
    match clip {
        Clip::Rect(rect) => {
            surface.push_clip_path(&rect_path(*rect)?, &PdfFillRule::NonZero);
            Some(1)
        }
        Clip::Path {
            commands,
            fill_rule,
        } => {
            surface.push_clip_path(&path(commands)?, &pdf_rule(*fill_rule));
            Some(1)
        }
        Clip::Intersection { clips } => push_clips(surface, clips),
        Clip::Union { clips } => match clips.as_slice() {
            [] => None,
            [only] => push_clip(surface, only),
            _ => {
                // What any of them keeps: a soft mask, opaque where one of
                // them is filled.
                let mut builder = surface.stream_builder();
                let mut mask = builder.surface();
                let mut kept = false;
                for each in clips {
                    kept |= fill_clip(&mut mask, each);
                }
                mask.finish();
                let stream = builder.finish();
                if !kept {
                    return None;
                }
                surface.push_mask(Mask::new(stream, MaskType::Alpha));
                Some(1)
            }
        },
    }
}

/// Clips to every one of `clips`, and how many pushes that took; `None`,
/// with nothing pushed, when one of them keeps nothing.
fn push_clips(surface: &mut Surface<'_>, clips: &[Clip]) -> Option<usize> {
    let mut pushed = 0;
    for clip in clips {
        match push_clip(surface, clip) {
            Some(count) => pushed += count,
            None => {
                pop(surface, pushed);
                return None;
            }
        }
    }
    Some(pushed)
}

/// Fills what `clip` keeps, opaque, for a mask; whether it keeps anything.
fn fill_clip(surface: &mut Surface<'_>, clip: &Clip) -> bool {
    let fill_with = |surface: &mut Surface<'_>, path: Option<Path>, rule: PdfFillRule| {
        let Some(path) = path else {
            return false;
        };
        surface.set_fill(Some(Fill {
            rule,
            ..Fill::default()
        }));
        surface.set_stroke(None);
        surface.draw_path(&path);
        true
    };
    match clip {
        Clip::Rect(rect) => fill_with(surface, rect_path(*rect), PdfFillRule::NonZero),
        Clip::Path {
            commands,
            fill_rule,
        } => fill_with(surface, path(commands), pdf_rule(*fill_rule)),
        Clip::Union { clips } => clips
            .iter()
            .fold(false, |kept, each| fill_clip(surface, each) | kept),
        Clip::Intersection { clips } => match clips.split_last() {
            // An intersection of nothing keeps everything: as far as the
            // scene's coordinates reach.
            None => {
                let reach = crate::scene::MAX_COORDINATE;
                let everything = Rect {
                    x: -reach,
                    y: -reach,
                    width: 2.0 * reach,
                    height: 2.0 * reach,
                };
                fill_with(surface, rect_path(everything), PdfFillRule::NonZero)
            }
            Some((last, rest)) => {
                let Some(pushed) = push_clips(surface, rest) else {
                    return false;
                };
                let kept = fill_clip(surface, last);
                pop(surface, pushed);
                kept
            }
        },
    }
}

/// The path of the scene's commands; none for a path that draws nothing.
#[allow(clippy::cast_possible_truncation)]
pub(super) fn path(commands: &[PathCommand]) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for command in commands {
        match *command {
            PathCommand::MoveTo(to) => builder.move_to(to.x as f32, to.y as f32),
            PathCommand::LineTo(to) => builder.line_to(to.x as f32, to.y as f32),
            PathCommand::QuadTo(control, to) => {
                builder.quad_to(control.x as f32, control.y as f32, to.x as f32, to.y as f32);
            }
            PathCommand::CubicTo(first, second, to) => builder.cubic_to(
                first.x as f32,
                first.y as f32,
                second.x as f32,
                second.y as f32,
                to.x as f32,
                to.y as f32,
            ),
            PathCommand::Close => builder.close(),
        }
    }
    builder.finish()
}

/// A rectangle as a path; none for one without area.
#[allow(clippy::cast_possible_truncation)]
fn rect_path(rect: Rect) -> Option<Path> {
    let rect = PdfRect::from_xywh(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    )?;
    let mut builder = PathBuilder::new();
    builder.push_rect(rect);
    builder.finish()
}

/// The box of a rectangle.
fn area(rect: Rect) -> Area {
    Area {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.width,
        bottom: rect.y + rect.height,
    }
}

/// The box an outline of `stroke` along a path within `area` can paint:
/// the area grown on every side by the stroke's width times its miter
/// limit, which no join or cap passes.
fn stroke_area(area: Area, stroke: &Stroke) -> Area {
    let reach = stroke.width * stroke.miter_limit.max(1.0);
    Area {
        left: area.left - reach,
        top: area.top - reach,
        right: area.right + reach,
        bottom: area.bottom + reach,
    }
}

/// Fills `path` with each layer of `paint`.
fn fill(
    surface: &mut Surface<'_>,
    path: &Path,
    rule: PdfFillRule,
    paint: &Paint,
    area: Option<Area>,
) {
    for Layer { paint, opacity } in layers(surface, paint, area) {
        surface.set_fill(Some(Fill {
            paint,
            opacity,
            rule,
        }));
        surface.set_stroke(None);
        surface.draw_path(path);
    }
}

/// Fills `path` in `colour`.
fn fill_colour(surface: &mut Surface<'_>, path: &Path, colour: &Colour) {
    if let Some(Layer { paint, opacity }) = solid(colour) {
        surface.set_fill(Some(Fill {
            paint,
            opacity,
            rule: PdfFillRule::NonZero,
        }));
        surface.set_stroke(None);
        surface.draw_path(path);
    }
}

/// A shape: its outline filled, then stroked.
#[allow(clippy::cast_possible_truncation)]
fn draw_shape(surface: &mut Surface<'_>, shape: &Shape) {
    let commands = shape.outline();
    let Some(outline) = path(&commands) else {
        return;
    };
    let covered = commands_area(&commands);
    if let Some(paint) = &shape.fill {
        fill(
            surface,
            &outline,
            pdf_rule(shape.fill_rule()),
            paint,
            covered,
        );
    }
    let Some(stroke) = &shape.stroke else {
        return;
    };
    let grown = covered.map(|area| stroke_area(area, stroke));
    for Layer { paint, opacity } in layers(surface, &stroke.paint, grown) {
        surface.set_fill(None);
        surface.set_stroke(Some(PdfStroke {
            paint,
            width: stroke.width as f32,
            miter_limit: stroke.miter_limit.max(1.0) as f32,
            line_cap: match stroke.cap {
                Cap::Butt => LineCap::Butt,
                Cap::Round => LineCap::Round,
                Cap::Square => LineCap::Square,
            },
            line_join: match stroke.join {
                Join::Miter => LineJoin::Miter,
                Join::Round => LineJoin::Round,
                Join::Bevel => LineJoin::Bevel,
            },
            opacity,
            dash: dash(stroke),
        }));
        surface.draw_path(&outline);
    }
}

/// An outline's dashes; none for a solid outline, or for dashes that add up
/// to no length or are not all lengths, which SVG draws solid.
#[allow(clippy::cast_possible_truncation)]
fn dash(stroke: &Stroke) -> Option<StrokeDash> {
    let lengths = &stroke.dash;
    let valid = lengths
        .iter()
        .all(|length| length.is_finite() && *length >= 0.0);
    if lengths.is_empty() || !valid || lengths.iter().sum::<f64>() <= 0.0 {
        return None;
    }
    Some(StrokeDash {
        array: lengths.iter().map(|length| *length as f32).collect(),
        offset: stroke.dash_offset as f32,
    })
}

/// An image: the whole image where its crop places it, clipped to the
/// crop's target within the element's box.
#[allow(clippy::cast_possible_truncation)]
fn draw_image(surface: &mut Surface<'_>, image: &Image, resources: &Resources) {
    let Some(pdf_image) = resources.image(&image.resource) else {
        return;
    };
    let (source, target) = (image.source, image.target);
    if source.width <= 0.0 || source.height <= 0.0 {
        return;
    }
    let scale_x = target.width / source.width;
    let scale_y = target.height / source.height;
    let width = f64::from(image.pixels.width) * scale_x;
    let height = f64::from(image.pixels.height) * scale_y;
    let (x, y) = (target.x - source.x * scale_x, target.y - source.y * scale_y);
    let Some(size) = Size::from_wh(width as f32, height as f32) else {
        return;
    };
    let bounds = image.bounds;
    let left = target.x.max(bounds.x);
    let top = target.y.max(bounds.y);
    let right = (target.x + target.width).min(bounds.x + bounds.width);
    let bottom = (target.y + target.height).min(bounds.y + bounds.height);
    if right <= left || bottom <= top {
        return;
    }
    // The whole image inside the box: nothing to clip.
    let whole = x >= left && y >= top && x + width <= right && y + height <= bottom;
    let mut pushed = 0;
    if !whole {
        let clip = Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        };
        let Some(clip) = rect_path(clip) else {
            return;
        };
        surface.push_clip_path(&clip, &PdfFillRule::NonZero);
        pushed += 1;
    }
    surface.push_transform(&PdfTransform::from_translate(x as f32, y as f32));
    surface.draw_image(pdf_image.clone(), size);
    pop(surface, pushed + 1);
}

/// How far inside its dots the outline of bitmap text is drawn, in dots.
///
/// A renderer that does not anti-alias fills every pixel a path touches,
/// as poppler does, and so a pixel more than an edge that lies on a pixel's
/// boundary covers. At the dpi the text was laid out at, the outline drawn
/// this far inside lights the dots the text lights (decision 19 of the E4
/// stories). It is far more than the error of an `f32` coordinate on a page
/// a metre long at 600 dpi, and far less than any pixel a renderer that
/// anti-aliases draws it in.
///
/// The geometry is chosen for poppler, which decision 19's criterion
/// renders with: MuPDF's rasteriser without anti-aliasing, at the exact
/// dpi, loses dots with the inset (652 of `label-thermal`'s 1,316), where
/// an inset of 0 makes poppler gain them.
const BITMAP_INSET: f64 = 1.0 / 128.0;

/// Bitmap text: the dots it lights, filled in its colour as one path of
/// the rectangles of [`bitmap_outline`].
#[allow(clippy::cast_possible_truncation)]
fn draw_bitmap(surface: &mut Surface<'_>, text: &BitmapText) {
    let mut builder = PathBuilder::new();
    for [left, top, right, bottom] in bitmap_outline(&text.rectangles(), bitmap_pitch(text.dot)) {
        if let Some(rect) = PdfRect::from_ltrb(left as f32, top as f32, right as f32, bottom as f32)
        {
            builder.push_rect(rect);
        }
    }
    if let Some(path) = builder.finish() {
        fill_colour(surface, &path, &text.colour);
    }
}

/// The union of the dots `rectangles` light, on a grid of `pitch`
/// micrometres, as rectangles, each its left, top, right and bottom edge
/// in micrometres: by rows of dots, each run of lit dots of a band of rows
/// that light the same runs, drawn [`BITMAP_INSET`] inside, and between
/// two bands that touch, a bridge where both light the same dots, so that
/// no seam shows between rows. The rectangles fill the dots, each edge of
/// their union the inset inside the dots' edge, and nothing else.
#[allow(clippy::cast_precision_loss)]
fn bitmap_outline(rectangles: &[DotRect], pitch: f64) -> Vec<[f64; 4]> {
    let inset = BITMAP_INSET * pitch;
    let bands = bands(rectangles);
    let mut outline = Vec::new();
    let mut push = |left: i64, top: f64, right: i64, bottom: f64| {
        outline.push([
            left as f64 * pitch + inset,
            top,
            right as f64 * pitch - inset,
            bottom,
        ]);
    };
    for (index, band) in bands.iter().enumerate() {
        let top = band.top as f64 * pitch + inset;
        let bottom = band.bottom as f64 * pitch - inset;
        for &(left, right) in &band.runs {
            push(left, top, right, bottom);
        }
        let Some(next) = bands.get(index + 1).filter(|next| next.top == band.bottom) else {
            continue;
        };
        let (mut above, mut below) = (band.runs.iter().peekable(), next.runs.iter().peekable());
        while let (Some(&&(a_left, a_right)), Some(&&(b_left, b_right))) =
            (above.peek(), below.peek())
        {
            let (left, right) = (a_left.max(b_left), a_right.min(b_right));
            if left < right {
                push(left, bottom, right, bottom + 2.0 * inset);
            }
            if a_right <= b_right {
                above.next();
            } else {
                below.next();
            }
        }
    }
    outline
}

/// A glyph run: text in its face, or its glyphs' outlines filled in its
/// colour where the face is drawn as outlines.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn draw_glyphs(surface: &mut Surface<'_>, run: &crate::scene::GlyphRun, resources: &Resources) {
    use super::resources::Face;
    match resources.face(&run.font) {
        Some(Face::Text(face)) => text::draw(surface, run, face),
        Some(Face::Outlines(outlines)) => {
            if let Some(path) = path(&outlines.run(run)) {
                fill_colour(surface, &path, &run.colour);
            }
        }
        None => {}
    }
}

/// A build without the text layout reads no face, so it never begins a page
/// with a glyph run ([`Resources::read`]).
#[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
fn draw_glyphs(_: &mut Surface<'_>, _: &crate::scene::GlyphRun, _: &Resources) {}

/// Glyph runs as text in their fonts (story E4-24).
#[cfg(all(feature = "text-layout", mb_studio_forks))]
mod text {
    use std::ops::Range;

    use krilla::geom::{Point as PdfPoint, Transform as PdfTransform};
    use krilla::paint::{Fill, FillRule as PdfFillRule};
    use krilla::surface::Surface;
    use krilla::text::GlyphId;

    use crate::scene::{Glyph, GlyphRun, sin_cos};

    use super::super::paint::{Layer, solid};
    use super::super::resources::{TextFace, shown_glyph};

    /// How far, in micrometres, a glyph may lie off the baseline of the
    /// first glyph of its group and still be drawn in its text object: a
    /// nanometre, the scene's rounding, so that only glyphs the layout put
    /// on one baseline share one.
    const SAME_BASELINE: f64 = 0.001;

    /// The soft hyphen, which marks where a word may break (ISO 32000-1
    /// 14.8.2.2.3 marks a hyphen a break adds with it).
    const SOFT_HYPHEN: char = '\u{ad}';

    /// One glyph as krilla shows it: its id, its text, its place along its
    /// group's baseline, and how far it moves the pen, in ems of the run's
    /// size.
    #[derive(Debug, PartialEq)]
    struct Shown {
        id: GlyphId,
        text: Range<usize>,
        /// Its origin's distance from its group's origin along the
        /// baseline, in ems.
        x: f32,
        /// How far it moves the pen, in ems: 0 but for a group's last glyph.
        advance: f32,
    }

    impl krilla::text::Glyph for Shown {
        fn glyph_id(&self) -> GlyphId {
            self.id
        }

        fn text_range(&self) -> Range<usize> {
            self.text.clone()
        }

        // Every glyph is placed by its offset from its group's origin, so
        // none moves the pen: krilla positions each from the one before it
        // by the difference of their offsets less the font's advance, and
        // no error adds up along a line. Only a group's last glyph moves
        // it, past the farthest the face's glyphs reach ([`placed`]),
        // which shows nothing more, as krilla writes no move after the last
        // glyph.
        fn x_advance(&self, size: f32) -> f32 {
            self.advance * size
        }

        fn x_offset(&self, size: f32) -> f32 {
            self.x * size
        }

        fn y_offset(&self, _size: f32) -> f32 {
            0.0
        }

        fn y_advance(&self, _size: f32) -> f32 {
            0.0
        }

        fn location(&self) -> Option<krilla::surface::Location> {
            None
        }
    }

    /// The text krilla is given for `run`, and the range of it each glyph
    /// carries, in the run's `ToUnicode` and `/ActualText`.
    ///
    /// A glyph's text runs from its cluster to the next greater cluster of
    /// the run, else to the end of its text, as [`Glyph::cluster`] says,
    /// less what it ends with that draws nothing: white space, control
    /// characters such as a tab, which the scene draws no glyph for, and a
    /// soft hyphen where no line breaks. Each glyph keeps its first
    /// character. krilla maps a glyph in the font's `ToUnicode` to the first
    /// text it meets the glyph with, and writes a later glyph with other
    /// text as `/ActualText`, which not every reader reads: an "e" that
    /// carried the tab after it would make every later "e" so.
    ///
    /// A soft hyphen where a line breaks draws a hyphen and carries its own
    /// character, U+00AD, unless it draws `hyphen`, the face's glyph for
    /// U+002D, which a face without U+2010 draws (story E4-09): that glyph
    /// carries "-", so that the text's own hyphens, which draw it too, keep
    /// theirs. The "-" is added after the run's text. A cluster that is not
    /// the start of a character, which the scene never writes, has no text.
    fn texts(run: &GlyphRun, hyphen: Option<u32>) -> (String, Vec<Range<usize>>) {
        let mut clusters: Vec<usize> = run
            .glyphs
            .iter()
            .filter_map(|glyph| usize::try_from(glyph.cluster).ok())
            .collect();
        clusters.sort_unstable();
        clusters.dedup();
        let mut text = run.text.clone();
        let mut minus: Option<Range<usize>> = None;
        let ranges = run
            .glyphs
            .iter()
            .map(|glyph| {
                let Ok(start) = usize::try_from(glyph.cluster) else {
                    return 0..0;
                };
                let next = clusters.partition_point(|&cluster| cluster <= start);
                let end = clusters.get(next).copied().unwrap_or(run.text.len());
                let Some(carried) = run.text.get(start..end) else {
                    return 0..0;
                };
                let mut characters = carried.chars();
                let first = characters.next().map_or(0, char::len_utf8);
                if first > 0 && characters.as_str().is_empty() && carried.starts_with(SOFT_HYPHEN) {
                    if hyphen == Some(glyph.id) {
                        return minus
                            .get_or_insert_with(|| {
                                let at = text.len();
                                text.push('-');
                                at..text.len()
                            })
                            .clone();
                    }
                    return start..end;
                }
                let kept = carried[first..].trim_end_matches(|character: char| {
                    character.is_whitespace() || character.is_control() || character == SOFT_HYPHEN
                });
                start..start + first + kept.len()
            })
            .collect();
        (text, ranges)
    }

    /// Glyphs drawn in one text object: consecutive glyphs of the run that
    /// turn alike and lie on the baseline of the first.
    struct Group {
        /// The run's glyphs `range` holds.
        range: Range<usize>,
        /// The first glyph's origin.
        origin: (f64, f64),
        /// The turn, in millidegrees clockwise.
        rotation: i64,
    }

    /// Where `glyph` lies in the frame of a group whose origin is `origin`
    /// and whose baseline turns by the sine and cosine `turn`: along the
    /// baseline and below it, in micrometres.
    fn local(glyph: &Glyph, origin: (f64, f64), (sin, cos): (f64, f64)) -> (f64, f64) {
        let (dx, dy) = (glyph.x - origin.0, glyph.y - origin.1);
        (dx * cos + dy * sin, dy * cos - dx * sin)
    }

    /// The groups of `run`'s glyphs, in order.
    fn groups(run: &GlyphRun) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        for (index, glyph) in run.glyphs.iter().enumerate() {
            if let Some(group) = groups.last_mut() {
                let (_, below) = local(glyph, group.origin, sin_cos(group.rotation));
                if group.rotation == glyph.rotation && below.abs() <= SAME_BASELINE {
                    group.range.end = index + 1;
                    continue;
                }
            }
            groups.push(Group {
                range: index..index + 1,
                origin: (glyph.x, glyph.y),
                rotation: glyph.rotation,
            });
        }
        groups
    }

    /// The origin of `group`'s text object and its glyphs as krilla shows
    /// them, each with its text from `texts`. The origin is that of the
    /// glyph furthest back along the baseline, so that every glyph lies at
    /// or after it.
    ///
    /// krilla takes the box of a text object, to which a transparency group
    /// or a soft mask clips what it draws, from the face's box at the
    /// object's origin and the pen after each glyph (`get_glyphs_bbox`), as
    /// though each glyph ended where the next begins. So the last glyph
    /// moves the pen past the glyph furthest along by `right`, how far right
    /// of its origin any glyph of the face reaches, in ems: the box then
    /// holds every glyph whole, however far it reaches past its advance.
    /// A glyph at or past `count`, the face's glyphs, is shown as glyph 0
    /// ([`shown_glyph`]).
    #[allow(clippy::cast_possible_truncation)]
    fn placed(
        run: &GlyphRun,
        group: &Group,
        texts: &[Range<usize>],
        right: f64,
        count: u32,
    ) -> ((f64, f64), Vec<Shown>) {
        let turn = sin_cos(group.rotation);
        let along: Vec<f64> = run.glyphs[group.range.clone()]
            .iter()
            .map(|glyph| local(glyph, group.origin, turn).0)
            .collect();
        let back = along.iter().copied().fold(f64::INFINITY, f64::min);
        let front = along.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let (sin, cos) = turn;
        let origin = (group.origin.0 + back * cos, group.origin.1 + back * sin);
        let last = along.len().saturating_sub(1);
        let shown = group
            .range
            .clone()
            .zip(&along)
            .enumerate()
            .map(|(place, (index, &at))| Shown {
                id: GlyphId::new(shown_glyph(run.glyphs[index].id, count)),
                text: texts[index].clone(),
                x: ((at - back) / run.size) as f32,
                advance: if place == last {
                    ((front - at) / run.size + right) as f32
                } else {
                    0.0
                },
            })
            .collect();
        (origin, shown)
    }

    /// The transform of a text object whose origin is `origin` and whose
    /// baseline turns by `rotation` millidegrees: its origin, its turn, then
    /// the run's slant about its baseline, each point moved right by its
    /// height above the baseline times the slant, as
    /// [`GlyphOutlines::run`](crate::scene::GlyphOutlines::run) slants and
    /// turns a glyph's outline.
    #[allow(clippy::cast_possible_truncation)]
    fn transform(origin: (f64, f64), rotation: i64, slant: f64) -> PdfTransform {
        let (sin, cos) = sin_cos(rotation);
        // Turned: x' = cos u - sin v, y' = sin u + cos v; slanted first:
        // u' = u - slant v, the frame's y running down.
        PdfTransform::from_row(
            cos as f32,
            sin as f32,
            (-slant * cos - sin) as f32,
            (cos - slant * sin) as f32,
            origin.0 as f32,
            origin.1 as f32,
        )
    }

    /// Draws `run` as text in `face`, filled in its colour. A run whose size
    /// is not a positive number places no glyph and draws nothing.
    #[allow(clippy::cast_possible_truncation)]
    pub(super) fn draw(surface: &mut Surface<'_>, run: &GlyphRun, face: &TextFace) {
        let Some(Layer { paint, opacity }) = solid(&run.colour) else {
            return;
        };
        if !(run.size > 0.0 && run.size.is_finite()) {
            return;
        }
        let (text, texts) = texts(run, face.hyphen);
        let slant = f64::from(run.slant) / 1000.0;
        surface.set_fill(Some(Fill {
            paint,
            opacity,
            rule: PdfFillRule::NonZero,
        }));
        surface.set_stroke(None);
        for group in groups(run) {
            let (origin, shown) = placed(run, &group, &texts, face.right, face.glyphs);
            surface.push_transform(&transform(origin, group.rotation, slant));
            surface.draw_glyphs(
                PdfPoint::from_xy(0.0, 0.0),
                &shown,
                face.font.clone(),
                &text,
                run.size as f32,
                false,
            );
            surface.pop();
        }
    }

    #[cfg(test)]
    mod tests {
        use std::ops::Range;

        use krilla::text::GlyphId;

        use krilla::text::Glyph as _;

        use super::{draw, groups, placed, texts, transform};
        use crate::backend::pdf::resources::{TextFace, glyph_count};
        use crate::scene::{Colour, Glyph, GlyphOutlines, GlyphRun};

        fn run(text: &str, glyphs: &[(u32, f64, f64, u32, i64)]) -> GlyphRun {
            GlyphRun {
                font: String::new(),
                size: 1_000.0,
                colour: Colour {
                    rgba: [0, 0, 0, 255],
                    spot: None,
                },
                slant: 0,
                glyphs: glyphs
                    .iter()
                    .map(|&(id, x, y, cluster, rotation)| Glyph {
                        id,
                        x,
                        y,
                        cluster,
                        rotation,
                    })
                    .collect(),
                text: text.to_owned(),
                alpha: 1000,
            }
        }

        /// The ranges `texts` gives `run`, with no glyph for U+002D.
        fn ranges(run: &GlyphRun) -> Vec<Range<usize>> {
            let (text, ranges) = texts(run, None);
            assert_eq!(text, run.text);
            ranges
        }

        /// A glyph's text runs to the next greater cluster, else the end:
        /// a ligature's glyph takes both characters, two glyphs of one
        /// cluster share it, and a right-to-left run's clusters fall.
        #[test]
        fn each_glyph_s_text_runs_to_the_next_greater_cluster() {
            let ligature = run(
                "office",
                &[
                    (1, 0.0, 0.0, 0, 0),
                    (2, 1.0, 0.0, 1, 0),
                    (3, 2.0, 0.0, 4, 0),
                    (4, 3.0, 0.0, 5, 0),
                ],
            );
            assert_eq!(ranges(&ligature), [0..1, 1..4, 4..5, 5..6]);
            let marks = run(
                "e\u{301}x",
                &[
                    (1, 0.0, 0.0, 0, 0),
                    (2, 0.0, 0.0, 0, 0),
                    (3, 1.0, 0.0, 3, 0),
                ],
            );
            assert_eq!(ranges(&marks), [0..3, 0..3, 3..4]);
            let backwards = run(
                "abc",
                &[
                    (3, 0.0, 0.0, 2, 0),
                    (2, 1.0, 0.0, 1, 0),
                    (1, 2.0, 0.0, 0, 0),
                ],
            );
            assert_eq!(ranges(&backwards), [2..3, 1..2, 0..1]);
            // A cluster inside a character has no text.
            let inside = run("\u{e9}", &[(1, 0.0, 0.0, 1, 0)]);
            assert_eq!(ranges(&inside), vec![Range { start: 0, end: 0 }]);
        }

        /// What a glyph's text ends with that draws nothing is not its:
        /// a tab or another control character, which draws no glyph, white
        /// space without a glyph, and a soft hyphen where no line breaks. A glyph keeps its first
        /// character, a space's glyph its space.
        #[test]
        fn a_glyph_s_text_leaves_out_what_follows_it_and_draws_nothing() {
            let tab = run("e\tn", &[(1, 0.0, 0.0, 0, 0), (2, 2.0, 0.0, 2, 0)]);
            assert_eq!(ranges(&tab), [0..1, 2..3]);
            // A control character that is no white space, an escape.
            let escape = run("e\u{1b}n", &[(1, 0.0, 0.0, 0, 0), (2, 2.0, 0.0, 2, 0)]);
            assert_eq!(ranges(&escape), [0..1, 2..3]);
            let spaces = run(
                "a \t\u{ad}b \u{ad}",
                &[(1, 0.0, 0.0, 0, 0), (2, 2.0, 0.0, 5, 0)],
            );
            assert_eq!(ranges(&spaces), [0..1, 5..6]);
            let space = run(" \tx", &[(3, 0.0, 0.0, 0, 0), (1, 1.0, 0.0, 2, 0)]);
            assert_eq!(ranges(&space), [0..1, 2..3]);
            let shy = run("extra\u{ad}", &[(1, 0.0, 0.0, 4, 0)]);
            assert_eq!(texts(&shy, Some(9)).1, vec![Range { start: 4, end: 5 }]);
            // "e" and its combining accent, then a zero-width joiner: the
            // joiner draws nothing but is no white space, and stays.
            let joiner = run("e\u{301}\u{200d}", &[(1, 0.0, 0.0, 0, 0)]);
            assert_eq!(ranges(&joiner), vec![Range { start: 0, end: 6 }]);
        }

        /// A soft hyphen where a line breaks keeps its character, unless it
        /// draws the face's U+002D: then it carries "-", added once after
        /// the run's text.
        #[test]
        fn a_break_s_hyphen_carries_a_hyphen_minus_where_it_draws_one() {
            let broken = run(
                "ab\u{ad}",
                &[
                    (1, 0.0, 0.0, 0, 0),
                    (2, 1.0, 0.0, 1, 0),
                    (9, 2.0, 0.0, 2, 0),
                ],
            );
            assert_eq!(
                texts(&broken, None),
                (broken.text.clone(), vec![0..1, 1..2, 2..4])
            );
            assert_eq!(texts(&broken, Some(8)).1, [0..1, 1..2, 2..4]);
            let (text, ranges) = texts(&broken, Some(9));
            assert_eq!(text, "ab\u{ad}-");
            assert_eq!(ranges, [0..1, 1..2, 4..5]);
            // Two breaks in one run share the "-"; a real hyphen keeps its.
            let twice = run(
                "a\u{ad}-\u{ad}",
                &[
                    (1, 0.0, 0.0, 0, 0),
                    (9, 1.0, 0.0, 1, 0),
                    (9, 2.0, 0.0, 3, 0),
                    (9, 3.0, 0.0, 4, 0),
                ],
            );
            let (text, ranges) = texts(&twice, Some(9));
            assert_eq!(text, "a\u{ad}-\u{ad}-");
            assert_eq!(ranges, [0..1, 6..7, 3..4, 6..7]);
        }

        /// A straight line is one group; a glyph off its baseline, or turned
        /// otherwise, starts another.
        #[test]
        fn a_group_turns_alike_and_keeps_one_baseline() {
            let line = run(
                "abc",
                &[
                    (1, 0.0, 5.0, 0, 0),
                    (2, 1.0, 5.0, 1, 0),
                    (3, 2.0, 5.0, 2, 0),
                ],
            );
            let found: Vec<_> = groups(&line).into_iter().map(|group| group.range).collect();
            assert_eq!(found, vec![Range { start: 0, end: 3 }]);
            let raised = run(
                "abc",
                &[
                    (1, 0.0, 5.0, 0, 0),
                    (2, 1.0, 4.0, 1, 0),
                    (3, 2.0, 5.0, 2, 0),
                ],
            );
            let found: Vec<_> = groups(&raised)
                .into_iter()
                .map(|group| group.range)
                .collect();
            assert_eq!(found, [0..1, 1..2, 2..3]);
            // Two glyphs along a baseline turned a quarter turn, then one
            // turned otherwise.
            let turned = run(
                "abc",
                &[
                    (1, 0.0, 0.0, 0, 90_000),
                    (2, 0.0, 3.0, 1, 90_000),
                    (3, 0.0, 6.0, 2, 45_000),
                ],
            );
            let found: Vec<_> = groups(&turned)
                .into_iter()
                .map(|group| group.range)
                .collect();
            assert_eq!(found, [0..2, 2..3]);
        }

        /// A group's text object starts at the glyph furthest back along
        /// its baseline, every glyph at its distance from there, and the
        /// last glyph moves the pen past the glyph furthest along by the
        /// face's reach: along a baseline turned by 30 degrees, a mark
        /// placed back over the glyph before it.
        #[test]
        fn a_text_object_starts_at_its_first_glyph_and_its_box_reaches_past_its_last() {
            let (sin, cos) = (0.5, 0.75_f64.sqrt());
            let at = |along: f64| (100.0 + along * cos, 200.0 + along * sin);
            let glyphs: Vec<(u32, f64, f64, u32, i64)> =
                [(1, 500.0), (2, 0.0), (3, 1_500.0), (4, 1_200.0)]
                    .iter()
                    .enumerate()
                    .map(|(cluster, &(id, along))| {
                        let (x, y) = at(along);
                        (id, x, y, u32::try_from(cluster).unwrap(), 30_000)
                    })
                    .collect();
            let turned = run("abcd", &glyphs);
            let found = groups(&turned);
            assert_eq!(found.len(), 1);
            let (origin, shown) = placed(&turned, &found[0], &ranges(&turned), 1.25, 5);
            let (x, y) = at(0.0);
            assert!(
                (origin.0 - x).abs() < 1e-9 && (origin.1 - y).abs() < 1e-9,
                "{origin:?}"
            );
            let expected = [
                (1, 0.5, 0.0),
                (2, 0.0, 0.0),
                (3, 1.5, 0.0),
                (4, 1.2, 0.3 + 1.25),
            ];
            for (shown, (id, x, advance)) in shown.iter().zip(expected) {
                assert_eq!(shown.id, GlyphId::new(id));
                assert!((f64::from(shown.x) - x).abs() < 1e-6, "{shown:?}");
                assert!(
                    (f64::from(shown.advance) - advance).abs() < 1e-6,
                    "{shown:?}"
                );
            }
            assert_eq!(
                shown
                    .iter()
                    .map(|shown| shown.text.clone())
                    .collect::<Vec<_>>(),
                [0..1, 1..2, 2..3, 3..4]
            );
            // krilla takes them in points of the run's size.
            assert!((shown[0].x_offset(20.0) - 10.0).abs() < 1e-4);
            assert!((shown[3].x_advance(20.0) - 31.0).abs() < 1e-4);
            assert_eq!(shown[0].x_advance(20.0), 0.0);
            assert_eq!(
                (shown[3].y_offset(20.0), shown[3].y_advance(20.0)),
                (0.0, 0.0)
            );
            // In a face of four glyphs, the fifth shows as glyph 0.
            let (_, shown) = placed(&turned, &found[0], &ranges(&turned), 1.25, 4);
            assert_eq!(
                shown.iter().map(|shown| shown.id).collect::<Vec<_>>(),
                [1, 2, 3, 0].map(GlyphId::new)
            );
        }

        /// A text object's transform puts its origin where the group's is,
        /// its baseline along the group's turn, and a point a unit above
        /// its baseline that far up and moved along the baseline by the
        /// slant.
        #[test]
        fn a_text_object_turns_and_slants_about_its_origin() {
            let (sin, cos) = (0.5, 0.75_f64.sqrt());
            let matrix = transform((100.0, 200.0), 30_000, 0.25);
            let map = |x: f64, y: f64| {
                let (x, y) = (x as f32, y as f32);
                (
                    f64::from(matrix.sx() * x + matrix.kx() * y + matrix.tx()),
                    f64::from(matrix.ky() * x + matrix.sy() * y + matrix.ty()),
                )
            };
            let near = |(x, y): (f64, f64), (ex, ey): (f64, f64)| {
                assert!((x - ex).abs() < 1e-4 && (y - ey).abs() < 1e-4, "{x} {y}");
            };
            near(map(0.0, 0.0), (100.0, 200.0));
            // Along the baseline: down the page as it turns clockwise.
            near(map(1.0, 0.0), (100.0 + cos, 200.0 + sin));
            // A unit up, the frame's y running down: up from the baseline,
            // then a quarter unit along it.
            near(
                map(0.0, -1.0),
                (100.0 + sin + 0.25 * cos, 200.0 - cos + 0.25 * sin),
            );
        }

        /// DejaVu Sans as a face drawn as text, and its outlines.
        fn dejavu() -> (TextFace, GlyphOutlines) {
            let bytes = std::fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/fixtures/layout/fonts/dejavu-sans-400.ttf"
            ))
            .unwrap();
            let outlines = GlyphOutlines::new(&bytes).unwrap();
            let face = TextFace {
                right: outlines.right(),
                hyphen: outlines.glyph_for('-'),
                glyphs: glyph_count(&bytes),
                font: krilla::text::Font::new(krilla::Data::from(bytes), 0).unwrap(),
            };
            (face, outlines)
        }

        /// A glyph past the face's glyphs, which a malformed `cmap` can
        /// give, is shown as glyph 0, `.notdef`: the PDF is written, and
        /// its font has no more glyphs than with glyph 0 alone.
        #[test]
        fn a_glyph_past_the_face_s_glyphs_shows_as_notdef() {
            let (face, outlines) = dejavu();
            assert_eq!(face.glyphs, 410);
            let a = outlines.glyph_for('a').unwrap();
            let pdf = |glyphs: &[u32]| {
                let mut document = krilla::Document::new_with(krilla::SerializeSettings {
                    compress_content_streams: false,
                    ..krilla::SerializeSettings::default()
                });
                let mut page = document.start_page_with(krilla::page::PageSettings::new(
                    krilla::geom::Size::from_wh(100.0, 100.0).unwrap(),
                ));
                let mut surface = page.surface();
                let placed: Vec<(u32, f64, f64, u32, i64)> = glyphs
                    .iter()
                    .zip(0..)
                    .map(|(&id, at)| (id, 10.0 + 10.0 * f64::from(at), 50.0, at, 0))
                    .collect();
                draw(&mut surface, &run("ab", &placed), &face);
                surface.finish();
                page.finish();
                document.finish().unwrap()
            };
            let widths = |pdf: &[u8]| {
                // The font's glyph widths, `/W[...]`, one entry for each.
                let text = String::from_utf8_lossy(pdf);
                let at = text.find("/W[").unwrap();
                text[at..at + text[at..].find(']').unwrap()].to_owned()
            };
            let notdef = widths(&pdf(&[a, 0]));
            assert_eq!(widths(&pdf(&[a, 410])), notdef);
            assert_eq!(widths(&pdf(&[a, 70_000])), notdef);
            assert_ne!(widths(&pdf(&[a, 1])), notdef);
        }

        /// A run whose size is not a positive number shows no glyph; one
        /// that is shows its glyphs.
        #[test]
        fn a_run_of_no_size_shows_nothing() {
            let (face, outlines) = dejavu();
            let shows = |size: f64| {
                let mut document = krilla::Document::new_with(krilla::SerializeSettings {
                    compress_content_streams: false,
                    ..krilla::SerializeSettings::default()
                });
                let mut page = document.start_page_with(krilla::page::PageSettings::new(
                    krilla::geom::Size::from_wh(100.0, 100.0).unwrap(),
                ));
                let mut surface = page.surface();
                let (a, b) = (
                    outlines.glyph_for('a').unwrap(),
                    outlines.glyph_for('b').unwrap(),
                );
                let mut drawn = run("ab", &[(a, 10.0, 50.0, 0, 0), (b, 30.0, 50.0, 1, 0)]);
                drawn.size = size;
                draw(&mut surface, &drawn, &face);
                surface.finish();
                page.finish();
                let pdf = document.finish().unwrap();
                pdf.windows(2).any(|pair| pair == b"Tj" || pair == b"TJ")
            };
            assert!(shows(20.0));
            for size in [0.0, -20.0, f64::NAN, f64::INFINITY] {
                assert!(!shows(size), "{size}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use resvg::tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

    use super::{BITMAP_INSET, DotRect, area, bitmap_outline, bitmap_pitch, stroke_area};
    use crate::scene::{Rect as SceneRect, Stroke};

    /// The box a gradient is laid out over: a rectangle's, and an
    /// outline's grown by its width times its miter limit on every side.
    #[test]
    fn a_paint_s_area_is_the_box_it_can_paint() {
        let box_area = area(SceneRect {
            x: 1_000.0,
            y: 2_000.0,
            width: 3_000.0,
            height: 4_000.0,
        });
        assert_eq!(
            [box_area.left, box_area.top, box_area.right, box_area.bottom],
            [1_000.0, 2_000.0, 4_000.0, 6_000.0]
        );
        let stroke: Stroke = serde_json::from_value(serde_json::json!({
            "paint": {"type": "solid", "colour": "#000000"},
            "width": 100.0, "miterLimit": 3.0, "cap": "butt", "join": "miter"
        }))
        .unwrap();
        let grown = stroke_area(box_area, &stroke);
        assert_eq!(
            [grown.left, grown.top, grown.right, grown.bottom],
            [700.0, 1_700.0, 4_300.0, 6_300.0]
        );
    }

    /// Pixels a dot in the render of [`bitmap_outline`].
    const SCALE: u32 = 64;

    fn rect(x: i64, y: i64, width: i64, height: i64) -> DotRect {
        DotRect {
            x,
            y,
            width,
            height,
        }
    }

    /// Whether the dot at `x`, `y` is lit by one of `rectangles`.
    fn lit(rectangles: &[DotRect], x: i64, y: i64) -> bool {
        rectangles
            .iter()
            .any(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
    }

    /// The outline of rectangles that overlap, touch along a row and down a
    /// column, meet only at a corner, and light the same dots on two rows
    /// with a row between them, drawn by
    /// tiny-skia with anti-aliasing at 64 pixels a dot: each lit dot is
    /// covered whole, but for the pixels along an edge of the dots' union,
    /// each half covered (the inset, half a pixel); an edge between two lit
    /// dots, across a row or between bands, is no seam; and no pixel of a
    /// dot that is not lit is covered at all.
    #[test]
    #[allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation)]
    fn the_outline_covers_the_dots_inset_and_without_seams() {
        let rectangles = [
            rect(1, 1, 3, 1),
            rect(2, 1, 4, 1),
            rect(1, 2, 2, 1),
            rect(3, 2, 3, 2),
            rect(2, 4, 2, 2),
            rect(6, 4, 1, 1),
            rect(7, 5, 2, 1),
            rect(1, 7, 8, 1),
            rect(4, 7, 1, 1),
            rect(4, 0, 2, 1),
            rect(6, 0, 2, 1),
            rect(1, 9, 2, 1),
            rect(1, 11, 2, 1),
        ];
        let (columns, rows) = (10_u32, 13_u32);
        let mut builder = PathBuilder::new();
        for [left, top, right, bottom] in bitmap_outline(&rectangles, 1.0) {
            builder.push_rect(
                Rect::from_ltrb(left as f32, top as f32, right as f32, bottom as f32).unwrap(),
            );
        }
        let path = builder.finish().unwrap();
        let mut pixmap = Pixmap::new(columns * SCALE, rows * SCALE).unwrap();
        let mut paint = Paint::default();
        paint.set_color_rgba8(0, 0, 0, 255);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(SCALE as f32, SCALE as f32),
            None,
        );
        let last = SCALE - 1;
        for py in 0..rows * SCALE {
            for px in 0..columns * SCALE {
                let (x, y) = (i64::from(px / SCALE), i64::from(py / SCALE));
                let (ix, iy) = (px % SCALE, py % SCALE);
                let coverage = pixmap.pixel(px, py).unwrap().alpha();
                let at = format!("pixel ({px}, {py}) of dot ({x}, {y})");
                if !lit(&rectangles, x, y) {
                    assert_eq!(coverage, 0, "{at}");
                    continue;
                }
                let edges = [
                    (ix == 0, -1, 0),
                    (ix == last, 1, 0),
                    (iy == 0, 0, -1),
                    (iy == last, 0, 1),
                ];
                let on: Vec<_> = edges.iter().filter(|(on, _, _)| *on).collect();
                match on.as_slice() {
                    [] => assert_eq!(coverage, 255, "{at}"),
                    [(_, dx, dy)] if lit(&rectangles, x + dx, y + dy) => {
                        assert_eq!(coverage, 255, "{at}: a seam");
                    }
                    [_] => assert!(coverage.abs_diff(128) <= 16, "{at}: {coverage}"),
                    // A corner of a dot: covered as its neighbours are.
                    _ => {}
                }
            }
        }
    }

    /// The grid of the dpi the text was laid out at, not its rounded dot;
    /// a dot that is no dpi's, a barcode's own, as it is.
    #[test]
    fn the_pitch_is_the_dpi_s() {
        assert_eq!(bitmap_pitch(125.123), 25_400.0 / 203.0);
        assert_eq!(bitmap_pitch(42.333), 25_400.0 / 600.0);
        assert_eq!(bitmap_pitch(84.667), 25_400.0 / 300.0);
        assert_eq!(bitmap_pitch(33.0), 33.0);
        // The rounded dot drifts past the inset within the 7,087 dots of a
        // page 300 mm long at 600 dpi.
        let exact = 25_400.0_f64 / 600.0;
        assert!((7_087.0 * 42.333 - 7_087.0 * exact).abs() > BITMAP_INSET * exact);
    }
}
