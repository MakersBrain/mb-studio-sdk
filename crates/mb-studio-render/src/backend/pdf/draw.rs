// SPDX-License-Identifier: AGPL-3.0-or-later
//! A scene's items drawn on a PDF page.

use std::collections::BTreeMap;

use krilla::geom::{Path, PathBuilder, Rect as PdfRect, Size, Transform as PdfTransform};
use krilla::mask::{Mask, MaskType};
use krilla::num::NormalizedF32;
use krilla::paint::{
    Fill, FillRule as PdfFillRule, LineCap, LineJoin, Stroke as PdfStroke, StrokeDash,
};
use krilla::surface::Surface;

use crate::scene::{
    BitmapText, Cap, Clip, Colour, DotRect, FillRule, Group, Image, Item, Join, PageScene, Paint,
    PathCommand, Point, Rect, Shape, Stroke, Transform, sin_cos,
};

use super::POINTS_PER_MICROMETRE;
use super::paint::{Area, Layer, layers, solid};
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

/// The box of every point of `commands`, their control points included.
fn commands_area(commands: &[PathCommand]) -> Option<Area> {
    let mut area: Option<Area> = None;
    let mut add = |point: Point| {
        let grown = area.get_or_insert(Area {
            left: point.x,
            top: point.y,
            right: point.x,
            bottom: point.y,
        });
        grown.left = grown.left.min(point.x);
        grown.top = grown.top.min(point.y);
        grown.right = grown.right.max(point.x);
        grown.bottom = grown.bottom.max(point.y);
    };
    for command in commands {
        match *command {
            PathCommand::MoveTo(to) | PathCommand::LineTo(to) => add(to),
            PathCommand::QuadTo(control, to) => {
                add(control);
                add(to);
            }
            PathCommand::CubicTo(first, second, to) => {
                add(first);
                add(second);
                add(to);
            }
            PathCommand::Close => {}
        }
    }
    area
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

/// The pitch of the grid bitmap text of dot `dot` lies on, in micrometres:
/// that of the dpi it was laid out at. `dot` is that pitch rounded to a
/// thousandth of a micrometre, which over a page would draw the grid a
/// fraction of a dot away from that dpi's pixels: at 600 dpi, past the
/// inset within 4 cm. A dot that is no dpi's, a barcode's own, is its own
/// pitch.
fn bitmap_pitch(dot: f64) -> f64 {
    let dpi = (25_400.0 / dot).round();
    if dpi >= 1.0 && (25_400.0 / dpi - dot).abs() <= 0.0005 {
        25_400.0 / dpi
    } else {
        dot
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

/// Rows of dots `top` to `bottom` that light the same `runs`: each a left
/// and a right edge in dots, in order, apart.
#[derive(Debug, PartialEq)]
struct Band {
    top: i64,
    bottom: i64,
    runs: Vec<(i64, i64)>,
}

/// The dots `rectangles` light, which may overlap, as bands of rows in
/// order.
fn bands(rectangles: &[DotRect]) -> Vec<Band> {
    let mut rows: BTreeMap<i64, Vec<(i64, i64)>> = BTreeMap::new();
    for rect in rectangles {
        let right = rect.x.saturating_add(rect.width);
        for row in rect.y..rect.y.saturating_add(rect.height) {
            rows.entry(row).or_default().push((rect.x, right));
        }
    }
    let mut bands: Vec<Band> = Vec::new();
    for (row, mut spans) in rows {
        spans.sort_unstable();
        let mut runs: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
        for (left, right) in spans {
            match runs.last_mut() {
                Some(last) if left <= last.1 => last.1 = last.1.max(right),
                _ => runs.push((left, right)),
            }
        }
        match bands.last_mut() {
            Some(band) if band.bottom == row && band.runs == runs => band.bottom = row + 1,
            _ => bands.push(Band {
                top: row,
                bottom: row + 1,
                runs,
            }),
        }
    }
    bands
}

/// A glyph run: its glyphs' outlines filled in its colour.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn draw_glyphs(surface: &mut Surface<'_>, run: &crate::scene::GlyphRun, resources: &Resources) {
    let Some(outlines) = resources.face(&run.font) else {
        return;
    };
    if let Some(path) = path(&outlines.run(run)) {
        fill_colour(surface, &path, &run.colour);
    }
}

/// A build without the text layout reads no face, so it never begins a page
/// with a glyph run ([`Resources::read`]).
#[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
fn draw_glyphs(_: &mut Surface<'_>, _: &crate::scene::GlyphRun, _: &Resources) {}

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
