// SPDX-License-Identifier: AGPL-3.0-or-later
//! A text frame's items (story E4-12): its story laid out in the frame by
//! story E4-10's [`layout_frame`], and each line the frame keeps drawn as
//! glyph runs in its runs' colours, slanted where a run is italic in an
//! upright face, and underlined where a run is underlined. A frame whose
//! story mixes the bitmap face with an outline face draws its runs in the
//! bitmap face as story E4-11's [`BitmapText`](crate::scene::BitmapText) items, in whole dots, among
//! its glyph runs, in the order of the line (story E4-51). A frame set
//! along a path is laid out on one line by [`layout_on_path`] and each of
//! its characters placed along the path and turned to its tangent (story
//! E4-13).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use read_fonts::{FontRef, TableProvider};

use super::{
    Builder, FrameBoxes, Inherited, common, coordinate, micrometres, path_commands, point,
};
use crate::layout::{
    AlongPath, BitmapCells, FontSources, FrameContext, FrameLayout, Line, PathCharacter,
    PathLayout, PlacedParagraph, TextEngine, TextFrame, layout_frame, layout_on_path,
};
use crate::model::generated::{FontStyle, TextOnPath};
use crate::model::{Element, Story};
use crate::scene::SceneOptions;
use crate::scene::bitmap::Cells;
use crate::scene::error::{SceneError, SceneErrorCode};
use crate::scene::paint::sin_cos;
use crate::scene::types::{
    BitmapCell, Colour, DotRect, FillRule, Geometry, Glyph, GlyphRun, Item, Paint, PathCommand,
    Point, Rect, Shape,
};
use crate::scene::walk::PathWalk;
use crate::store::ResourceStore;

/// How far a run set italic in a face whose `style` is `normal` is slanted,
/// in permille of the height above the baseline: v5's synthetic italic,
/// 12 degrees, as browsers slant (`v5/render.rs`, `SLANT_PERMILLE`).
const SLANT_PERMILLE: u16 = 213;

/// The underline of a face without a `post` table, in ems, as v5 draws it:
/// its top a tenth of the em below the baseline, a twentieth of the em
/// thick (`v5/render.rs`, `draw_embedded_line`).
const FALLBACK_UNDERLINE: Underline = Underline {
    offset: 0.1,
    thickness: 0.05,
};

/// What lays a page's text frames out: the engine the scene was given, or
/// one of its own, made when the first frame needs it, and where the fonts'
/// bytes are.
pub(super) struct Text<'d> {
    shared: Option<&'d RefCell<TextEngine>>,
    own: Option<TextEngine>,
    store: Option<&'d ResourceStore>,
}

impl<'d> Text<'d> {
    pub(super) fn new(options: &SceneOptions<'d>) -> Self {
        Self {
            shared: options.text,
            own: None,
            store: options.store,
        }
    }

    /// Runs `work` with the engine the scene was given, unless it is
    /// borrowed, else with the scene's own.
    fn with<R>(&mut self, work: impl FnOnce(&mut TextEngine) -> R) -> R {
        if let Some(shared) = self.shared
            && let Ok(mut engine) = shared.try_borrow_mut()
        {
            return work(&mut engine);
        }
        work(self.own.get_or_insert_with(TextEngine::new))
    }
}

/// A face's underline, in ems: from the baseline down to the rule's top,
/// and the rule's thickness.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Underline {
    offset: f64,
    thickness: f64,
}

/// The underline of the face `sfnt`, from its `post` table, as v5 reads it
/// (`v5/render.rs`, `draw_embedded_line`): `underlinePosition`, the rule's
/// top above the baseline, and `underlineThickness`, in its em's units.
/// Without a `post` table, [`FALLBACK_UNDERLINE`]; a thickness of 0 or less
/// is its thickness too, so that a rule is drawn.
fn underline(sfnt: &[u8]) -> Underline {
    let Ok(font) = FontRef::new(sfnt) else {
        return FALLBACK_UNDERLINE;
    };
    let Some(units) = font
        .head()
        .ok()
        .map(|head| f64::from(head.units_per_em()))
        .filter(|units| *units > 0.0)
    else {
        return FALLBACK_UNDERLINE;
    };
    let Ok(post) = font.post() else {
        return FALLBACK_UNDERLINE;
    };
    let thickness = f64::from(post.underline_thickness().to_i16());
    Underline {
        offset: -f64::from(post.underline_position().to_i16()) / units,
        thickness: if thickness > 0.0 {
            thickness / units
        } else {
            FALLBACK_UNDERLINE.thickness
        },
    }
}

/// How a run is drawn: what the layout leaves to the scene.
struct Style {
    colour: Colour,
    /// [`SLANT_PERMILLE`] or 0.
    slant: u16,
    underline: bool,
}

/// What every line of a frame is drawn with.
struct Frame<'a> {
    story: &'a Story,
    /// The story's text as it is laid out: its own, or, along a path, with
    /// its line feeds, carriage returns, tabs and line and paragraph
    /// separators spaces.
    text: &'a str,
    /// The x of the content box's left edge on the page.
    left: f64,
    /// The y of the story's top on the page.
    top: f64,
    alpha: u16,
    /// One dot, in micrometres, in a scene with a dpi.
    dot: Option<f64>,
    underlines: &'a HashMap<Arc<str>, Underline>,
    at: Option<usize>,
    /// For a story that mixes the bitmap face with an outline face, its
    /// cells, what they are drawn on, their dpi, and the story's top below
    /// the content box's top, in micrometres (story E4-51).
    bitmap: Option<Bitmap<'a>>,
}

