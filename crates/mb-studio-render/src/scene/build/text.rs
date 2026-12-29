// SPDX-License-Identifier: AGPL-3.0-or-later
//! A text frame's items (story E4-12): its story laid out in the frame by
//! story E4-10's [`layout_frame`], and each line the frame keeps drawn as
//! glyph runs in its runs' colours, slanted where a run is italic in an
//! upright face, and underlined where a run is underlined.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use read_fonts::{FontRef, TableProvider};

use super::{Builder, coordinate};
use crate::layout::{
    FontSources, FrameContext, FrameLayout, Line, PlacedParagraph, TextEngine, TextFrame,
    layout_frame,
};
use crate::model::generated::FontStyle;
use crate::model::{Element, Story};
use crate::scene::SceneOptions;
use crate::scene::error::{SceneError, SceneErrorCode};
use crate::scene::types::{Colour, Geometry, Glyph, GlyphRun, Item, Paint, Rect, Shape};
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
    /// The x of the content box's left edge on the page.
    left: f64,
    /// The y of the story's top on the page.
    top: f64,
    alpha: u16,
    /// One dot, in micrometres, in a scene with a dpi.
    dot: Option<f64>,
    underlines: &'a HashMap<Arc<str>, Underline>,
    at: Option<usize>,
}

impl Builder<'_> {
    /// The items of the text frame `element`, the element at `index`, in
    /// `bounds`, at `alpha`: each line it keeps (story E4-10's
    /// [`FrameLayout::lines`]), each glyph run of a line one [`GlyphRun`],
    /// preceded by its underline, as CSS paints an underline under its text.
    ///
    /// A story that names no story of the document is
    /// [`SceneErrorCode::Reference`]; one that cannot be laid out, the
    /// layout's error ([`SceneErrorCode::Layout`]), which is pending for a
    /// story that mixes the bitmap face with an outline face (story E4-51).
    /// A story all in the bitmap face never comes here: the builder's own
    /// arm draws it in whole dots (story E4-11).
    pub(super) fn text_frame(
        &mut self,
        index: usize,
        element: &Element,
        bounds: Rect,
        alpha: u16,
    ) -> Result<Vec<Item>, SceneError> {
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
        let laid = self.text.with(|engine| {
            let laid = layout_frame(
                &frame,
                story,
                &document.fonts,
                &mut FrameContext {
                    engine,
                    sources,
                    scale: None,
                    // The bitmap face's dpi, as the builder lays a story all
                    // in it out (decision 20 of the E4 stories); outline
                    // faces do not read it.
                    dpi: Some(self.dpi.unwrap_or(self.bitmap_dpi)),
                },
            )?;
            let mut underlines = HashMap::new();
            for paragraph in &laid.story.paragraphs {
                for span in &paragraph.layout.spans {
                    underlines.entry(Arc::clone(&span.face)).or_insert_with(|| {
                        engine
                            .face_data(&span.face)
                            .map_or(FALLBACK_UNDERLINE, underline)
                    });
                }
            }
            Ok((laid, underlines))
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
        let place = Frame {
            story,
            left: bounds.x + f64::from(laid.content.x),
            top: bounds.y + f64::from(laid.content.y) + f64::from(laid.top),
            alpha,
            dot: self.dpi.map(|dpi| 25_400.0 / f64::from(dpi)),
            underlines: &underlines,
            at,
        };
        let mut items = Vec::new();
        for (paragraph, line) in laid.lines() {
            self.text_line(&place, paragraph, line, &mut items)?;
        }
        Ok(items)
    }

    /// The items of `line`, of `paragraph`, added to `items`.
    fn text_line(
        &self,
        frame: &Frame<'_>,
        paragraph: &PlacedParagraph,
        line: &Line,
        items: &mut Vec<Item>,
    ) -> Result<(), SceneError> {
        let out_of_range = self.error(SceneErrorCode::OutOfRange, frame.at);
        let layout = &paragraph.layout;
        let text = frame.story.text.as_str();
        // The story's text from the paragraph's start: the layout's offsets
        // count from there. The layout lays out each extra soft hyphen as a
        // character of the same length (story E4-09), so its offsets are the
        // story's.
        let start = paragraph.start.byte as usize;
        let slice = |from: u32, to: u32| text.get(start + from as usize..start + to as usize);
        let runs = &layout.glyph_runs[line.glyph_runs.start as usize..line.glyph_runs.end as usize];
        let clusters = &layout.clusters[line.clusters.start as usize..line.clusters.end as usize];
        let ranges = run_texts(paragraph, line);
        let baseline = frame.top + f64::from(paragraph.top) + f64::from(line.baseline);
        for (run, &(from, to)) in runs.iter().zip(&ranges) {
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

/// The byte range of the paragraph's text that each glyph run of `line`
/// stands for, in the order of the line's glyph runs: from the first
/// character of its first cluster, in the text's order, to the next run's
/// first, the line's first run from the line's start and its last to the
/// line's end, so that the runs of a line share out its text, its spaces
/// and the characters that draw no glyph included.
fn run_texts(paragraph: &PlacedParagraph, line: &Line) -> Vec<(u32, u32)> {
    let layout = &paragraph.layout;
    let runs = &layout.glyph_runs[line.glyph_runs.start as usize..line.glyph_runs.end as usize];
    let mut starts: Vec<(u32, usize)> = runs
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let first = layout.glyphs[run.glyphs.start as usize..run.glyphs.end as usize]
                .iter()
                .map(|glyph| layout.clusters[glyph.cluster as usize].text.start.byte)
                .min()
                .unwrap_or(line.text.start.byte);
            (first, index)
        })
        .collect();
    starts.sort_unstable();
    let mut ranges = vec![(0, 0); runs.len()];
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
