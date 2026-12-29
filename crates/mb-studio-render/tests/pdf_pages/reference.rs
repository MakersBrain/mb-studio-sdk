// SPDX-License-Identifier: AGPL-3.0-or-later
//! A render of a page scene for this test only, to hold poppler's render of
//! its PDF page to until story E4-18's `backend::raster` exists: the scene
//! written out as SVG, one SVG element for each of its items, and drawn by
//! resvg, which v5 draws placed SVGs with and whose tiny-skia story E4-18
//! is to draw with. It is not a backend: it reads what the corpus's scenes
//! hold and panics on a clip it does not write.
//!
//! - Each element's group is a `<g opacity>` at its alpha, as SVG
//!   composites a group once, and a placed SVG's own opacity another.
//! - Paints are SVG paints in user space: an axial gradient a
//!   `linearGradient`, a radial one a `radialGradient` of the unit circle
//!   mapped by its `gradientTransform`, a pattern its background colour and
//!   then a `pattern` of its tile.
//! - An image is drawn whole, through a data URL, where its crop places it,
//!   clipped to its target within its box, and smoothed where poppler
//!   smooths it, enlarged less than 4 times; bitmap text is a path of its
//!   dots, and a glyph run a path of its outlines.

use std::fmt::Write as _;

use base64::Engine as _;
use mb_studio_render::model::StudioDocument;
use mb_studio_render::scene::{
    Cap, Clip, Colour, FillRule, GlyphOutlines, Group, Image, Item, Join, PageScene, Paint,
    PathCommand, Rect, Shape, Spread, Stop, Stroke, Transform,
};
use mb_studio_render::store::ResourceStore;
use resvg::tiny_skia::{Color, Pixmap};

/// What the SVG reads its images and faces from.
pub struct Sources<'a> {
    pub document: &'a StudioDocument,
    pub store: Option<&'a ResourceStore>,
    /// The outlines of a glyph run's face, by its resource's SHA-256.
    pub face: &'a dyn Fn(&str) -> GlyphOutlines,
}

/// The scene's bleed box drawn on white at exactly `width` by `height`
/// pixels.
pub fn render(scene: &PageScene, sources: &Sources<'_>, width: u32, height: u32) -> Pixmap {
    let svg = svg(scene, sources, width, height);
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
        .unwrap_or_else(|error| panic!("the reference SVG does not parse: {error}"));
    let mut pixmap = Pixmap::new(width, height).unwrap();
    pixmap.fill(Color::WHITE);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap
}

/// The SVG of the scene.
pub fn svg(scene: &PageScene, sources: &Sources<'_>, width: u32, height: u32) -> String {
    let bleed = scene.bleed_box();
    let mut writer = Writer {
        sources,
        scene,
        scale: f64::from(width) / bleed.width,
        out: String::new(),
        next: 0,
    };
    writer.out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         width=\"{width}\" height=\"{height}\" viewBox=\"{} {} {} {}\" \
         preserveAspectRatio=\"none\">",
        bleed.x, bleed.y, bleed.width, bleed.height
    );
    if let Some(background) = &scene.background {
        let d = rect_d(bleed);
        writer.fill(&d, "nonzero", background);
    }
    for item in &scene.items {
        let alpha = first_alpha(item);
        match alpha {
            None | Some(0) => continue,
            Some(alpha) => {
                write!(writer.out, "<g opacity=\"{}\">", f64::from(alpha) / 1000.0).unwrap();
                writer.item(item);
                writer.out.push_str("</g>");
            }
        }
    }
    writer.out.push_str("</svg>");
    writer.out
}

fn first_alpha(item: &Item) -> Option<u16> {
    match item {
        Item::Shape(shape) => Some(shape.alpha),
        Item::Image(image) => Some(image.alpha),
        Item::GlyphRun(run) => Some(run.alpha),
        Item::BitmapText(text) => Some(text.alpha),
        Item::Group(group) => group.items.iter().find_map(first_alpha),
        _ => None,
    }
}

struct Writer<'a, 's> {
    sources: &'a Sources<'s>,
    scene: &'a PageScene,
    /// Device pixels per micrometre.
    scale: f64,
    out: String,
    next: usize,
}