/// What the runs in the bitmap face of a frame that mixes it with an
/// outline face are drawn with (story E4-51).
struct Bitmap<'a> {
    cells: &'a BitmapCells,
    on: &'a Cells,
    dpi: u16,
    top: f32,
}

impl Bitmap<'_> {
    /// `micrometres` from the content box's edge, which the layout keeps on
    /// whole dots for text in the face, in dots.
    #[allow(clippy::cast_possible_truncation)]
    fn dots(&self, micrometres: f32) -> i64 {
        (f64::from(micrometres) * f64::from(self.dpi) / 25_400.0).round() as i64
    }
}

/// What a line draws, in its order: one of its glyph runs, by its index in
/// the line's, or its clusters in the bitmap face of one run, by their
/// range in the paragraph's.
#[derive(Debug, Clone)]
enum Part {
    Glyphs(usize),
    Cells(std::ops::Range<usize>),
}

impl Builder<'_> {
    /// The items of the text frame `element`, the element at `index`, in
    /// `bounds`, at `alpha`: each line it keeps (story E4-10's
    /// [`FrameLayout::lines`]), each glyph run of a line one [`GlyphRun`],
    /// preceded by its underline, as CSS paints an underline under its text.
    ///
    /// A story that mixes the bitmap face with an outline face is laid out
    /// at the scene's dpi, or without one at decision 20's, and each run of
    /// a line in the bitmap face drawn as one
    /// [`BitmapText`](crate::scene::BitmapText) on the dots of
    /// that dpi, among the line's glyph runs in its order, its cells placed
    /// from `boxes`' content box on dots and clipped to its frame's box on
    /// dots, as story E4-11 draws a frame all in the face (story E4-51).
    ///
    /// A story that names no story of the document is
    /// [`SceneErrorCode::Reference`]; one that cannot be laid out, the
    /// layout's error ([`SceneErrorCode::Layout`]). A story all in the
    /// bitmap face never comes here: the builder's own arm draws it in whole
    /// dots (story E4-11).
    pub(super) fn text_frame(
        &mut self,
        index: usize,
        element: &Element,
        boxes: &FrameBoxes,
        alpha: u16,
    ) -> Result<Vec<Item>, SceneError> {
        let bounds = boxes.frame.bounds;
        let at = Some(index);
        let (Some(frame), Element::Text { story, .. }) = (TextFrame::of(element), element) else {
            return Ok(Vec::new());
        };
        let document = self.document;
        let story = document
            .stories
            .iter()
            .find(|candidate| candidate.id == *story)
            .ok_or(self.error(SceneErrorCode::Reference, at))?;
        let sources = FontSources {
            store: self.text.store,
            resources: &document.resources,
        };
        let dpi = self.dpi.unwrap_or(self.bitmap_dpi);
        let laid = self.text.with(|engine| {
            let laid = layout_frame(
                &frame,
                story,
                &document.fonts,
                &mut FrameContext {
                    engine,
                    sources,
                    scale: None,
                    // Only a story with text in the bitmap face reads it: one
                    // that mixes it with an outline face (story E4-51), as a
                    // story all in it is drawn by the builder's own arm.
                    dpi: Some(dpi),
                },
            )?;
            let faces = underlines(engine, &laid.story.paragraphs);
            Ok((laid, faces))
        });
        let (laid, underlines): (FrameLayout, _) = match laid {
            Ok(laid) => laid,
            Err(error) => {
                let code = SceneErrorCode::Layout(error);
                return if code.is_pending() {
                    self.pending(index, code)
                } else {
                    Err(self.error(code, at))
                };
            }
        };
        let cells = match &laid.bitmap {
            Some(_) => Some(
                Cells::new(&boxes.frame, &boxes.content, laid.clipped, &boxes.page, dpi)
                    .map_err(|code| self.error(code, at))?,
            ),
            None => None,
        };
        let place = Frame {
            story,
            text: story.text.as_str(),
            left: bounds.x + f64::from(laid.content.x),
            top: bounds.y + f64::from(laid.content.y) + f64::from(laid.top),
            alpha,
            dot: self.dpi.map(|dpi| 25_400.0 / f64::from(dpi)),
            underlines: &underlines,
            at,
            bitmap: laid
                .bitmap
                .as_ref()
                .zip(cells.as_ref())
                .map(|(cells, on)| Bitmap {
                    cells,
                    on,
                    dpi,
                    top: laid.top,
                }),
        };
        let mut items = Vec::new();
        // The lines the frame keeps ([`FrameLayout::lines`]), each with the
        // index of its paragraph, whose cells the layout keeps by it.
        let mut kept = laid.kept;
        'lines: for (index, paragraph) in laid.story.paragraphs.iter().enumerate() {
            for line in &paragraph.layout.lines {
                if kept == 0 {
                    break 'lines;
                }
                kept -= 1;
                self.text_line(&place, paragraph, index, line, &mut items)?;
            }
        }
        Ok(items)
    }

    /// The items of `line`, of `paragraph`, the story's paragraph `index`,
    /// added to `items`: its glyph runs and, in a story that mixes the bitmap
    /// face with an outline face, its runs in the bitmap face, in the line's
    /// order.
    fn text_line(
        &self,
        frame: &Frame<'_>,
        paragraph: &PlacedParagraph,
        index: usize,
        line: &Line,
        items: &mut Vec<Item>,
    ) -> Result<(), SceneError> {
        let out_of_range = self.error(SceneErrorCode::OutOfRange, frame.at);
        let layout = &paragraph.layout;
        let text = frame.text;
        // The story's text from the paragraph's start: the layout's offsets
        // count from there. The layout lays out each extra soft hyphen as a
        // character of the same length (story E4-09), so its offsets are the
        // story's.
        let start = paragraph.start.byte as usize;
        let slice = |from: u32, to: u32| text.get(start + from as usize..start + to as usize);
        let runs = &layout.glyph_runs[line.glyph_runs.start as usize..line.glyph_runs.end as usize];
        let clusters = &layout.clusters[line.clusters.start as usize..line.clusters.end as usize];
        let groups = frame.bitmap.as_ref().map_or_else(Vec::new, |bitmap| {
            cell_groups(paragraph, line, bitmap.cells)
        });
        let (parts, ranges) = line_parts(paragraph, line, &groups);
        let baseline = frame.top + f64::from(paragraph.top) + f64::from(line.baseline);
        for (part, &(from, to)) in parts.iter().zip(&ranges) {
            let run = match part {
                Part::Glyphs(run) => &runs[*run],
                Part::Cells(clusters) => {
                    if let Some(bitmap) = &frame.bitmap {
                        self.line_cells(frame, bitmap, paragraph, index, line, clusters, items)?;
                    }
                    continue;
                }
            };
            let span = &layout.spans[run.span as usize];
            let style = self.text_style(frame.story, paragraph.run(run.span), frame.at)?;
            let mut glyphs = Vec::new();
            for glyph in &layout.glyphs[run.glyphs.start as usize..run.glyphs.end as usize] {
                let cluster = &layout.clusters[glyph.cluster as usize];
                // A control character, such as a tab, which the face draws
                // as its `.notdef` and the canvas as blank space, draws
                // nothing.
                let character = slice(cluster.text.start.byte, cluster.text.end.byte);
                if character
                    .is_some_and(|text| !text.is_empty() && text.chars().all(char::is_control))
                {
                    continue;
                }
                glyphs.push(Glyph {
                    id: glyph.id,
                    x: coordinate(frame.left + f64::from(glyph.x)).ok_or(out_of_range)?,
                    y: coordinate(frame.top + f64::from(paragraph.top) + f64::from(glyph.y))
                        .ok_or(out_of_range)?,
                    cluster: cluster.text.start.byte.saturating_sub(from),
                    rotation: 0,
                });
            }
            let run_text = slice(from, to).unwrap_or_default();
            if glyphs.is_empty() && run_text.is_empty() {
                continue;
            }
            if style.underline {
                // The run's clusters on the line, cut at the line's width:
                // the spaces a line ends with where it wraps hang past it
                // and are left out, those that end a paragraph are in it.
                let (left, right) = clusters
                    .iter()
                    .filter(|cluster| (from..to).contains(&cluster.text.start.byte))
                    .fold(
                        (f32::INFINITY, f32::NEG_INFINITY),
                        |(left, right), cluster| {
                            (left.min(cluster.x), right.max(cluster.x + cluster.advance))
                        },
                    );
                let left = left.max(line.x);
                let right = right.min(line.x + line.width);
                if left < right {
                    let size = f64::from(span.size);
                    let rule = frame
                        .underlines
                        .get(&span.face)
                        .copied()
                        .unwrap_or(FALLBACK_UNDERLINE);
                    let thickness = rule.thickness * size;
                    let thickness = frame.dot.map_or(thickness, |dot| thickness.max(dot));
                    let x = coordinate(frame.left + f64::from(left)).ok_or(out_of_range)?;
                    let y = coordinate(baseline + rule.offset * size).ok_or(out_of_range)?;
                    let end = coordinate(frame.left + f64::from(right)).ok_or(out_of_range)?;
                    items.push(Item::Shape(Shape {
                        bounds: Rect {
                            x,
                            y,
                            width: coordinate(end - x).ok_or(out_of_range)?,
                            height: coordinate(thickness).ok_or(out_of_range)?,
                        },
                        geometry: Geometry::Rect { radius: 0.0 },
                        fill: Some(Paint::Solid {
                            colour: style.colour.clone(),
                        }),
                        stroke: None,
                        alpha: frame.alpha,
                    }));
                }
            }
            items.push(Item::GlyphRun(GlyphRun {
                font: span.face.to_string(),
                size: coordinate(f64::from(span.size)).ok_or(out_of_range)?,
                colour: style.colour,
                slant: style.slant,
                glyphs,
                text: run_text.to_owned(),
                alpha: frame.alpha,
            }));
        }
        Ok(())
    }

    /// The cells of `clusters`, of `line`, of `paragraph`, the story's
    /// paragraph `index`, clusters of one run in the bitmap face, added to
    /// `items` as story E4-11 draws them (story E4-51): each cell standing on
    /// the line's baseline, which the layout keeps on whole dots of the
    /// content box, as it keeps each cell's left edge, a cell that lights no
    /// dot left out, and an underlined run's rule `scale` dots thick from
    /// the baseline down, across every cell. One
    /// [`BitmapText`](crate::scene::BitmapText) goes on with
    /// the one before it, when it ends the items and has its colour, scale
    /// and slant.
    #[allow(clippy::too_many_arguments)]
    fn line_cells(
        &self,
        frame: &Frame<'_>,
        bitmap: &Bitmap<'_>,
        paragraph: &PlacedParagraph,
        index: usize,
        line: &Line,
        clusters: &std::ops::Range<usize>,
        items: &mut Vec<Item>,
    ) -> Result<(), SceneError> {
        let layout = &paragraph.layout;
        let Some(first) = layout.clusters.get(clusters.start) else {
            return Ok(());
        };
        let run = paragraph.run(first.span);
        let Some(style) = bitmap.cells.runs.get(run.unwrap_or(0)).copied().flatten() else {
            return Ok(());
        };
        let colour = self.text_style(frame.story, run, frame.at)?.colour;
        let rows = bitmap.cells.cells.get(index);
        let content = &bitmap.on.content;
        let baseline = content
            .y
            .saturating_add(bitmap.dots(bitmap.top + paragraph.top + line.baseline));
        let scale = i64::from(style.scale);
        let top = baseline.saturating_sub(crate::bitmap::GLYPH.saturating_mul(scale));
        let left = content.x.saturating_add(bitmap.dots(first.x));
        let mut cells = Vec::new();
        for (at, cluster) in clusters.clone().zip(&layout.clusters[clusters.clone()]) {
            let Some(rows) = rows.and_then(|rows| rows.get(at)).copied().flatten() else {
                continue;
            };
            if rows.iter().all(|bits| *bits == 0) {
                continue;
            }
            cells.push(BitmapCell {
                x: content.x.saturating_add(bitmap.dots(cluster.x)),
                y: top,
                rows,
            });
        }
        let count = i64::try_from(clusters.len()).unwrap_or(i64::MAX);
        let rules = match style.underline {
            Some(thickness) => vec![DotRect {
                x: left,
                y: baseline,
                width: style.advance.saturating_mul(count),
                height: i64::from(thickness),
            }],
            None => Vec::new(),
        };
        let Some(text) = bitmap
            .on
            .item(cells, rules, style.scale, style.slant, colour, frame.alpha)
            .map_err(|code| self.error(code, frame.at))?
        else {
            return Ok(());
        };
        match items.last_mut() {
            Some(Item::BitmapText(last))
                if last.colour == text.colour
                    && last.scale == text.scale
                    && last.slant == text.slant =>
            {
                last.cells.extend(text.cells);
                last.rules.extend(text.rules);
            }
            _ => items.push(Item::BitmapText(text)),
        }
        Ok(())
    }

    /// How the story's run `run`, or its defaults when it has no runs, is
    /// drawn: its colour, black when neither the run nor the defaults give
    /// one; slanted when it is italic in a face whose `style` is `normal`
    /// (a document italic face is the face the run names, drawn as it is);
    /// and whether it is underlined. A run's own value wins over the
    /// defaults'.
    fn text_style(
        &self,
        story: &Story,
        run: Option<usize>,
        at: Option<usize>,
    ) -> Result<Style, SceneError> {
        let defaults = &story.defaults;
        let run = run.and_then(|run| story.runs.get(run));
        let colour = match run
            .and_then(|run| run.color.as_ref())
            .or(defaults.color.as_ref())
        {
            Some(colour) => self.colour(colour, at)?,
            None => Colour {
                rgba: [0, 0, 0, 255],
                spot: None,
            },
        };
        let italic = run
            .and_then(|run| run.italic)
            .or(defaults.italic)
            .unwrap_or(false);
        let underline = run
            .and_then(|run| run.underline)
            .or(defaults.underline)
            .unwrap_or(false);
        let font = run
            .and_then(|run| run.font.as_ref())
            .unwrap_or(&defaults.font);
        let upright = self
            .document
            .fonts
            .iter()
            .find(|candidate| candidate.id == *font)
            .is_none_or(|font| font.style == FontStyle::Normal);
        Ok(Style {
            colour,
            slant: if italic && upright { SLANT_PERMILLE } else { 0 },
            underline,
        })
    }
}

