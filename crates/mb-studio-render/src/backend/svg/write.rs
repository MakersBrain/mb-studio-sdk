// SPDX-License-Identifier: AGPL-3.0-or-later
//! A scene's items written as SVG.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::backend::geometry::{bands, bitmap_pitch, commands_area};
use crate::model::Element;
use crate::scene::{
    BitmapText, Cap, Clip, Code, DEFAULT_MITER_LIMIT, ErrorCorrection, FillRule, Geometry, Group,
    Image, Item, Join, PageScene, Point, Rect, Shape, Stroke, Symbology, Transform,
};

use super::SvgSources;
use super::paint::SvgPaint;
use super::resources::Resources;
use super::xml::{Decimal, attribute, mm, path_data, ratio};

/// Writes an SVG's `<defs>` and body, one page at a time.
pub(super) struct Writer<'a, 's> {
    pub(super) sources: &'a SvgSources<'s>,
    resources: &'a Resources,
    /// The paint servers, clip paths, masks and shared images, in the order
    /// the body first uses them.
    pub(super) defs: String,
    /// The id each image drawn more than once is defined under in `defs`.
    shared: BTreeMap<String, String>,
    /// What every id of the page begins with ([`id_prefix`]).
    prefix: String,
    next: usize,
}

/// What every id of `scene`'s SVG begins with: `mb-` and the first eight
/// hex digits of the SHA-256 of the scene's JSON, then `-`. The SVGs of two
/// pages inlined in one document then share no id, and the same scene
/// gives the same ids.
fn id_prefix(scene: &PageScene) -> String {
    /// Hashes what is written to it.
    struct Hashing(Sha256);
    impl std::io::Write for Hashing {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut hashing = Hashing(Sha256::new());
    // A scene's JSON is always written: its numbers are finite or written
    // as null, and its maps have string keys.
    let _ = serde_json::to_writer(&mut hashing, scene);
    let digest = hashing.0.finalize();
    format!(
        "mb-{:02x}{:02x}{:02x}{:02x}-",
        digest[0], digest[1], digest[2], digest[3]
    )
}

/// The SVG of `scene`, whose images and faces `resources` holds.
pub(super) fn page(scene: &PageScene, sources: &SvgSources<'_>, resources: &Resources) -> String {
    let mut writer = Writer {
        sources,
        resources,
        defs: String::new(),
        shared: BTreeMap::new(),
        prefix: id_prefix(scene),
        next: 0,
    };
    let bleed = scene.bleed_box();
    let mut body = String::new();
    if let Some(background) = &scene.background {
        let paint = writer.paint(background);
        if paint.draws() {
            let _ = write!(
                body,
                "<rect data-mb=\"background\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{}/>",
                mm(bleed.x),
                mm(bleed.y),
                mm(bleed.width),
                mm(bleed.height),
                paint.attributes("fill")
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
        match item {
            Item::Group(group) => writer.group(&mut body, group, None, Some(alpha)),
            other => {
                // An item at the top of a scene the builder did not write:
                // composited alone.
                let opacity = alpha < 1000;
                if opacity {
                    let _ = write!(body, "<g opacity=\"{}\">", permille(alpha));
                }
                writer.item(&mut body, other, None);
                if opacity {
                    body.push_str("</g>");
                }
            }
        }
    }
    let mut svg = String::with_capacity(body.len() + writer.defs.len() + 256);
    let _ = write!(
        svg,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{}mm\" height=\"{}mm\" \
         viewBox=\"{} {} {} {}\">",
        mm(bleed.width),
        mm(bleed.height),
        mm(bleed.x),
        mm(bleed.y),
        mm(bleed.width),
        mm(bleed.height)
    );
    if !writer.defs.is_empty() {
        let _ = write!(svg, "<defs>{}</defs>", writer.defs);
    }
    svg.push_str(&body);
    svg.push_str("</svg>\n");
    svg
}

/// An alpha in permille as an opacity from 0 to 1.
fn permille(alpha: u16) -> Decimal {
    ratio(f64::from(alpha.min(1000)) / 1000.0)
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

impl Writer<'_, '_> {
    /// A new id: the page's prefix, a letter for its kind and a number.
    pub(super) fn id(&mut self, kind: char) -> String {
        self.next += 1;
        format!("{}{kind}{}", self.prefix, self.next)
    }

    /// One item, inside the element whose index is `element`.
    fn item(&mut self, out: &mut String, item: &Item, element: Option<usize>) {
        match item {
            Item::Shape(shape) => self.shape(out, shape),
            Item::Image(image) => self.image(out, image),
            Item::GlyphRun(run) => self.glyphs(out, run),
            Item::BitmapText(text) => self.bitmap(out, text),
            Item::Group(group) => self.group(out, group, element, None),
        }
    }

    /// A group: one `<g>` with its transform, its clip, its opacity (an
    /// element's alpha, at the top of the scene, or a placed SVG's own) and
    /// a code's `data-mb` markers, and one more `<g>` inside it for each
    /// further clip an intersection needs. A group that needs none of them
    /// and holds one item is that item; a clip that keeps nothing leaves the
    /// group out. An element's group that holds only its code's group, as a
    /// barcode's and a QR code's do, is one `<g>` with the markers, as
    /// today's export writes a code.
    fn group(
        &mut self,
        out: &mut String,
        group: &Group,
        element: Option<usize>,
        alpha: Option<u16>,
    ) {
        let element = group.element.or(element);
        if group.opacity == Some(0) || group.items.is_empty() {
            return;
        }
        let (code, items) = match group.items.as_slice() {
            [Item::Group(inner)]
                if group.code.is_none()
                    && inner.code.is_some()
                    && inner.element.is_none()
                    && inner.transform.is_none()
                    && inner.clip.is_none()
                    && inner.opacity.is_none() =>
            {
                (inner.code.as_ref(), inner.items.as_slice())
            }
            _ => (group.code.as_ref(), group.items.as_slice()),
        };
        let mut layers: Vec<String> = vec![String::new()];
        if let Some(transform) = &group.transform {
            layers[0].push_str(&transform_attribute(transform));
        }
        if let Some(clip) = &group.clip {
            let Some(wrappers) = self.clip(clip) else {
                return;
            };
            let mut wrappers = wrappers.into_iter();
            if let Some(first) = wrappers.next() {
                layers[0].push_str(&first);
            }
            layers.extend(wrappers);
        }
        let opacities = [alpha, group.opacity]
            .into_iter()
            .flatten()
            .filter(|opacity| *opacity < 1000);
        for (index, opacity) in opacities.enumerate() {
            let attribute = format!(" opacity=\"{}\"", permille(opacity));
            if index == 0 {
                layers[0].push_str(&attribute);
            } else {
                layers.insert(1, attribute);
            }
        }
        if let Some(code) = code {
            let markers = self.markers(code, element);
            layers[0].push_str(&markers);
        }
        if layers.len() == 1 && layers[0].is_empty() && items.len() == 1 {
            self.item(out, &items[0], element);
            return;
        }
        for layer in &layers {
            let _ = write!(out, "<g{layer}>");
        }
        for item in items {
            self.item(out, item, element);
        }
        for _ in &layers {
            out.push_str("</g>");
        }
    }

    /// The `data-mb` markers of a code's group, the attributes mb-studio's
    /// export writes and its import reads back (`formats/svg-export.ts` and
    /// `formats/imports.ts`): the kind and the data, the template
    /// expression the data came from where it has one, and a QR code's
    /// error correction, quiet zone and fit, or a barcode's symbology, by
    /// the v4 name `upca` for UPC-A, and whether its human-readable line is
    /// drawn. Data that XML cannot hold, such as a control character, is
    /// left out, and so is its template.
    fn markers(&self, code: &Code, element: Option<usize>) -> String {
        let mut out = String::new();
        let (kind, data) = match code {
            Code::Qr { data, .. } => ("qr", data),
            Code::Barcode { data, .. } => ("barcode", data),
        };
        let _ = write!(out, " data-mb=\"{kind}\"");
        if let Some(data) = attribute(data) {
            let _ = write!(out, " data-mb-data=\"{data}\"");
            if let Some(template) = self.template(code, element).as_deref().and_then(attribute) {
                let _ = write!(out, " data-mb-template=\"{template}\"");
            }
        }
        match code {
            Code::Qr {
                error_correction,
                quiet_zone,
                fit_to_box,
                ..
            } => {
                let level = match error_correction {
                    ErrorCorrection::L => "L",
                    ErrorCorrection::M => "M",
                    ErrorCorrection::Q => "Q",
                    ErrorCorrection::H => "H",
                };
                let _ = write!(
                    out,
                    " data-mb-error-correction=\"{level}\" data-mb-quiet-zone=\"{quiet_zone}\""
                );
                if *fit_to_box {
                    out.push_str(" data-mb-fit-to-box=\"true\"");
                }
            }
            Code::Barcode {
                symbology,
                human_readable,
                ..
            } => {
                let symbology = match symbology {
                    Symbology::Code128 => "code128",
                    Symbology::Ean13 => "ean13",
                    Symbology::UpcA => "upca",
                    Symbology::Code39 => "code39",
                };
                let _ = write!(
                    out,
                    " data-mb-symbology=\"{symbology}\" data-mb-human-readable=\"{human_readable}\""
                );
            }
        }
        out
    }

    /// The data of the code of the element `element` as the page's template
    /// holds it, before a record filled it, when it holds a template
    /// expression and is a code of the same kind.
    fn template(&self, code: &Code, element: Option<usize>) -> Option<String> {
        let source = self.sources.template?.elements.get(element?)?;
        let data = match (code, source) {
            (Code::Qr { .. }, Element::QrCode { data, .. })
            | (Code::Barcode { .. }, Element::Barcode { data, .. }) => data.as_str(),
            _ => return None,
        };
        data.contains("{{").then(|| data.to_owned())
    }

    /// The attributes that clip to `clip`, one for each `<g>` they need, in
    /// the user space of the group it clips: a `clip-path` for a rectangle,
    /// a path or a union of them, one more for each clip of an
    /// intersection, and a `mask` for a union of more than one clip that
    /// any of is itself a union or an intersection, or an even-odd path,
    /// since librsvg reads the `clip-rule` of a clip path's first child
    /// alone. Empty for a clip that keeps everything; `None` for one that
    /// keeps nothing.
    fn clip(&mut self, clip: &Clip) -> Option<Vec<String>> {
        match clip {
            Clip::Rect(_) | Clip::Path { .. } => {
                let shape = clip_shape(clip, "clip-rule", "")?;
                Some(vec![self.clip_path(&shape)])
            }
            Clip::Intersection { clips } => {
                let mut wrappers = Vec::new();
                for each in clips {
                    wrappers.extend(self.clip(each)?);
                }
                Some(wrappers)
            }
            Clip::Union { clips } => match clips.as_slice() {
                [] => None,
                [only] => self.clip(only),
                _ if clips.iter().all(|each| {
                    matches!(
                        each,
                        Clip::Rect(_)
                            | Clip::Path {
                                fill_rule: FillRule::Nonzero,
                                ..
                            }
                    )
                }) =>
                {
                    let shapes: String = clips
                        .iter()
                        .filter_map(|each| clip_shape(each, "clip-rule", ""))
                        .collect();
                    (!shapes.is_empty()).then(|| vec![self.clip_path(&shapes)])
                }
                _ => {
                    // The mask's region is what the union can keep, a tenth
                    // more on each side, so that it never cuts the edge of
                    // what it keeps.
                    let region = match extent(clip) {
                        Extent::Nothing => return None,
                        Extent::Everything => return Some(Vec::new()),
                        Extent::Within(region) => Rect {
                            x: region.x - region.width / 10.0,
                            y: region.y - region.height / 10.0,
                            width: region.width * 1.2,
                            height: region.height * 1.2,
                        },
                    };
                    let mut content = String::new();
                    if !self.fill_clip(&mut content, clip, region) {
                        return None;
                    }
                    let id = self.id('m');
                    let _ = write!(
                        self.defs,
                        "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" \
                         maskContentUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" \
                         height=\"{}\">{content}</mask>",
                        mm(region.x),
                        mm(region.y),
                        mm(region.width),
                        mm(region.height)
                    );
                    Some(vec![format!(" mask=\"url(#{id})\"")])
                }
            },
        }
    }

    /// A clip path of `shapes`, and the attribute that clips to it.
    fn clip_path(&mut self, shapes: &str) -> String {
        let id = self.id('c');
        let _ = write!(
            self.defs,
            "<clipPath id=\"{id}\" clipPathUnits=\"userSpaceOnUse\">{shapes}</clipPath>"
        );
        format!(" clip-path=\"url(#{id})\"")
    }

    /// Fills what `clip` keeps in white, for a mask whose region is
    /// `region`; whether it keeps anything.
    fn fill_clip(&mut self, out: &mut String, clip: &Clip, region: Rect) -> bool {
        match clip {
            Clip::Rect(_) | Clip::Path { .. } => {
                match clip_shape(clip, "fill-rule", " fill=\"#fff\"") {
                    Some(shape) => {
                        out.push_str(&shape);
                        true
                    }
                    None => false,
                }
            }
            Clip::Union { clips } => clips
                .iter()
                .fold(false, |kept, each| self.fill_clip(out, each, region) | kept),
            Clip::Intersection { clips } => match clips.split_last() {
                // An intersection of nothing keeps everything: the whole
                // region.
                None => self.fill_clip(out, &Clip::Rect(region), region),
                Some((last, rest)) => {
                    let mut wrappers = Vec::new();
                    for each in rest {
                        match self.clip(each) {
                            Some(more) => wrappers.extend(more),
                            None => return false,
                        }
                    }
                    let mut inner = String::new();
                    if !self.fill_clip(&mut inner, last, region) {
                        return false;
                    }
                    for wrapper in &wrappers {
                        let _ = write!(out, "<g{wrapper}>");
                    }
                    out.push_str(&inner);
                    for _ in &wrappers {
                        out.push_str("</g>");
                    }
                    true
                }
            },
        }
    }

    /// A shape: its kind as the SVG element that draws it, as the canvas
    /// draws it, filled, then stroked.
    fn shape(&mut self, out: &mut String, shape: &Shape) {
        // The path every backend fills and strokes: empty for a rectangle or
        // an ellipse whose outline is as wide as its box.
        let outline = shape.outline();
        if outline.is_empty() {
            return;
        }
        let fill = match &shape.fill {
            Some(paint) => self.paint(paint),
            None => SvgPaint::None,
        };
        let stroke = shape
            .stroke
            .as_ref()
            .filter(|stroke| stroke.width > 0.0 && stroke.width.is_finite())
            .map(|stroke| (self.paint(&stroke.paint), stroke))
            .filter(|(paint, _)| paint.draws());
        if !fill.draws() && stroke.is_none() {
            return;
        }
        // The box inset by half the outline's width, drawn or not, as
        // `Shape::outline` insets it.
        let width = shape.stroke.as_ref().map_or(0.0, |stroke| stroke.width);
        let element = match &shape.geometry {
            Geometry::Rect { radius } => {
                // The box inset by half the outline, as `Shape::outline`
                // gives it, its corners cut as SVG cuts a `rect`'s.
                let inner = inset(shape.bounds, width);
                let mut element = format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
                    mm(inner.x),
                    mm(inner.y),
                    mm(inner.width),
                    mm(inner.height)
                );
                let rx = radius.min(inner.width / 2.0).max(0.0);
                let ry = radius.min(inner.height / 2.0).max(0.0);
                if rx > 0.0 && ry > 0.0 {
                    let _ = write!(element, " rx=\"{}\" ry=\"{}\"", mm(rx), mm(ry));
                }
                element
            }
            Geometry::Ellipse => {
                let inner = inset(shape.bounds, width);
                let centre = inner.centre();
                format!(
                    "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"",
                    mm(centre.x),
                    mm(centre.y),
                    mm(inner.width / 2.0),
                    mm(inner.height / 2.0)
                )
            }
            Geometry::Line { from, to } => format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"",
                mm(from.x),
                mm(from.y),
                mm(to.x),
                mm(to.y)
            ),
            Geometry::Triangle => {
                let Rect {
                    x,
                    y,
                    width,
                    height,
                } = shape.bounds;
                polygon(&[
                    Point {
                        x: x + width / 2.0,
                        y,
                    },
                    Point {
                        x: x + width,
                        y: y + height,
                    },
                    Point { x, y: y + height },
                ])
            }
            Geometry::Polygon { points } => polygon(points),
            Geometry::Path { fill_rule, .. } => {
                let mut element = format!("<path d=\"{}\"", path_data(&outline));
                if *fill_rule == FillRule::Evenodd {
                    element.push_str(" fill-rule=\"evenodd\"");
                }
                element
            }
            Geometry::Modules { .. } => format!("<path d=\"{}\"", path_data(&outline)),
        };
        out.push_str(&element);
        out.push_str(&fill.attributes("fill"));
        if let Some((paint, stroke)) = stroke {
            out.push_str(&paint.attributes("stroke"));
            out.push_str(&stroke_attributes(stroke));
        }
        out.push_str("/>");
    }

    /// An image: the whole image where its crop places it, seen through a
    /// nested viewport, an `<svg>` over the crop's target within the
    /// element's box, whose `viewBox` is that part of the image in its
    /// pixels, inside a group clipped to the same box, since Inkscape (1.4)
    /// does not clip a nested viewport to itself. An image the page draws
    /// more than once is defined once and used from there.
    fn image(&mut self, out: &mut String, image: &Image) {
        let Some(data) = self.resources.images.get(&image.resource) else {
            return;
        };
        let (source, target, bounds) = (image.source, image.target, image.bounds);
        if !(source.width > 0.0 && source.height > 0.0 && target.width > 0.0 && target.height > 0.0)
        {
            return;
        }
        let left = target.x.max(bounds.x);
        let top = target.y.max(bounds.y);
        let right = (target.x + target.width).min(bounds.x + bounds.width);
        let bottom = (target.y + target.height).min(bounds.y + bounds.height);
        if !(right > left && bottom > top) {
            return;
        }
        // Micrometres of the page per pixel of the image.
        let scale_x = target.width / source.width;
        let scale_y = target.height / source.height;
        let pixel = |value: f64| Decimal { value, places: 6 };
        let viewport = format!(
            "x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"",
            mm(left),
            mm(top),
            mm(right - left),
            mm(bottom - top)
        );
        let clip = self.clip_path(&format!("<rect {viewport}/>"));
        let _ = write!(
            out,
            "<g{clip}><svg {viewport} viewBox=\"{} {} {} {}\" \
             preserveAspectRatio=\"none\" overflow=\"hidden\">",
            pixel(source.x + (left - target.x) / scale_x),
            pixel(source.y + (top - target.y) / scale_y),
            pixel((right - left) / scale_x),
            pixel((bottom - top) / scale_y)
        );
        let element = format!(
            "<image width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\"",
            image.pixels.width, image.pixels.height
        );
        if data.uses > 1 {
            let id = match self.shared.get(&image.resource) {
                Some(id) => id.clone(),
                None => {
                    let id = self.id('i');
                    let _ = write!(
                        self.defs,
                        "{} id=\"{id}\" xlink:href=\"{}\"/>",
                        element, data.url
                    );
                    self.shared.insert(image.resource.clone(), id.clone());
                    id
                }
            };
            let _ = write!(out, "<use xlink:href=\"#{id}\"/>");
        } else {
            let _ = write!(out, "{element} xlink:href=\"{}\"/>", data.url);
        }
        out.push_str("</svg></g>");
    }

    /// Bitmap text: the dots it lights, filled in its colour as one path,
    /// each band of rows that light the same dots one rectangle per run of
    /// them, on the grid of the dpi it was laid out at.
    fn bitmap(&mut self, out: &mut String, text: &BitmapText) {
        let paint = super::paint::solid(&text.colour);
        if !paint.draws() {
            return;
        }
        let pitch = bitmap_pitch(text.dot);
        let mut d = String::new();
        #[allow(clippy::cast_precision_loss)]
        for band in bands(&text.rectangles()) {
            let top = mm(band.top as f64 * pitch);
            let height = mm((band.bottom - band.top) as f64 * pitch);
            for (left, right) in band.runs {
                let _ = write!(
                    d,
                    "M{} {top}h{}v{height}h-{}Z",
                    mm(left as f64 * pitch),
                    mm((right - left) as f64 * pitch),
                    mm((right - left) as f64 * pitch)
                );
            }
        }
        if d.is_empty() {
            return;
        }
        let _ = write!(out, "<path d=\"{d}\"{}/>", paint.attributes("fill"));
    }

    /// A glyph run: its glyphs' outlines filled in its colour, until story
    /// E4-30 writes them as text where the export asks for it.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    fn glyphs(&mut self, out: &mut String, run: &crate::scene::GlyphRun) {
        let Some(outlines) = self.resources.face(&run.font) else {
            return;
        };
        let paint = super::paint::solid(&run.colour);
        let d = path_data(&outlines.run(run));
        if d.is_empty() || !paint.draws() {
            return;
        }
        let _ = write!(out, "<path d=\"{d}\"{}/>", paint.attributes("fill"));
    }

    /// A build without the text layout reads no face, so it never writes a
    /// page with a glyph run ([`Resources::read`]).
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    #[allow(clippy::unused_self)]
    fn glyphs(&mut self, _: &mut String, _: &crate::scene::GlyphRun) {}
}

/// A transform as an SVG `transform` attribute: an element's rotation as
/// `rotate`, in degrees about its centre, so that a design tool shows the
/// turn, and a placed SVG's image's matrix as `matrix`.
fn transform_attribute(transform: &Transform) -> String {
    match *transform {
        Transform::Rotate {
            millidegrees,
            centre,
        } => {
            #[allow(clippy::cast_precision_loss)]
            let degrees = Decimal {
                value: millidegrees as f64 / 1000.0,
                places: 3,
            };
            format!(
                " transform=\"rotate({degrees} {} {})\"",
                mm(centre.x),
                mm(centre.y)
            )
        }
        Transform::Matrix { a, b, c, d, e, f } => format!(
            " transform=\"matrix({} {} {} {} {} {})\"",
            ratio(a),
            ratio(b),
            ratio(c),
            ratio(d),
            mm(e),
            mm(f)
        ),
    }
}

/// A rectangle or a path clip as an SVG shape with its rule as `rule`
/// (`clip-rule` in a clip path, `fill-rule` in a mask) and `extra`
/// attributes; `None` for one that keeps nothing.
fn clip_shape(clip: &Clip, rule: &str, extra: &str) -> Option<String> {
    match clip {
        Clip::Rect(rect) => (rect.width > 0.0 && rect.height > 0.0).then(|| {
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{extra}/>",
                mm(rect.x),
                mm(rect.y),
                mm(rect.width),
                mm(rect.height)
            )
        }),
        Clip::Path {
            commands,
            fill_rule,
        } => {
            let d = path_data(commands);
            if d.is_empty() {
                return None;
            }
            let rule = match fill_rule {
                FillRule::Nonzero => String::new(),
                FillRule::Evenodd => format!(" {rule}=\"evenodd\""),
            };
            Some(format!("<path d=\"{d}\"{rule}{extra}/>"))
        }
        Clip::Union { .. } | Clip::Intersection { .. } => None,
    }
}