fn colour(colour: &Colour) -> (String, f64) {
    let [red, green, blue, alpha] = colour.rgba;
    (
        format!("#{red:02x}{green:02x}{blue:02x}"),
        f64::from(alpha) / 255.0,
    )
}

fn path_d(commands: &[PathCommand]) -> String {
    let mut d = String::new();
    for command in commands {
        match command {
            PathCommand::MoveTo(to) => write!(d, "M{} {}", to.x, to.y),
            PathCommand::LineTo(to) => write!(d, "L{} {}", to.x, to.y),
            PathCommand::QuadTo(control, to) => {
                write!(d, "Q{} {} {} {}", control.x, control.y, to.x, to.y)
            }
            PathCommand::CubicTo(first, second, to) => write!(
                d,
                "C{} {} {} {} {} {}",
                first.x, first.y, second.x, second.y, to.x, to.y
            ),
            PathCommand::Close => write!(d, "Z"),
        }
        .unwrap();
    }
    d
}

fn rect_d(rect: Rect) -> String {
    format!(
        "M{} {}h{}v{}h{}Z",
        rect.x, rect.y, rect.width, rect.height, -rect.width
    )
}

fn rule(rule: FillRule) -> &'static str {
    match rule {
        FillRule::Nonzero => "nonzero",
        FillRule::Evenodd => "evenodd",
    }
}

fn stops(out: &mut String, stops: &[Stop]) {
    for stop in stops {
        let (fill, alpha) = colour(&stop.colour);
        write!(
            out,
            "<stop offset=\"{}\" stop-color=\"{fill}\" stop-opacity=\"{alpha}\"/>",
            f64::from(stop.offset) / 1000.0
        )
        .unwrap();
    }
}

fn spread(spread: Spread) -> &'static str {
    match spread {
        Spread::Pad => "pad",
        Spread::Reflect => "reflect",
        Spread::Repeat => "repeat",
    }
}

impl Writer<'_, '_> {
    fn id(&mut self) -> String {
        self.next += 1;
        format!("r{}", self.next)
    }

    /// The SVG paints of `paint`, bottom first, each with its opacity.
    fn paints(&mut self, paint: &Paint) -> Vec<(String, f64)> {
        match paint {
            Paint::Solid { colour: solid } => vec![colour(solid)],
            Paint::Axial {
                start,
                end,
                stops: gradient,
                spread: method,
            } => {
                let id = self.id();
                write!(
                    self.out,
                    "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" \
                     y1=\"{}\" x2=\"{}\" y2=\"{}\" spreadMethod=\"{}\">",
                    start.x,
                    start.y,
                    end.x,
                    end.y,
                    spread(*method)
                )
                .unwrap();
                stops(&mut self.out, gradient);
                self.out.push_str("</linearGradient>");
                vec![(format!("url(#{id})"), 1.0)]
            }
            Paint::Elliptical {
                centre,
                radius_x,
                radius_y,
                focus,
                stops: gradient,
                spread: method,
            } => {
                let determinant = radius_x.x * radius_y.y - radius_y.x * radius_x.y;
                let (dx, dy) = (focus.x - centre.x, focus.y - centre.y);
                let fx = (radius_y.y * dx - radius_y.x * dy) / determinant;
                let fy = (radius_x.x * dy - radius_x.y * dx) / determinant;
                let id = self.id();
                write!(
                    self.out,
                    "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" \
                     cy=\"0\" r=\"1\" fx=\"{fx}\" fy=\"{fy}\" spreadMethod=\"{}\" \
                     gradientTransform=\"matrix({} {} {} {} {} {})\">",
                    spread(*method),
                    radius_x.x,
                    radius_x.y,
                    radius_y.x,
                    radius_y.y,
                    centre.x,
                    centre.y
                )
                .unwrap();
                stops(&mut self.out, gradient);
                self.out.push_str("</radialGradient>");
                vec![(format!("url(#{id})"), 1.0)]
            }
            Paint::Pattern {
                foreground,
                background,
                tile,
                ..
            } => {
                let id = self.id();
                let (fill, alpha) = colour(foreground);
                write!(
                    self.out,
                    "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" \
                     width=\"{}\" height=\"{}\"><path d=\"{}\" fill=\"{fill}\"/></pattern>",
                    tile.origin.x,
                    tile.origin.y,
                    tile.size,
                    tile.size,
                    path_d(&tile.marks)
                )
                .unwrap();
                vec![colour(background), (format!("url(#{id})"), alpha)]
            }
            _ => panic!("a paint the reference does not write"),
        }
    }