/// The path a frame is set along, measured, as it lies on the page.
struct Along {
    walk: PathWalk,
    /// The path's rotation, in millidegrees from 0 to 359,999, its sine and
    /// cosine, and the centre of its box, which it turns about.
    turn: i64,
    sin: f64,
    cos: f64,
    centre: Point,
}

impl Along {
    /// The point `distance` along the path, on the page, and the angle of
    /// its tangent there, in millidegrees clockwise from 0 to 359,999: the
    /// path's own, turned with it.
    fn at(&self, distance: f64) -> Option<(Point, i64)> {
        let tangent = self.walk.at(distance)?;
        let angle = millidegrees(tangent.x, tangent.y);
        if self.turn == 0 {
            return Some((tangent.point, angle));
        }
        let (x, y) = (
            tangent.point.x - self.centre.x,
            tangent.point.y - self.centre.y,
        );
        let point = Point {
            x: self.centre.x + x * self.cos - y * self.sin,
            y: self.centre.y + x * self.sin + y * self.cos,
        };
        Some((point, (angle + self.turn).rem_euclid(360_000)))
    }
}

/// The angle of the vector (`x`, `y`) in whole millidegrees, clockwise on
/// the page from the x axis, from 0 to 359,999, with libm's arctangent, so
/// that a native build and the WebAssembly engine turn a glyph alike.
fn millidegrees(x: f64, y: f64) -> i64 {
    let degrees = libm::atan2(y, x).to_degrees();
    // Within plus or minus 180,000, far inside i64.
    #[allow(clippy::cast_possible_truncation)]
    let rounded = (degrees * 1000.0).round() as i64;
    rounded.rem_euclid(360_000)
}