/// What a clip can keep, at most.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Extent {
    /// Nothing.
    Nothing,
    /// Everything: an intersection of no clip.
    Everything,
    /// What lies in a rectangle that has an area.
    Within(Rect),
}

/// What `clip` can keep, at most: a rectangle's own area, a path's box,
/// the box of a union's, and the overlap of an intersection's.
fn extent(clip: &Clip) -> Extent {
    let within = |left: f64, top: f64, right: f64, bottom: f64| {
        if right > left && bottom > top {
            Extent::Within(Rect {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            })
        } else {
            Extent::Nothing
        }
    };
    let corners = |rect: Rect| (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    match clip {
        Clip::Rect(rect) => {
            let (left, top, right, bottom) = corners(*rect);
            within(left, top, right, bottom)
        }
        Clip::Path { commands, .. } => match commands_area(commands) {
            Some(area) => within(area.left, area.top, area.right, area.bottom),
            None => Extent::Nothing,
        },
        Clip::Union { clips } => {
            clips
                .iter()
                .map(extent)
                .fold(Extent::Nothing, |all, each| match (all, each) {
                    (Extent::Everything, _) | (_, Extent::Everything) => Extent::Everything,
                    (Extent::Nothing, other) | (other, Extent::Nothing) => other,
                    (Extent::Within(a), Extent::Within(b)) => {
                        let ((al, at, ar, ab), (bl, bt, br, bb)) = (corners(a), corners(b));
                        within(al.min(bl), at.min(bt), ar.max(br), ab.max(bb))
                    }
                })
        }
        Clip::Intersection { clips } => {
            clips
                .iter()
                .map(extent)
                .fold(Extent::Everything, |all, each| match (all, each) {
                    (Extent::Nothing, _) | (_, Extent::Nothing) => Extent::Nothing,
                    (Extent::Everything, other) | (other, Extent::Everything) => other,
                    (Extent::Within(a), Extent::Within(b)) => {
                        let ((al, at, ar, ab), (bl, bt, br, bb)) = (corners(a), corners(b));
                        within(al.max(bl), at.max(bt), ar.min(br), ab.min(bb))
                    }
                })
        }
    }
}

/// A closed polygon through `points`.
fn polygon(points: &[Point]) -> String {
    let points: Vec<String> = points
        .iter()
        .map(|point| format!("{},{}", mm(point.x), mm(point.y)))
        .collect();
    format!("<polygon points=\"{}\"", points.join(" "))
}

/// `bounds` inset by half of `width` on every side, as `Shape::outline`
/// insets a rectangle's and an ellipse's.
fn inset(bounds: Rect, width: f64) -> Rect {
    Rect {
        x: bounds.x + width / 2.0,
        y: bounds.y + width / 2.0,
        width: bounds.width - width,
        height: bounds.height - width,
    }
}

/// An outline's attributes but its paint: its width, and its caps, joins,
/// miter limit and dashes where they are not SVG's own defaults. Dashes
/// that add up to no length, or are not all lengths, are left out, and the
/// outline drawn solid, as SVG draws it.
fn stroke_attributes(stroke: &Stroke) -> String {
    let mut out = format!(" stroke-width=\"{}\"", mm(stroke.width));
    match stroke.cap {
        Cap::Butt => {}
        Cap::Round => out.push_str(" stroke-linecap=\"round\""),
        Cap::Square => out.push_str(" stroke-linecap=\"square\""),
    }
    match stroke.join {
        Join::Miter => {}
        Join::Round => out.push_str(" stroke-linejoin=\"round\""),
        Join::Bevel => out.push_str(" stroke-linejoin=\"bevel\""),
    }
    let miter_limit = stroke.miter_limit.max(1.0);
    #[allow(clippy::float_cmp)]
    if miter_limit != DEFAULT_MITER_LIMIT && miter_limit.is_finite() {
        let _ = write!(out, " stroke-miterlimit=\"{}\"", ratio(miter_limit));
    }
    let lengths = &stroke.dash;
    let valid = lengths
        .iter()
        .all(|length| length.is_finite() && *length >= 0.0);
    if !lengths.is_empty() && valid && lengths.iter().sum::<f64>() > 0.0 {
        let dashes: Vec<String> = lengths
            .iter()
            .map(|length| mm(*length).to_string())
            .collect();
        let _ = write!(out, " stroke-dasharray=\"{}\"", dashes.join(" "));
        if stroke.dash_offset != 0.0 && stroke.dash_offset.is_finite() {
            let _ = write!(out, " stroke-dashoffset=\"{}\"", mm(stroke.dash_offset));
        }
    }
    out
}