    fn fill(&mut self, d: &str, fill_rule: &str, paint: &Paint) {
        for (fill, opacity) in self.paints(paint) {
            write!(
                self.out,
                "<path d=\"{d}\" fill=\"{fill}\" fill-opacity=\"{opacity}\" \
                 fill-rule=\"{fill_rule}\"/>"
            )
            .unwrap();
        }
    }

    fn stroke(&mut self, d: &str, stroke: &Stroke) {
        let cap = match stroke.cap {
            Cap::Butt => "butt",
            Cap::Round => "round",
            Cap::Square => "square",
        };
        let join = match stroke.join {
            Join::Miter => "miter",
            Join::Round => "round",
            Join::Bevel => "bevel",
        };
        let dash = if stroke.dash.is_empty() {
            "none".to_owned()
        } else {
            stroke
                .dash
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (paint, opacity) in self.paints(&stroke.paint) {
            write!(
                self.out,
                "<path d=\"{d}\" fill=\"none\" stroke=\"{paint}\" stroke-opacity=\"{opacity}\" \
                 stroke-width=\"{}\" stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\" \
                 stroke-miterlimit=\"{}\" stroke-dasharray=\"{dash}\" \
                 stroke-dashoffset=\"{}\"/>",
                stroke.width,
                stroke.miter_limit.max(1.0),
                stroke.dash_offset
            )
            .unwrap();
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Shape(shape) => self.shape(shape),
            Item::Image(image) => self.image(image),
            Item::GlyphRun(run) => {
                let outlines = (self.sources.face)(&run.font);
                let d = path_d(&outlines.run(run));
                let (fill, alpha) = colour(&run.colour);
                write!(
                    self.out,
                    "<path d=\"{d}\" fill=\"{fill}\" fill-opacity=\"{alpha}\"/>"
                )
                .unwrap();
            }
            Item::BitmapText(text) => {
                let mut d = String::new();
                for rect in text.rectangles() {
                    d.push_str(&rect_d(Rect {
                        x: rect.x as f64 * text.dot,
                        y: rect.y as f64 * text.dot,
                        width: rect.width as f64 * text.dot,
                        height: rect.height as f64 * text.dot,
                    }));
                }
                let (fill, alpha) = colour(&text.colour);
                write!(
                    self.out,
                    "<path d=\"{d}\" fill=\"{fill}\" fill-opacity=\"{alpha}\"/>"
                )
                .unwrap();
            }
            Item::Group(group) => self.group(group),
            _ => panic!("an item the reference does not write"),
        }
    }

    fn shape(&mut self, shape: &Shape) {
        let d = path_d(&shape.outline());
        if let Some(paint) = &shape.fill {
            self.fill(&d, rule(shape.fill_rule()), paint);
        }
        if let Some(stroke) = &shape.stroke {
            self.stroke(&d, stroke);
        }
    }

    /// A clip path of `clip`'s shapes: a rectangle, a path, or the union of
    /// either.
    fn clip_path(&mut self, clip: &Clip) -> String {
        let id = self.id();
        let mut shapes = String::new();
        let mut add = |clip: &Clip| match clip {
            Clip::Rect(rect) => {
                write!(shapes, "<path d=\"{}\"/>", rect_d(*rect)).unwrap();
            }
            Clip::Path {
                commands,
                fill_rule,
            } => {
                write!(
                    shapes,
                    "<path d=\"{}\" clip-rule=\"{}\"/>",
                    path_d(commands),
                    rule(*fill_rule)
                )
                .unwrap();
            }
            _ => panic!("a clip the reference does not write"),
        };
        match clip {
            Clip::Union { clips } => clips.iter().for_each(&mut add),
            other => add(other),
        }
        write!(
            self.out,
            "<clipPath id=\"{id}\" clipPathUnits=\"userSpaceOnUse\">{shapes}</clipPath>"
        )
        .unwrap();
        id
    }

    fn group(&mut self, group: &Group) {
        let mut open = 0;
        let mut attributes = String::new();
        match group.transform {
            Some(Transform::Rotate {
                millidegrees,
                centre,
            }) => write!(
                attributes,
                " transform=\"rotate({} {} {})\"",
                millidegrees as f64 / 1000.0,
                centre.x,
                centre.y
            )
            .unwrap(),
            Some(Transform::Matrix { a, b, c, d, e, f }) => {
                write!(attributes, " transform=\"matrix({a} {b} {c} {d} {e} {f})\"").unwrap();
            }
            Some(_) => panic!("a transform the reference does not write"),
            None => {}
        }
        write!(self.out, "<g{attributes}>").unwrap();
        open += 1;
        let clips: Vec<&Clip> = match &group.clip {
            Some(Clip::Intersection { clips }) => clips.iter().collect(),
            Some(clip) => vec![clip],
            None => Vec::new(),
        };
        for clip in clips {
            let id = self.clip_path(clip);
            write!(self.out, "<g clip-path=\"url(#{id})\">").unwrap();
            open += 1;
        }
        if let Some(opacity) = group.opacity {
            write!(self.out, "<g opacity=\"{}\">", f64::from(opacity) / 1000.0).unwrap();
            open += 1;
        }
        for item in &group.items {
            self.item(item);
        }
        for _ in 0..open {
            self.out.push_str("</g>");
        }
    }

    fn image(&mut self, image: &Image) {
        let (media_type, data) = match self
            .scene
            .embedded
            .iter()
            .find(|embedded| embedded.sha256 == image.resource)
        {
            Some(embedded) => (embedded.media_type.clone(), embedded.data_base64.clone()),
            None => {
                let resource = self
                    .sources
                    .document
                    .resources
                    .iter()
                    .find(|resource| resource.sha256.as_str() == image.resource)
                    .unwrap();
                let data = match self
                    .sources
                    .store
                    .and_then(|store| store.get(resource.sha256.as_str()))
                {
                    Some(stored) => {
                        base64::engine::general_purpose::STANDARD.encode(&*stored.bytes)
                    }
                    None => resource.data_base64.clone().unwrap(),
                };
                (resource.media_type.as_str().to_owned(), data)
            }
        };
        let (source, target, bounds) = (image.source, image.target, image.bounds);
        let scale_x = target.width / source.width;
        let scale_y = target.height / source.height;
        let left = target.x.max(bounds.x);
        let top = target.y.max(bounds.y);
        let right = (target.x + target.width).min(bounds.x + bounds.width);
        let bottom = (target.y + target.height).min(bounds.y + bounds.height);
        let clip = self.clip_path(&Clip::Rect(Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }));
        // poppler smooths an image it draws at less than 4 device pixels to
        // its pixel across and down (Splash's
        // `isImageInterpolationRequired`), whatever its `/Interpolate`.
        let device_width = (f64::from(image.pixels.width) * scale_x * self.scale) as u64;
        let device_height = (f64::from(image.pixels.height) * scale_y * self.scale) as u64;
        let enlarged = device_width / u64::from(image.pixels.width) >= 4
            || device_height / u64::from(image.pixels.height) >= 4;
        let rendering = if enlarged { "optimizeSpeed" } else { "smooth" };
        write!(
            self.out,
            "<g clip-path=\"url(#{clip})\"><image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" \
             preserveAspectRatio=\"none\" image-rendering=\"{rendering}\" \
             xlink:href=\"data:{media_type};base64,{data}\"/></g>",
            target.x - source.x * scale_x,
            target.y - source.y * scale_y,
            f64::from(image.pixels.width) * scale_x,
            f64::from(image.pixels.height) * scale_y,
        )
        .unwrap();
    }
}