/// Where a character set along a path lands: its left edge on its baseline
/// on the page, and its angle, its sine and its cosine.
#[derive(Debug, Clone, Copy)]
struct Landed {
    x: f64,
    y: f64,
    angle: i64,
    sin: f64,
    cos: f64,
    /// The character's x and advance in its paragraph's layout.
    left: f32,
    advance: f64,
}

impl Landed {
    /// The point `along` micrometres along the character's baseline from its
    /// left edge and `down` below it.
    fn point(&self, along: f64, down: f64) -> (f64, f64) {
        (
            self.x + along * self.cos - down * self.sin,
            self.y + along * self.sin + down * self.cos,
        )
    }
}

impl<'d> Builder<'d> {
    /// The items of the text frame `element`, the element at `index` drawn
    /// from `origin`, at `alpha`, set along the path `along` names (story
    /// E4-13): its story laid out on one line by [`layout_on_path`], each
    /// character placed along the path from the frame's offset by the
    /// middle of its advance, turned to the path's tangent there, and left
    /// out when its middle lies past the path's end. Each glyph run of the
    /// line is one [`GlyphRun`], its glyphs each turned by its character's
    /// angle ([`Glyph::rotation`]), preceded by its underline, one
    /// quadrilateral along each of its characters' advances, as Chromium
    /// draws a `textPath`'s underline.
    ///
    /// The path is the element of the page `along.element` names, drawn
    /// from the frame's own origin when both lie in the same zone, so that
    /// a zone's clone of the frame follows the clone of the path; else from
    /// its own zone's origin, or the page's. A story or a path that names
    /// nothing, or a path that is not a path element, is
    /// [`SceneErrorCode::Reference`].
    pub(super) fn text_on_path(
        &mut self,
        index: usize,
        element: &Element,
        along: &TextOnPath,
        origin: [i64; 2],
        alpha: u16,
    ) -> Result<Vec<Item>, SceneError> {
        let at = Some(index);
        let Element::Text { story, .. } = element else {
            return Ok(Vec::new());
        };
        let document = self.document;
        let story = document
            .stories
            .iter()
            .find(|candidate| candidate.id == *story)
            .ok_or(self.error(SceneErrorCode::Reference, at))?;
        let path = self.text_path(index, along, origin)?;
        let sources = FontSources {
            store: self.text.store,
            resources: &document.resources,
        };
        let request = AlongPath {
            length: path.walk.length(),
            offset: u16::try_from(along.offset.0.clamp(0, 1000)).unwrap_or(1000),
        };
        let laid = self.text.with(|engine| {
            let laid = layout_on_path(
                story,
                &document.fonts,
                &mut FrameContext {
                    engine,
                    sources,
                    scale: None,
                    // Read by no story here: one with a run in the bitmap face
                    // is set straight in its frame (E1 decision T8).
                    dpi: self.dpi,
                },
                request,
            )?;
            let faces = underlines(engine, &laid.story.paragraphs);
            Ok((laid, faces))
        });
        let (laid, underlines): (PathLayout, _) = match laid {
            Ok(laid) => laid,
            Err(error) => {
                let code = SceneErrorCode::Layout(error);
                return if code.is_pending() {
                    self.pending(index, code)
                } else {
                    Err(self.error(code, at))
                };
            }
        };
        let frame = Frame {
            story,
            text: &laid.text,
            left: 0.0,
            top: 0.0,
            alpha,
            dot: self.dpi.map(|dpi| 25_400.0 / f64::from(dpi)),
            underlines: &underlines,
            at,
            // Along a path, no run is in the bitmap face: such a story is
            // set straight in its box.
            bitmap: None,
        };
        let mut items = Vec::new();
        let mut characters = laid.characters.as_slice();
        for (paragraph_index, paragraph) in laid.story.paragraphs.iter().enumerate() {
            for (line_index, line) in paragraph.layout.lines.iter().enumerate() {
                let count = characters
                    .iter()
                    .take_while(|character| {
                        (character.paragraph, character.line) == (paragraph_index, line_index)
                    })
                    .count();
                let (own, rest) = characters.split_at(count);
                characters = rest;
                self.path_line(&frame, &path, paragraph, line, own, &mut items)?;
            }
        }
        Ok(items)
    }

    /// The path `along` names, measured, for the frame at `index` drawn from
    /// `origin` (see [`Self::text_on_path`]).
    fn text_path(
        &mut self,
        index: usize,
        along: &TextOnPath,
        origin: [i64; 2],
    ) -> Result<Along, SceneError> {
        let at = Some(index);
        let reference = self.error(SceneErrorCode::Reference, at);
        let out_of_range = self.error(SceneErrorCode::OutOfRange, at);
        let page = self.page;
        let target = page
            .elements
            .iter()
            .position(|candidate| common(candidate).id == along.element.as_str())
            .ok_or(reference)?;
        let Element::Path {
            commands,
            transform,
            ..
        } = &page.elements[target]
        else {
            return Err(reference);
        };
        let (zone, path_zone) = (self.zone_of(index), self.zone_of(target));
        let origin = if path_zone == zone {
            origin
        } else {
            match path_zone {
                None => [0, 0],
                Some(zone) => {
                    let zone = &page.zones[*self.zones.get(zone).ok_or(reference)?];
                    [zone.bounds.x.0, zone.bounds.y.0]
                }
            }
        };
        let bounds = Rect {
            x: micrometres(i128::from(origin[0]) + i128::from(transform.x.0))
                .ok_or(out_of_range)?,
            y: micrometres(i128::from(origin[1]) + i128::from(transform.y.0))
                .ok_or(out_of_range)?,
            width: micrometres(transform.width.0.get()).ok_or(out_of_range)?,
            height: micrometres(transform.height.0.get()).ok_or(out_of_range)?,
        };
        let commands = path_commands(commands, bounds).ok_or(out_of_range)?;
        let turn = transform.rotation.0.rem_euclid(360_000);
        let (sin, cos) = sin_cos(turn);
        Ok(Along {
            walk: PathWalk::new(&commands),
            turn,
            sin,
            cos,
            centre: bounds.centre(),
        })
    }

    /// The zone of the element at `index`: its own, else its nearest
    /// group's.
    fn zone_of(&mut self, index: usize) -> Option<&'d str> {
        let above = match self.up[index] {
            Some(group) => self.inherited(group),
            None => Inherited::PAGE,
        };
        above.within(&common(&self.page.elements[index])).zone
    }

    /// The items of `line`, of `paragraph`, whose characters are
    /// `characters`, set along `path`, added to `items`.
    fn path_line(
        &self,
        frame: &Frame<'_>,
        path: &Along,
        paragraph: &PlacedParagraph,
        line: &Line,
        characters: &[PathCharacter],
        items: &mut Vec<Item>,
    ) -> Result<(), SceneError> {
        let out_of_range = self.error(SceneErrorCode::OutOfRange, frame.at);
        let layout = &paragraph.layout;
        let text = frame.text;
        let start = paragraph.start.byte as usize;
        let slice = |from: u32, to: u32| text.get(start + from as usize..start + to as usize);
        let first = line.clusters.start;
        // Where each of the line's clusters lands, by its index from the
        // line's first; `None` for a character it does not draw.
        let mut landed: Vec<Option<Landed>> = vec![None; (line.clusters.end - first) as usize];
        // The text from the first character past the path's end on: it
        // draws nothing, and neither does the text after it, which comes
        // after it along the path. A character before the path's start,
        // which a negative letter spacing can move there, is not drawn
        // either, but the characters after it are, and its text stays.
        let mut cut = line.text.end.byte;
        let mut drawn = Vec::new();
        for character in characters {
            let placed = if character.past_end {
                None
            } else {
                path.at(character.middle())
            };
            let Some((point, angle)) = placed else {
                if character.past_end {
                    for cluster in &layout.clusters
                        [character.clusters.start as usize..character.clusters.end as usize]
                    {
                        cut = cut.min(cluster.text.start.byte);
                    }
                }
                continue;
            };
            let (sin, cos) = sin_cos(angle);
            let half = character.advance / 2.0;
            let place = Landed {
                x: point.x - half * cos,
                y: point.y - half * sin,
                angle,
                sin,
                cos,
                left: character.x,
                advance: character.advance,
            };
            for cluster in character.clusters.clone() {
                landed[(cluster - first) as usize] = Some(place);
            }
            drawn.push((character.clusters.start, place));
        }
        let runs = &layout.glyph_runs[line.glyph_runs.start as usize..line.glyph_runs.end as usize];
        let ranges = run_texts(paragraph, line);
        for (run, &(from, to)) in runs.iter().zip(&ranges) {
            let to = to.min(cut).max(from);
            let span = &layout.spans[run.span as usize];
            let style = self.text_style(frame.story, paragraph.run(run.span), frame.at)?;
            let mut glyphs = Vec::new();
            for glyph in &layout.glyphs[run.glyphs.start as usize..run.glyphs.end as usize] {
                let Some(place) = landed
                    .get(glyph.cluster.wrapping_sub(first) as usize)
                    .copied()
                    .flatten()
                else {
                    continue;
                };
                let cluster = &layout.clusters[glyph.cluster as usize];
                let character = slice(cluster.text.start.byte, cluster.text.end.byte);
                if character
                    .is_some_and(|text| !text.is_empty() && text.chars().all(char::is_control))
                {
                    continue;
                }
                let (x, y) = place.point(
                    f64::from(glyph.x - place.left),
                    f64::from(glyph.y - line.baseline),
                );
                glyphs.push(Glyph {
                    id: glyph.id,
                    x: coordinate(x).ok_or(out_of_range)?,
                    y: coordinate(y).ok_or(out_of_range)?,
                    cluster: cluster.text.start.byte.saturating_sub(from),
                    rotation: place.angle,
                });
            }
            let run_text = slice(from, to).unwrap_or_default();
            if glyphs.is_empty() && run_text.is_empty() {
                continue;
            }
            if style.underline {
                let size = f64::from(span.size);
                let rule = frame
                    .underlines
                    .get(&span.face)
                    .copied()
                    .unwrap_or(FALLBACK_UNDERLINE);
                let thickness = rule.thickness * size;
                let thickness = frame.dot.map_or(thickness, |dot| thickness.max(dot));
                let (top, bottom) = (rule.offset * size, rule.offset * size + thickness);
                let mut commands = Vec::new();
                for (cluster, place) in &drawn {
                    let cluster = &layout.clusters[*cluster as usize];
                    if !(from..to).contains(&cluster.text.start.byte) {
                        continue;
                    }
                    let corners = [
                        place.point(0.0, top),
                        place.point(place.advance, top),
                        place.point(place.advance, bottom),
                        place.point(0.0, bottom),
                    ];
                    for (corner, (x, y)) in corners.into_iter().enumerate() {
                        let to = point(x, y).ok_or(out_of_range)?;
                        commands.push(if corner == 0 {
                            PathCommand::MoveTo(to)
                        } else {
                            PathCommand::LineTo(to)
                        });
                    }
                    commands.push(PathCommand::Close);
                }
                if let Some(bounds) = commands_bounds(&commands) {
                    items.push(Item::Shape(Shape {
                        bounds,
                        geometry: Geometry::Path {
                            commands,
                            fill_rule: FillRule::Nonzero,
                        },
                        fill: Some(Paint::Solid {
                            colour: style.colour.clone(),
                        }),
                        stroke: None,
                        alpha: frame.alpha,
                    }));
                }
            }
            items.push(Item::GlyphRun(GlyphRun {
                font: span.face.to_string(),
                size: coordinate(f64::from(span.size)).ok_or(out_of_range)?,
                colour: style.colour,
                slant: style.slant,
                glyphs,
                text: run_text.to_owned(),
                alpha: frame.alpha,
            }));
        }
        Ok(())
    }
}

/// The underline of every face the spans of `paragraphs` are in, by its
/// SHA-256.
fn underlines(
    engine: &mut TextEngine,
    paragraphs: &[PlacedParagraph],
) -> HashMap<Arc<str>, Underline> {
    let mut underlines = HashMap::new();
    for paragraph in paragraphs {
        for span in &paragraph.layout.spans {
            underlines.entry(Arc::clone(&span.face)).or_insert_with(|| {
                engine
                    .face_data(&span.face)
                    .map_or(FALLBACK_UNDERLINE, underline)
            });
        }
    }
    underlines
}

/// The box of every point of `commands`, of moves and lines only, rounded
/// as the scene rounds lengths; `None` for none.
fn commands_bounds(commands: &[PathCommand]) -> Option<Rect> {
    let mut points = commands.iter().filter_map(|command| match command {
        PathCommand::MoveTo(point) | PathCommand::LineTo(point) => Some(*point),
        _ => None,
    });
    let first = points.next()?;
    let (mut left, mut top, mut right, mut bottom) = (first.x, first.y, first.x, first.y);
    for point in points {
        left = left.min(point.x);
        top = top.min(point.y);
        right = right.max(point.x);
        bottom = bottom.max(point.y);
    }
    Some(Rect {
        x: left,
        y: top,
        width: coordinate(right - left)?,
        height: coordinate(bottom - top)?,
    })
}

/// The byte range of the paragraph's text that each glyph run of `line`
/// stands for, in the order of the line's glyph runs: from the first
/// character of its first cluster, in the text's order, to the next run's
/// first, the line's first run from the line's start and its last to the
/// line's end, so that the runs of a line share out its text, its spaces
/// and the characters that draw no glyph included.
fn run_texts(paragraph: &PlacedParagraph, line: &Line) -> Vec<(u32, u32)> {
    let layout = &paragraph.layout;
    let runs = &layout.glyph_runs[line.glyph_runs.start as usize..line.glyph_runs.end as usize];
    let firsts: Vec<u32> = runs
        .iter()
        .map(|run| {
            layout.glyphs[run.glyphs.start as usize..run.glyphs.end as usize]
                .iter()
                .map(|glyph| layout.clusters[glyph.cluster as usize].text.start.byte)
                .min()
                .unwrap_or(line.text.start.byte)
        })
        .collect();
    share(line, &firsts)
}

/// The clusters of `line`, of `paragraph`, in the bitmap face, as ranges of
/// the paragraph's clusters, one for each run of consecutive clusters of
/// one span in the face (story E4-51): the clusters of a run in the face,
/// by `cells`, which holds how each run in it draws.
fn cell_groups(
    paragraph: &PlacedParagraph,
    line: &Line,
    cells: &BitmapCells,
) -> Vec<std::ops::Range<usize>> {
    let layout = &paragraph.layout;
    let in_face = |span: u32| {
        cells
            .runs
            .get(paragraph.run(span).unwrap_or(0))
            .is_some_and(Option::is_some)
    };
    let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
    let mut previous: Option<u32> = None;
    for index in line.clusters.start as usize..line.clusters.end as usize {
        let span = layout.clusters[index].span;
        if !in_face(span) {
            previous = None;
            continue;
        }
        match groups.last_mut() {
            Some(group) if previous == Some(span) && group.end == index => group.end = index + 1,
            _ => groups.push(index..index + 1),
        }
        previous = Some(span);
    }
    groups
}

/// What `line`, of `paragraph`, draws, in its order, and the byte range of
/// the paragraph's text that each part stands for: its glyph runs, and the
/// `groups` of its clusters in the bitmap face, which share out the line's
/// text with its glyph runs as [`run_texts`] has them share it.
fn line_parts(
    paragraph: &PlacedParagraph,
    line: &Line,
    groups: &[std::ops::Range<usize>],
) -> (Vec<Part>, Vec<(u32, u32)>) {
    let layout = &paragraph.layout;
    let runs = &layout.glyph_runs[line.glyph_runs.start as usize..line.glyph_runs.end as usize];
    if groups.is_empty() {
        return (
            (0..runs.len()).map(Part::Glyphs).collect(),
            run_texts(paragraph, line),
        );
    }
    // Each part with its first cluster in the line's order, which places
    // it, and its first character in the text's order, which starts its
    // share of the text.
    let mut parts: Vec<(u32, u32, Part)> = runs
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let glyphs = &layout.glyphs[run.glyphs.start as usize..run.glyphs.end as usize];
            let order = glyphs
                .first()
                .map_or(line.clusters.start, |glyph| glyph.cluster);
            let first = glyphs
                .iter()
                .map(|glyph| layout.clusters[glyph.cluster as usize].text.start.byte)
                .min()
                .unwrap_or(line.text.start.byte);
            (order, first, Part::Glyphs(index))
        })
        .collect();
    for group in groups {
        let first = layout.clusters[group.clone()]
            .iter()
            .map(|cluster| cluster.text.start.byte)
            .min()
            .unwrap_or(line.text.start.byte);
        parts.push((group.start as u32, first, Part::Cells(group.clone())));
    }
    let firsts: Vec<u32> = parts.iter().map(|(_, first, _)| *first).collect();
    let shares = share(line, &firsts);
    let mut ordered: Vec<(u32, Part, (u32, u32))> = parts
        .into_iter()
        .zip(shares)
        .map(|((order, _, part), share)| (order, part, share))
        .collect();
    ordered.sort_by_key(|(order, _, _)| *order);
    ordered
        .into_iter()
        .map(|(_, part, share)| (part, share))
        .unzip()
}

/// The byte range of the paragraph's text that each part of `line` stands
/// for, its first character being in `firsts`: from it to the next part's
/// first, in the text's order, the first part from the line's start and the
/// last to the line's end.
fn share(line: &Line, firsts: &[u32]) -> Vec<(u32, u32)> {
    let mut starts: Vec<(u32, usize)> = firsts
        .iter()
        .enumerate()
        .map(|(index, first)| (*first, index))
        .collect();
    starts.sort_unstable();
    let mut ranges = vec![(0, 0); firsts.len()];
    for (order, &(first, index)) in starts.iter().enumerate() {
        let from = if order == 0 {
            line.text.start.byte
        } else {
            first
        };
        let to = starts
            .get(order + 1)
            .map_or(line.text.end.byte, |&(next, _)| next);
        ranges[index] = (from, to.max(from));
    }
    ranges
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::model::{Container, DocumentLimits, validate_value};
    use crate::scene::{Clip, Item, PageScene, Rect, SceneOptions, build_page_by_id};
    use crate::store::{ResourceStore, sha256_hex};
    use crate::v5::render::{embedded_advance, micrometres_to_dots};

    const LAYOUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout");
    const DPI: u16 = 203;
    const FACES: [&str; 2] = ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"];

    /// v5's size in dots for `text` of `size` micrometres in a box `width`
    /// by `height` micrometres, as `text_embedded` steps it down
    /// (`layout::shrink_v5`, `v5_sizes`).
    fn v5_size(face: &rustybuzz::Face<'_>, text: &str, size: i64, width: i64, height: i64) -> i32 {
        let dots = |micrometres: i64| micrometres_to_dots(micrometres, DPI);
        let w = dots(width).max(1) as i32;
        let h = dots(height).max(1) as i32;
        let mut size = (dots(size).max(8) as i32).min(h);
        while size > 1 && (embedded_advance(face, text, size, 0) > w || size > h) {
            size -= 1;
        }
        size
    }

    /// The scene of the frames fixture's page, with the frame
    /// `shrink-to-fit-height` changed by `change`, at 203 dpi.
    fn scene(change: impl FnOnce(&mut Value)) -> PageScene {
        let text = std::fs::read_to_string(format!("{LAYOUT}/frames/document.json")).unwrap();
        let mut value: Value = serde_json::from_str(&text).unwrap();
        change(&mut value);
        let document = validate_value(value, Container::Package, &DocumentLimits::default())
            .unwrap_or_else(|errors| panic!("{errors:?}"));
        let mut store = ResourceStore::new();
        for file in FACES {
            let bytes = std::fs::read(format!("{LAYOUT}/fonts/{file}")).unwrap();
            store.put(&sha256_hex(&bytes), "font/ttf", bytes).unwrap();
        }
        let options = SceneOptions {
            dpi: Some(DPI),
            store: Some(&store),
            ..SceneOptions::default()
        };
        build_page_by_id(&document, "p1", "o-pdf", &options).unwrap()
    }

    /// Decision 16 of the E4 stories, E4-12's criterion: E4-10's
    /// shrink-to-fit frame bound by its height (`shrink-to-fit-height`, `Mug`
    /// in DejaVu Sans Bold at 4 mm, line height 1200, in a box 30 by 4 mm)
    /// builds glyph runs at the size v5 prints it, within one dot at 203 dpi,
    /// and is clipped to its box, so its descenders are cut as v5 cuts them;
    /// and so are the three frames bound by their height of
    /// `layout::shrink_v5`, each set 1.5 times its box's height, in Book.
    #[test]
    fn a_frame_bound_by_its_height_keeps_v5_s_size_and_is_clipped() {
        let faces: Vec<Vec<u8>> = FACES
            .iter()
            .map(|file| std::fs::read(format!("{LAYOUT}/fonts/{file}")).unwrap())
            .collect();
        let shapers: Vec<rustybuzz::Face<'_>> = faces
            .iter()
            .map(|face| rustybuzz::Face::from_slice(face, 0).unwrap())
            .collect();
        let dot = 25_400.0 / f64::from(DPI);
        let cases = [("Mug", 1, 4_000, 30_000, 4_000)].into_iter().chain(
            [
                ("Mug", 30_000, 4_000),
                ("4.50", 40_000, 9_000),
                ("SALE", 50_000, 10_000),
            ]
            .map(|(text, width, height)| (text, 0, height * 3 / 2, width, height)),
        );
        for (text, font, size, width, height) in cases {
            let scene = scene(|value| {
                let story = value["stories"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|story| story["id"] == "s-shrink-to-fit-height")
                    .unwrap();
                story["text"] = json!(text);
                story["defaults"]["font"] = json!(["f400", "f700"][font]);
                story["defaults"]["size"] = json!(size);
                let element = &mut value["pages"][0]["elements"][19];
                element["transform"]["width"] = json!(width);
                element["transform"]["height"] = json!(height);
            });
            let Item::Group(group) = &scene.items[19] else {
                panic!("not a group");
            };
            assert_eq!(
                group.clip,
                Some(Clip::Rect(Rect {
                    x: 128_000.0,
                    y: 82_000.0,
                    width: width as f64,
                    height: height as f64,
                })),
                "{text}"
            );
            let [Item::GlyphRun(run)] = group.items.as_slice() else {
                panic!("{text}: not one glyph run: {:?}", group.items);
            };
            let v5 = f64::from(v5_size(&shapers[font], text, size, width, height));
            let drawn = run.size / dot;
            assert!(
                (drawn - v5).abs() <= 1.0,
                "{text}: {drawn} dots against v5's {v5}"
            );
        }
    }
}
