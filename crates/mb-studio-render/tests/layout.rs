// SPDX-License-Identifier: AGPL-3.0-or-later
//! The paragraph layout of story E4-09, `mb_studio_render::layout`, on the
//! MakersBrain fork of parley: spike S2's 200 frames against the fixture of
//! their lines and S2's own lines, justified lines, the paragraph cache, soft
//! hyphens, missing characters, line heights, WOFF and WOFF2 faces, WOFF
//! files that claim too much, collections, the document's own data and the
//! errors.
//!
//! The faces are subsets of DejaVu Sans, and the frames S2's, in
//! `fixtures/layout/` (its README). The crate archive, which cannot build
//! `text-layout`, leaves this file and the fixtures out.
//!
//! `UPDATE_LAYOUT=1 cargo test -p mb-studio-render --features text-layout
//! --test layout` rewrites `fixtures/layout/s2/lines.json` and `diff.json`.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use mb_studio_render::layout::{
    Align, ClusterFlags, FontSources, Hyphen, LayoutErrorCode, LayoutRequest, LineEnd,
    ParagraphLayout, StoryLayout, TextEngine,
};
use mb_studio_render::model::{Font, FontSource, Resource, Story};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::{Value, json};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout");
const SHY: char = '\u{00AD}';

/// The bytes of a face of `fixtures/layout/fonts/`.
fn face_bytes(file: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/fonts/{file}")).expect("a face of fixtures/layout/fonts")
}

/// A document's fonts and the store that holds their bytes.
struct Fonts {
    fonts: Vec<Font>,
    store: ResourceStore,
}

impl Fonts {
    /// Fonts with the given ids, each the face of a file of
    /// `fixtures/layout/fonts/`.
    fn new(faces: &[(&str, &str)]) -> Self {
        let mut store = ResourceStore::new();
        let mut fonts = Vec::new();
        for &(id, file) in faces {
            let bytes = face_bytes(file);
            let sha256 = sha256_hex(&bytes);
            store
                .put(&sha256, "font/ttf", bytes)
                .expect("the store takes the face");
            fonts.push(font(id, json!({ "resource": sha256 })));
        }
        Self { fonts, store }
    }

    /// DejaVu Sans 400 as `f0` and 700 as `f1`, the font indices of S2's frames.
    fn dejavu() -> Self {
        Self::new(&[("f0", "dejavu-sans-400.ttf"), ("f1", "dejavu-sans-700.ttf")])
    }

    fn request<'a>(&'a self, story: &'a Story, width: f32) -> LayoutRequest<'a> {
        LayoutRequest {
            story,
            fonts: &self.fonts,
            sources: FontSources {
                store: Some(&self.store),
                resources: &[],
            },
            width,
            wrap: true,
            scale: 1.0,
        }
    }
}

fn font(id: &str, source: Value) -> Font {
    serde_json::from_value(json!({
        "family": "DejaVu Sans",
        "id": id,
        "source": source,
        "style": "normal",
        "weight": 400,
    }))
    .expect("a font")
}

/// A story: `defaults` (font `f0` and 4 mm unless they say otherwise), the
/// text, and the runs and paragraph settings, `null` for none.
fn story(defaults: Value, text: &str, runs: Value, paragraphs: Value) -> Story {
    let mut merged = json!({ "font": "f0", "size": 4000 });
    for (key, value) in defaults.as_object().expect("defaults") {
        merged[key] = value.clone();
    }
    let mut story = json!({ "id": "story", "defaults": merged, "text": text });
    if !runs.is_null() {
        story["runs"] = runs;
    }
    if !paragraphs.is_null() {
        story["paragraphs"] = paragraphs;
    }
    serde_json::from_value(story).expect("a story")
}

fn lay_out(engine: &mut TextEngine, request: &LayoutRequest<'_>) -> StoryLayout {
    engine.lay_out(request).expect("the story lays out")
}

/// One frame of S2's corpus as a v6 story: `font` 0 and 1 are `f0` and `f1`.
struct S2Frame {
    name: String,
    width: f32,
    height: f32,
    overflow: String,
    align: String,
    story: Story,
}

impl S2Frame {
    fn from_json(frame: &Value) -> Self {
        let font = |index: &Value| format!("f{}", index.as_u64().expect("a font index"));
        let copy = |from: &Value, to: &mut Value, keys: &[&str]| {
            for &key in keys {
                if let Some(value) = from.get(key) {
                    to[key] = if key == "font" {
                        json!(font(value))
                    } else {
                        value.clone()
                    };
                }
            }
        };
        let mut defaults = json!({});
        copy(
            &frame["defaults"],
            &mut defaults,
            &[
                "font",
                "size",
                "align",
                "lineHeight",
                "letterSpacing",
                "italic",
                "underline",
            ],
        );
        let runs: Vec<Value> = frame["runs"]
            .as_array()
            .expect("runs")
            .iter()
            .map(|run| {
                let mut out = json!({ "text": run["text"] });
                copy(
                    run,
                    &mut out,
                    &["font", "size", "italic", "underline", "letterSpacing"],
                );
                out
            })
            .collect();
        let paragraphs: Vec<Value> = frame["paragraphs"]
            .as_array()
            .expect("paragraphs")
            .iter()
            .map(|settings| {
                let mut out = json!({});
                copy(settings, &mut out, &["align", "lineHeight"]);
                out
            })
            .collect();
        Self {
            name: frame["name"].as_str().expect("name").to_owned(),
            width: frame["width"].as_f64().expect("width") as f32,
            height: frame["height"].as_f64().expect("height") as f32,
            overflow: frame["overflow"].as_str().unwrap_or("word-wrap").to_owned(),
            align: frame["defaults"]["align"]
                .as_str()
                .unwrap_or("left")
                .to_owned(),
            story: story(
                defaults,
                frame["text"].as_str().expect("text"),
                if runs.is_empty() {
                    Value::Null
                } else {
                    json!(runs)
                },
                if paragraphs.is_empty() {
                    Value::Null
                } else {
                    json!(paragraphs)
                },
            ),
        }
    }

    /// The frame laid out as S2's parley engine lays it out
    /// (`spikes/s2/textlayout/src/lib.rs`, `Engine::lay_out`): wrapped in
    /// word-wrap and auto-height frames; unwrapped in no-wrap frames; and in
    /// shrink-to-fit frames, unwrapped at the closed-form scale of the layout
    /// at scale 1 (the smaller of width over widest line and height over
    /// height, when below 1). Returns the scale and the layout.
    fn lay_out(&self, engine: &mut TextEngine, fonts: &Fonts) -> (f32, StoryLayout) {
        let mut request = fonts.request(&self.story, self.width);
        request.wrap = matches!(self.overflow.as_str(), "word-wrap" | "auto-height");
        let first = lay_out(engine, &request);
        if self.overflow != "shrink-to-fit" {
            return (1.0, first);
        }
        let widest = first
            .lines()
            .map(|(_, line)| line.natural_width)
            .fold(0.0f32, f32::max);
        let mut scale = 1.0f32;
        if widest > self.width {
            scale = scale.min(self.width / widest);
        }
        if first.height > self.height {
            scale = scale.min(self.height / first.height);
        }
        if scale >= 1.0 {
            return (1.0, first);
        }
        request.scale = scale;
        (scale, lay_out(engine, &request))
    }
}

fn s2_frames(file: &str) -> Vec<S2Frame> {
    let text = std::fs::read_to_string(format!("{FIXTURES}/s2/{file}")).expect("S2's frames");
    let frames: Value = serde_json::from_str(&text).expect("JSON");
    frames
        .as_array()
        .expect("an array")
        .iter()
        .map(S2Frame::from_json)
        .collect()
}

fn line_end(end: LineEnd) -> &'static str {
    match end {
        LineEnd::Paragraph => "paragraph",
        LineEnd::Break => "break",
        LineEnd::Wrap => "wrap",
        LineEnd::SoftHyphen(Hyphen::Hyphen) => "hyphen",
        LineEnd::SoftHyphen(Hyphen::HyphenMinus) => "hyphen-minus",
        LineEnd::SoftHyphen(Hyphen::None) => "soft-hyphen",
    }
}

/// A frame's lines as `fixtures/layout/s2/lines.json` holds them: UTF-16
/// ranges of the story's text, lengths in micrometres as `f32`.
fn fixture_record(frame: &S2Frame, scale: f32, layout: &StoryLayout) -> Value {
    let lines: Vec<Value> = layout
        .lines()
        .map(|(paragraph, line)| {
            let text = line.text.offset_by(paragraph.start);
            json!({
                "text": [text.start.utf16, text.end.utf16],
                "top": paragraph.top + line.top,
                "height": line.height,
                "baseline": paragraph.top + line.baseline,
                "x": line.x,
                "width": line.width,
                "naturalWidth": line.natural_width,
                "wordSpacing": line.word_spacing,
                "end": line_end(line.end),
            })
        })
        .collect();
    json!({ "name": frame.name, "scale": scale, "height": layout.height, "lines": lines })
}

/// Character offsets of a text's UTF-16 offsets, as S2's lines count.
fn char_offsets(text: &str) -> Vec<u32> {
    let mut offsets = vec![0; text.encode_utf16().count() + 1];
    let (mut units, mut chars) = (0usize, 0u32);
    for character in text.chars() {
        for unit in 0..character.len_utf16() {
            offsets[units + unit] = chars;
        }
        units += character.len_utf16();
        chars += 1;
    }
    offsets[units] = chars;
    offsets
}

fn write_or_compare(file: &str, written: &str) {
    let path = format!("{FIXTURES}/s2/{file}");
    if std::env::var_os("UPDATE_LAYOUT").is_some() {
        std::fs::write(&path, written).expect("write the fixture");
        return;
    }
    let held = std::fs::read_to_string(&path).expect("the fixture");
    assert!(
        held == written,
        "fixtures/layout/s2/{file} differs from this layout; rerun with UPDATE_LAYOUT=1 and \
         review the change"
    );
}

/// Acceptance criterion 1: S2's 200 frames, laid out with the fork, keep the
/// lines `fixtures/layout/s2/lines.json` holds, and differ from S2's own
/// lines (`lines-s2.json`) exactly as `diff.json` records.
#[test]
fn s2_200_frames_keep_their_lines_and_their_recorded_diff() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let frames = s2_frames("frames-200.json");
    assert_eq!(frames.len(), 200);
    let s2: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(format!("{FIXTURES}/s2/lines-s2.json")).expect("S2's lines"),
    )
    .expect("JSON");
    assert_eq!(s2.len(), 200);

    let as_f32 = |value: &Value| value.as_f64().expect("a number") as f32;
    let mut records = Vec::new();
    let mut differences = Vec::new();
    for (frame, theirs) in frames.iter().zip(&s2) {
        let (scale, layout) = frame.lay_out(&mut engine, &fonts);
        records.push(fixture_record(frame, scale, &layout).to_string());

        let mut differ = |field: &str, line: Option<usize>, s2: Value, e4: Value| {
            differences.push(json!({
                "frame": frame.name, "line": line, "field": field, "s2": s2, "e4-09": e4,
            }));
        };
        if as_f32(&theirs["scale"]).to_bits() != scale.to_bits() {
            differ("scale", None, theirs["scale"].clone(), json!(scale));
        }
        if as_f32(&theirs["height"]).to_bits() != layout.height.to_bits() {
            differ(
                "height",
                None,
                theirs["height"].clone(),
                json!(layout.height),
            );
        }
        let chars = char_offsets(&frame.story.text);
        let ours: Vec<(Value, f32)> = layout
            .lines()
            .map(|(paragraph, line)| {
                let text = line.text.offset_by(paragraph.start);
                (
                    json!([
                        chars[text.start.utf16 as usize],
                        chars[text.end.utf16 as usize]
                    ]),
                    line.natural_width,
                )
            })
            .collect();
        let their_lines = theirs["lines"].as_array().expect("lines");
        let their_widths = theirs["widths"].as_array().expect("widths");
        for index in 0..ours.len().max(their_lines.len()) {
            let mine = ours.get(index);
            let range = their_lines.get(index).cloned().unwrap_or(Value::Null);
            if mine.map(|(range, _)| range) != Some(&range) {
                differ(
                    "line",
                    Some(index),
                    range,
                    mine.map_or(Value::Null, |(range, _)| range.clone()),
                );
            }
            let width = their_widths.get(index).map(as_f32);
            if mine.map(|(_, width)| width.to_bits()) != width.map(f32::to_bits) {
                differ(
                    "width",
                    Some(index),
                    json!(width),
                    json!(mine.map(|(_, width)| width)),
                );
            }
        }
    }
    write_or_compare("lines.json", &format!("[\n{}\n]\n", records.join(",\n")));
    let diff: Vec<String> = differences.iter().map(Value::to_string).collect();
    write_or_compare(
        "diff.json",
        &if diff.is_empty() {
            "[]\n".to_owned()
        } else {
            format!("[\n{}\n]\n", diff.join(",\n"))
        },
    );
}

/// Every line but a paragraph's last ends at the box's edge; the last starts
/// at its left edge, unstretched.
fn assert_justified(name: &str, layout: &StoryLayout, width: f32) -> usize {
    let mut stretched = 0;
    for (paragraph, line) in layout.lines() {
        assert_eq!(paragraph.layout.align, Align::Justify, "{name}");
        let clusters =
            &paragraph.layout.clusters[line.clusters.start as usize..line.clusters.end as usize];
        let at = format!("{name}, line {:?}", line.text);
        if line.end == LineEnd::Paragraph {
            assert_eq!(line.word_spacing, 0.0, "{at}");
            assert!(line.x.abs() < 1e-3, "{at} starts at {}", line.x);
            continue;
        }
        // A line with a word separator before its hanging spaces is stretched
        // to the width.
        let separators = clusters
            .iter()
            .rev()
            .skip_while(|cluster| cluster.flags.contains(ClusterFlags::SPACE))
            .filter(|cluster| cluster.flags.contains(ClusterFlags::SPACE))
            .count();
        if separators == 0 {
            continue;
        }
        stretched += 1;
        assert!(
            (line.width - width).abs() <= 1.0,
            "{at} is {} um wide in {width}",
            line.width
        );
        assert!(line.word_spacing > 0.0, "{at}");
        let spread = line.word_spacing * separators as f32;
        assert!(
            (line.natural_width + spread - line.width).abs() <= 1.0,
            "{at}: {} + {separators} x {} is not {}",
            line.natural_width,
            line.word_spacing,
            line.width
        );
    }
    stretched
}

/// Acceptance criterion 2: a justified paragraph's lines, but the last, have
/// the frame's width within 1 um: S2's justified word-wrap frames, and a
/// story of three paragraphs with runs of three sizes, letter spacing and a
/// soft hyphen.
#[test]
fn justified_lines_but_the_last_have_the_frame_width() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let mut stretched = 0;
    for frame in s2_frames("frames-200.json") {
        if frame.overflow != "word-wrap" || frame.align != "justify" {
            continue;
        }
        let layout = lay_out(&mut engine, &fonts.request(&frame.story, frame.width));
        stretched += assert_justified(&frame.name, &layout, frame.width);
    }
    assert!(stretched > 50, "{stretched} justified lines");

    let text = "Thermal labels print in one pass, glaze and kiln notes in small type.\n\
                A second paragraph with an inter\u{AD}national word and more words to wrap.\n\
                The last one.";
    let first = text.find('\n').expect("a line feed");
    let story = story(
        json!({ "align": "justify", "lineHeight": 1200 }),
        text,
        json!([
            { "text": &text[..20] },
            { "text": &text[20..first + 30], "size": 5200, "font": "f1" },
            { "text": &text[first + 30..first + 50], "letterSpacing": 150 },
            { "text": &text[first + 50..], "size": 3100 },
        ]),
        Value::Null,
    );
    for width in [30_000.0, 41_500.0, 57_250.0] {
        let layout = lay_out(&mut engine, &fonts.request(&story, width));
        assert_eq!(layout.paragraphs.len(), 3);
        assert!(assert_justified("story", &layout, width) >= 4);
    }
}

/// Acceptance criterion 3, first half: a second layout of an unchanged
/// paragraph is a cache hit, and so is one whose runs change only in what
/// does not move a glyph.
#[test]
fn a_second_layout_of_an_unchanged_paragraph_is_a_cache_hit() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let text = "Glaze notes\nKiln: cone 6\nTasse en grès";
    let plain = story(json!({}), text, Value::Null, Value::Null);
    let first = lay_out(&mut engine, &fonts.request(&plain, 40_000.0));
    assert_eq!(
        (
            first.layouts,
            engine.counters().layouts,
            engine.counters().hits
        ),
        (3, 3, 0)
    );

    let second = lay_out(&mut engine, &fonts.request(&plain, 40_000.0));
    assert_eq!(second.layouts, 0);
    assert_eq!((engine.counters().layouts, engine.counters().hits), (3, 3));
    for (a, b) in first.paragraphs.iter().zip(&second.paragraphs) {
        assert!(Arc::ptr_eq(&a.layout, &b.layout));
    }
    assert_eq!(
        (&first.paragraphs, first.height),
        (&second.paragraphs, second.height)
    );

    // Colour, italic and underline do not move a glyph.
    let styled = story(
        json!({ "color": "#c0392b", "italic": true, "underline": true }),
        text,
        Value::Null,
        Value::Null,
    );
    assert_eq!(
        lay_out(&mut engine, &fonts.request(&styled, 40_000.0)).layouts,
        0
    );

    // Each of these lays out every paragraph again.
    let bigger = story(json!({ "size": 4100 }), text, Value::Null, Value::Null);
    assert_eq!(
        lay_out(&mut engine, &fonts.request(&bigger, 40_000.0)).layouts,
        3
    );
    assert_eq!(
        lay_out(&mut engine, &fonts.request(&plain, 40_001.0)).layouts,
        3
    );
    let mut scaled = fonts.request(&plain, 40_000.0);
    scaled.scale = 0.5;
    assert_eq!(lay_out(&mut engine, &scaled).layouts, 3);
    let bold = story(json!({ "font": "f1" }), text, Value::Null, Value::Null);
    assert_eq!(
        lay_out(&mut engine, &fonts.request(&bold, 40_000.0)).layouts,
        3
    );
    // Letter spacing moves every glyph after a line's first.
    let mut widths = Vec::new();
    for spacing in [150, 300] {
        let spaced = story(
            json!({ "letterSpacing": spacing }),
            text,
            Value::Null,
            Value::Null,
        );
        let layout = lay_out(&mut engine, &fonts.request(&spaced, 40_000.0));
        assert_eq!(layout.layouts, 3);
        widths.push(layout.paragraphs[0].layout.lines[0].width);
    }
    let plain_width = first.paragraphs[0].layout.lines[0].width;
    assert!(plain_width < widths[0] && widths[0] < widths[1]);

    // A keystroke in the second paragraph lays out the second paragraph.
    let edited = story(
        json!({}),
        &text.replace("cone 6", "cone 06"),
        Value::Null,
        Value::Null,
    );
    let before = engine.counters();
    let after = lay_out(&mut engine, &fonts.request(&edited, 40_000.0));
    assert_eq!(after.layouts, 1);
    assert_eq!(engine.counters().hits - before.hits, 2);
    assert!(Arc::ptr_eq(
        &after.paragraphs[0].layout,
        &first.paragraphs[0].layout
    ));
    assert!(Arc::ptr_eq(
        &after.paragraphs[2].layout,
        &first.paragraphs[2].layout
    ));
    assert_eq!(
        after.paragraphs[2].start.byte,
        first.paragraphs[2].start.byte + 1
    );

    assert!(engine.cached() > 0 && engine.cached_bytes() > 0);
    engine.clear_cache();
    assert_eq!(
        lay_out(&mut engine, &fonts.request(&plain, 40_000.0)).layouts,
        3
    );
}

/// Acceptance criterion 3, second half: a keystroke in one frame of S2's
/// 200-frame page lays out one paragraph when the page is laid out again.
#[test]
fn a_keystroke_in_a_200_frame_page_lays_out_one_paragraph() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let mut frames = s2_frames("frames-200.json");
    for frame in &frames {
        frame.lay_out(&mut engine, &fonts);
    }
    // Laid out again unchanged, the page is all cache hits: a paragraph for
    // each frame, and one more for each shrink-to-fit frame laid out again
    // at its scale.
    let laid = engine.counters();
    for frame in &frames {
        frame.lay_out(&mut engine, &fonts);
    }
    assert_eq!(
        engine.counters().layouts,
        laid.layouts,
        "an unchanged page lays out nothing"
    );
    let page = engine.counters().hits - laid.hits;
    assert!(page >= 200);

    // Type a letter in a word-wrap frame with runs: its run and text grow by
    // one character.
    let edited = frames
        .iter()
        .position(|frame| frame.overflow == "word-wrap" && frame.story.runs.len() > 1)
        .expect("a word-wrap frame with runs");
    let mut value = serde_json::to_value(&frames[edited].story).expect("the story");
    let text = value["text"].as_str().expect("text").to_owned();
    let run = value["runs"][0]["text"]
        .as_str()
        .expect("run text")
        .to_owned();
    value["text"] = json!(format!("{run}k{}", &text[run.len()..]));
    value["runs"][0]["text"] = json!(format!("{run}k"));
    frames[edited].story = serde_json::from_value(value).expect("the edited story");

    let before = engine.counters();
    for frame in &frames {
        frame.lay_out(&mut engine, &fonts);
    }
    assert_eq!(engine.counters().layouts - before.layouts, 1);
    assert_eq!(engine.counters().hits - before.hits, page - 1);
}

/// Story E4-09 task 4: a line that wraps at a soft hyphen draws its face's
/// U+2010, else its U+002D, else nothing, whose width the soft hyphen's
/// cluster holds; a soft hyphen that does not end a line draws nothing.
#[test]
fn a_soft_hyphen_at_a_line_end_draws_the_faces_hyphen() {
    let text = "aaaaaa\u{AD}bbbbbb\u{AD}cc";
    for (file, hyphen) in [
        ("dejavu-sans-400.ttf", Hyphen::Hyphen),
        ("dejavu-sans-no-u2010.ttf", Hyphen::HyphenMinus),
        ("dejavu-sans-no-hyphens.ttf", Hyphen::None),
    ] {
        let fonts = Fonts::new(&[("f0", file)]);
        let mut engine = TextEngine::new();
        let story = story(json!({}), text, Value::Null, Value::Null);
        // Wide enough for six letters and a hyphen, not for eight letters.
        let layout = lay_out(&mut engine, &fonts.request(&story, 18_000.0));
        let paragraph = &layout.paragraphs[0].layout;
        assert_eq!(paragraph.lines.len(), 3, "{file}");
        for line in &paragraph.lines[..2] {
            assert_eq!(line.end, LineEnd::SoftHyphen(hyphen), "{file}");
            assert!(text[line.text.bytes()].ends_with(SHY), "{file}");
            let clusters =
                &paragraph.clusters[line.clusters.start as usize..line.clusters.end as usize];
            let shy = clusters.last().expect("clusters");
            assert_eq!(&text[shy.text.bytes()], "\u{AD}", "{file}");
            assert!(shy.flags.contains(ClusterFlags::SOFT_WRAP), "{file}");
            let glyphs = &paragraph.glyphs[shy.glyphs.start as usize..shy.glyphs.end as usize];
            match hyphen {
                Hyphen::None => assert!(shy.advance.abs() < 1e-3, "{file}: {}", shy.advance),
                _ => {
                    assert!(shy.advance > 500.0, "{file}: {}", shy.advance);
                    assert!(glyphs.iter().any(|g| g.id != 0), "{file}");
                }
            }
            let sum: f32 = clusters.iter().map(|c| c.advance).sum();
            assert!((line.width - sum).abs() < 1e-2, "{file}");
        }
        // Laid out in one line, no soft hyphen draws anything.
        let wide = lay_out(&mut engine, &fonts.request(&story, 200_000.0));
        let paragraph = &wide.paragraphs[0].layout;
        assert_eq!(paragraph.lines.len(), 1);
        for cluster in paragraph
            .clusters
            .iter()
            .filter(|c| &text[c.text.bytes()] == "\u{AD}")
        {
            assert!(cluster.advance.abs() < 1e-3, "{file}");
        }
    }
}

/// Story E4-09 task 4: two or more soft hyphens in a row count as one, so
/// the narrow-box corpus of E4-01 (`tests/soft_hyphen/frames.json`) stays in
/// its boxes at 8 to 17 mm, `start-and-double` included, which passes its box
/// at 8 to 11 mm without the collapse; every offset stays the story's.
#[test]
fn soft_hyphen_runs_collapse_and_every_line_stays_in_its_box() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let text = std::fs::read_to_string(format!(
        "{}/tests/soft_hyphen/frames.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("the corpus");
    let corpus: Value = serde_json::from_str(&text).expect("JSON");
    let frames: Vec<S2Frame> = corpus
        .as_array()
        .expect("frames")
        .iter()
        .map(S2Frame::from_json)
        .collect();
    assert_eq!(frames.len(), 33);
    let (mut lines, mut hyphenated, mut doubled) = (0, 0, 0);
    for frame in &frames {
        for step in 0..=36 {
            let width = 8000.0 + step as f32 * 250.0;
            let layout = lay_out(&mut engine, &fonts.request(&frame.story, width));
            for (paragraph, line) in layout.lines() {
                lines += 1;
                let story_text = &frame.story.text;
                let range = line.text.offset_by(paragraph.start);
                let line_text = &story_text[range.bytes()];
                let at = format!("{} at {} mm: {line_text:?}", frame.name, width / 1000.0);
                assert!(line.width <= width + 0.5, "{at} is {} um wide", line.width);
                if line.end != LineEnd::Paragraph && line_text.ends_with(SHY) {
                    if story_text[range.end.byte as usize..].starts_with(SHY) {
                        // The line ends inside a run of soft hyphens, which
                        // counts as one: at a break anywhere in a word too
                        // wide for a hyphen, before the run's last soft
                        // hyphen, and draws none.
                        assert_eq!(line.end, LineEnd::Wrap, "{at}");
                    } else {
                        hyphenated += 1;
                        doubled += usize::from(line_text.ends_with("\u{AD}\u{AD}"));
                        assert_eq!(line.end, LineEnd::SoftHyphen(Hyphen::Hyphen), "{at}");
                    }
                }
                // Offsets are the story's, in UTF-8 and UTF-16.
                assert_eq!(
                    story_text[..range.start.byte as usize]
                        .encode_utf16()
                        .count(),
                    range.start.utf16 as usize
                );
            }
        }
    }
    assert!(
        lines > 30_000 && hyphenated > 20_000,
        "{lines} lines, {hyphenated} hyphenated"
    );
    assert!(
        doubled > 100,
        "{doubled} lines end at a pair of soft hyphens"
    );

    // The soft hyphens before a run's last draw nothing and take no width,
    // in a face that maps U+034F and in one that does not.
    for faces in [
        Fonts::dejavu(),
        Fonts::new(&[("f0", "dejavu-sans-no-hyphens.ttf")]),
    ] {
        let single = story(json!({}), "ab", Value::Null, Value::Null);
        let tripled = story(json!({}), "a\u{AD}\u{AD}\u{AD}b", Value::Null, Value::Null);
        let advance = |story: &Story, engine: &mut TextEngine| -> Vec<(String, f32, bool)> {
            let layout = lay_out(engine, &faces.request(story, 100_000.0));
            let paragraph = &layout.paragraphs[0].layout;
            paragraph
                .clusters
                .iter()
                .map(|c| {
                    let glyphs = &paragraph.glyphs[c.glyphs.start as usize..c.glyphs.end as usize];
                    (
                        story.text[c.text.bytes()].replace(SHY, "-"),
                        c.advance,
                        glyphs.iter().any(|g| g.id == 0),
                    )
                })
                .collect()
        };
        let plain = advance(&single, &mut engine);
        let collapsed = advance(&tripled, &mut engine);
        assert_eq!(
            collapsed,
            [
                ("a--".to_owned(), plain[0].1, false),
                ("-".to_owned(), 0.0, false),
                ("b".to_owned(), plain[1].1, false),
            ]
        );
    }
}

/// Story E4-09 task 6: a character that its run's face lacks draws that
/// face's `.notdef`, even with another font of the story that has it; the
/// pieces of the line set it apart.
#[test]
fn a_missing_character_draws_the_runs_notdef() {
    let fonts = Fonts::new(&[
        ("f0", "dejavu-sans-400.ttf"),
        ("plain", "dejavu-sans-no-hyphens.ttf"),
    ]);
    let mut engine = TextEngine::new();
    let text = "Αβγ abc αβγ";
    let story = story(
        json!({}),
        text,
        json!([{ "text": "Αβγ " }, { "text": "abc αβγ", "font": "plain" }]),
        Value::Null,
    );
    let layout = lay_out(&mut engine, &fonts.request(&story, 100_000.0));
    let paragraph = &layout.paragraphs[0].layout;
    for cluster in &paragraph.clusters {
        let character = &text[cluster.text.bytes()];
        let missing = cluster.span == 1 && "αβγ".contains(character);
        assert_eq!(
            cluster.flags.contains(ClusterFlags::MISSING),
            missing,
            "{character:?}"
        );
        let glyphs = &paragraph.glyphs[cluster.glyphs.start as usize..cluster.glyphs.end as usize];
        assert_eq!(glyphs.iter().any(|g| g.id == 0), missing, "{character:?}");
        // .notdef has an advance: the box shows.
        if missing {
            assert!(cluster.advance > 1000.0);
        }
    }
    let line = &paragraph.lines[0];
    let pieces: Vec<(u32, bool, &str)> = paragraph
        .pieces(line)
        .map(|piece| (piece.span, piece.missing, &text[piece.text.bytes()]))
        .collect();
    assert_eq!(
        pieces,
        [(0, false, "Αβγ "), (1, false, "abc "), (1, true, "αβγ")]
    );
    assert_eq!(layout.paragraphs[0].run(1), Some(1));
}

/// Story E4-09 task 3 and the v6 schema's `lineHeight`: without a line
/// height, lines one size apart with the baseline at the bottom of the em;
/// with one, the largest size times it with the ascent and descent centred;
/// a paragraph's own settings over the defaults.
#[test]
fn line_heights_follow_the_v4_layout_or_centre_the_face() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    // DejaVu Sans: 2048 units per em, ascent 1901, descent 483 (hhea).
    let (ascent, descent) = (1901.0 / 2048.0, 483.0 / 2048.0);
    let close = |a: f32, b: f32| (a - b).abs() < 0.05;

    let v4 = story(json!({}), "one\ntwo", Value::Null, Value::Null);
    let layout = lay_out(&mut engine, &fonts.request(&v4, 50_000.0));
    let lines: Vec<(f32, f32, f32)> = layout
        .lines()
        .map(|(p, line)| (p.top + line.top, line.height, p.top + line.baseline))
        .collect();
    assert_eq!(lines, [(0.0, 4000.0, 4000.0), (4000.0, 4000.0, 8000.0)]);
    assert_eq!(layout.height, 8000.0);

    let centred = story(
        json!({ "lineHeight": 1200 }),
        "one\ntwo\nthree",
        json!([{ "text": "one\ntw" }, { "text": "o\nthree", "size": 6000 }]),
        json!([{}, { "lineHeight": 2000, "align": "right" }]),
    );
    let layout = lay_out(&mut engine, &fonts.request(&centred, 50_000.0));
    let lines: Vec<_> = layout.lines().collect();
    let (p, first) = lines[0];
    assert!(close(first.height, 4800.0));
    let baseline = (4800.0 - 4000.0 * (ascent + descent)) / 2.0 + 4000.0 * ascent;
    assert!(
        close(p.top + first.baseline, baseline),
        "{} {baseline}",
        first.baseline
    );
    // The second paragraph's own line height, over the largest size on it.
    let (p, second) = lines[1];
    assert!(close(p.top, 4800.0) && close(second.height, 12_000.0));
    let baseline = (12_000.0 - 6000.0 * (ascent + descent)) / 2.0 + 6000.0 * ascent;
    assert!(close(second.baseline, baseline));
    assert!(close(second.x + second.width, 50_000.0), "right-aligned");
    let (p, third) = lines[2];
    assert!(close(p.top, 16_800.0) && close(third.height, 7200.0));
    assert!(close(layout.height, 24_000.0));
    assert!(third.x.abs() < 1e-3);
    // Glyphs sit on the baseline.
    let paragraph = &p.layout;
    assert!(paragraph.glyphs.iter().all(|g| close(g.y, third.baseline)));
}

/// An empty paragraph keeps a line, in the size of the line feed's run.
#[test]
fn empty_paragraphs_keep_a_line() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let story = story(
        json!({ "align": "center" }),
        "ab\n\nçd\n",
        json!([{ "text": "ab\n" }, { "text": "\nçd\n", "size": 6000 }]),
        Value::Null,
    );
    let layout = lay_out(&mut engine, &fonts.request(&story, 30_000.0));
    let starts: Vec<(u32, u32)> = layout
        .paragraphs
        .iter()
        .map(|p| (p.start.byte, p.start.utf16))
        .collect();
    assert_eq!(starts, [(0, 0), (3, 3), (4, 4), (8, 7)]);
    let heights: Vec<f32> = layout.paragraphs.iter().map(|p| p.layout.height).collect();
    assert_eq!(heights, [4000.0, 6000.0, 6000.0, 6000.0]);
    assert_eq!(layout.paragraphs[1].first_run, Some(1));
    let empty = &layout.paragraphs[1].layout;
    assert_eq!(empty.lines.len(), 1);
    assert!(empty.clusters.is_empty());
    assert!((empty.lines[0].x - 15_000.0).abs() < 1e-3);
    assert_eq!(
        layout.paragraphs[3].layout.lines[0].text,
        Default::default()
    );
}

/// WOFF and WOFF2 faces, unwrapped with wuff, lay out as the TrueType face
/// they wrap; a face from the document's `dataBase64` as one from the store.
#[test]
fn woff_and_woff2_faces_lay_out_as_their_truetype_face() {
    let text = "a\u{AD}bcde fgh-ijk lmnop qrs";
    let story = story(
        json!({ "align": "justify" }),
        text,
        Value::Null,
        Value::Null,
    );
    let strip = |layout: StoryLayout| -> Vec<ParagraphLayout> {
        layout
            .paragraphs
            .into_iter()
            .map(|p| {
                let mut paragraph = (*p.layout).clone();
                for span in &mut paragraph.spans {
                    span.face = Arc::from("");
                }
                paragraph
            })
            .collect()
    };
    let mut laid = Vec::new();
    for file in [
        "dejavu-sans-no-u2010.ttf",
        "dejavu-sans-no-u2010.woff",
        "dejavu-sans-no-u2010.woff2",
    ] {
        let fonts = Fonts::new(&[("f0", file)]);
        let layout = lay_out(&mut TextEngine::new(), &fonts.request(&story, 12_000.0));
        assert!(layout.lines().count() > 2);
        laid.push(strip(layout));
    }
    assert_eq!(laid[0], laid[1]);
    assert_eq!(laid[0], laid[2]);

    // From the document's own resource rather than the store.
    use base64::Engine as _;
    let bytes = face_bytes("dejavu-sans-no-u2010.woff2");
    let sha256 = sha256_hex(&bytes);
    let resource: Resource = serde_json::from_value(json!({
        "sha256": sha256,
        "mediaType": "font/woff2",
        "byteLength": bytes.len(),
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(&bytes),
    }))
    .expect("a resource");
    let fonts = [font("f0", json!({ "resource": sha256 }))];
    let resources = [resource];
    let request = LayoutRequest {
        story: &story,
        fonts: &fonts,
        sources: FontSources {
            store: None,
            resources: &resources,
        },
        width: 12_000.0,
        wrap: true,
        scale: 1.0,
    };
    assert_eq!(strip(lay_out(&mut TextEngine::new(), &request)), laid[0]);
}

/// The smallest block the allocator counts as large: more than half of what
/// a face may unwrap to, and far more than a layout of this file allocates
/// otherwise.
const LARGE: usize = 32 << 20;

thread_local! {
    /// How many large blocks this thread has allocated.
    static LARGE_BLOCKS: Cell<usize> = const { Cell::new(0) };
}

/// How many large blocks this thread has allocated. Each test runs on a
/// thread of its own, so a test counts its own blocks alone, whatever the
/// others allocate meanwhile.
fn large_blocks() -> usize {
    LARGE_BLOCKS.with(Cell::get)
}

/// Counts each thread's large blocks, so that the WOFF and collection tests
/// see whether the engine reserved what a file claims.
struct Counting;

// SAFETY: every call is passed on to `System` unchanged. The counter is a
// thread-local `Cell` with a constant initialiser and no destructor, which
// allocates and registers nothing, and `try_with` skips it while the thread
// is torn down. `alloc_zeroed` and `realloc` keep their default bodies,
// which go through `alloc` and `dealloc`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= LARGE {
            let _ = LARGE_BLOCKS.try_with(|count| count.set(count.get() + 1));
        }
        // SAFETY: the caller's contract for `alloc`, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract for `dealloc`, passed on.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A WOFF 1.0 file of one table, `orig_length` bytes once inflated from
/// `data`, with an honest `totalSfntSize`.
fn woff1(orig_length: u32, data: &[u8]) -> Vec<u8> {
    let total = 12 + 16 + orig_length.next_multiple_of(4);
    let mut file = Vec::new();
    file.extend_from_slice(b"wOFF");
    file.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    file.extend_from_slice(&(64 + data.len() as u32).next_multiple_of(4).to_be_bytes());
    file.extend_from_slice(&1_u16.to_be_bytes());
    file.extend_from_slice(&0_u16.to_be_bytes());
    file.extend_from_slice(&total.to_be_bytes());
    file.extend_from_slice(&1_u16.to_be_bytes());
    file.resize(44, 0);
    file.extend_from_slice(b"zzzz");
    file.extend_from_slice(&64_u32.to_be_bytes());
    file.extend_from_slice(&(data.len() as u32).to_be_bytes());
    file.extend_from_slice(&orig_length.to_be_bytes());
    file.extend_from_slice(&0_u32.to_be_bytes());
    file.extend_from_slice(data);
    file.resize(file.len().next_multiple_of(4), 0);
    file
}

/// A zlib stream that inflates to `1 + 258 * copies` zero bytes: one
/// fixed-Huffman block of a literal zero, then `copies` copies of the 258
/// bytes before it at distance 1, 13 bits each.
fn zeros_zlib(copies: usize) -> Vec<u8> {
    struct Bits {
        out: Vec<u8>,
        held: u64,
        count: u32,
    }
    impl Bits {
        /// Deflate packs fields from the least significant bit.
        fn put(&mut self, value: u32, bits: u32) {
            self.held |= u64::from(value) << self.count;
            self.count += bits;
            while self.count >= 8 {
                self.out.push(self.held as u8);
                self.held >>= 8;
                self.count -= 8;
            }
        }
    }
    // A Huffman code goes in from its most significant bit.
    let code = |value: u32, bits: u32| value.reverse_bits() >> (32 - bits);
    let mut bits = Bits {
        out: vec![0x78, 0x01],
        held: 0,
        count: 0,
    };
    // The last block, of fixed codes.
    bits.put(1, 1);
    bits.put(1, 2);
    // Literal 0, then length 258 (symbol 285) at distance 1 (code 0).
    bits.put(code(0x30, 8), 8);
    let copy = code(0xc5, 8) | (code(0, 5) << 8);
    for _ in 0..copies {
        bits.put(copy, 13);
    }
    // End of block (symbol 256).
    bits.put(code(0, 7), 7);
    bits.put(0, 7);
    let mut out = bits.out;
    // Adler-32 of zeros: 1, and the length.
    let length = 1 + 258 * copies as u64;
    out.extend_from_slice(&((((length % 65_521) as u32) << 16) | 1).to_be_bytes());
    out
}

/// The E4-09 review's WOFF bombs: wuff sizes its buffers by a file's
/// headers, so the engine reads them first and refuses a face that claims
/// more than `MAX_RESOURCE_BYTES` without decompressing it, and keeps
/// refusing it, without reserving a large block.
#[test]
fn woff_faces_that_claim_too_much_are_refused_before_they_unwrap() {
    // 76 bytes that claim a table of 3.75 GiB.
    let claims = woff1(
        0xf000_0000,
        &[
            0x78, 0x9c, 0x63, 0x60, 0x40, 0x05, 0x00, 0x00, 0x10, 0x00, 0x01,
        ],
    );
    assert_eq!(claims.len(), 76);
    // 1.7 MB that inflate to 256 MiB.
    let copies = 1_040_447;
    let bomb = woff1(1 + 258 * copies as u32, &zeros_zlib(copies));
    // A WOFF2 directory whose `cmap` claims 1 GiB.
    let mut woff2 = b"wOF2\0\x01\0\0".to_vec();
    woff2.extend_from_slice(&[0; 4]);
    woff2.extend_from_slice(&1_u16.to_be_bytes());
    woff2.resize(48, 0);
    woff2.extend_from_slice(&[0x00, 0x84, 0x80, 0x80, 0x80, 0x00]);

    let mut fonts = Fonts::dejavu();
    for (id, bytes) in [("claims", claims), ("bomb", bomb), ("woff2", woff2)] {
        let sha256 = sha256_hex(&bytes);
        fonts
            .store
            .put(&sha256, "font/woff", bytes)
            .expect("stored");
        fonts.fonts.push(font(id, json!({ "resource": sha256 })));
    }
    let mut engine = TextEngine::new();
    let large = large_blocks();
    for (index, id) in ["claims", "bomb", "woff2"].into_iter().enumerate() {
        let story = story(json!({ "font": id }), "abc", Value::Null, Value::Null);
        for _ in 0..2 {
            let error = engine
                .lay_out(&fonts.request(&story, 10_000.0))
                .expect_err("refused");
            assert_eq!(
                (error.code, error.font, error.run),
                (LayoutErrorCode::FontTooLarge, Some(2 + index), None),
                "{id}"
            );
        }
    }
    assert_eq!(large_blocks(), large);
    // The engine still lays out its other faces.
    let fine = story(json!({}), "abc", Value::Null, Value::Null);
    lay_out(&mut engine, &fonts.request(&fine, 10_000.0));
}

/// A font collection of one face whose `records` table records all name
/// one table of `table` zero bytes: the face they make is `records` times
/// that table, and no font.
fn collection_sharing_one_table(records: u16, table: usize) -> Vec<u8> {
    let tables_at = 16 + 12 + 16 * u32::from(records);
    let mut file = Vec::new();
    file.extend_from_slice(b"ttcf");
    for field in [0x0001_0000_u32, 1, 16, 0x0001_0000] {
        file.extend_from_slice(&field.to_be_bytes());
    }
    file.extend_from_slice(&records.to_be_bytes());
    file.extend_from_slice(&[0; 6]);
    for tag in 1..=u32::from(records) {
        for field in [tag, 0, tables_at, table as u32] {
            file.extend_from_slice(&field.to_be_bytes());
        }
    }
    file.resize(file.len() + table, 0);
    file
}

/// The fonts `f0`, the Book face, and `collection`, the face of `bytes`.
fn with_collection(bytes: Vec<u8>) -> Fonts {
    let mut fonts = Fonts::new(&[("f0", "dejavu-sans-400.ttf")]);
    let sha256 = sha256_hex(&bytes);
    fonts
        .store
        .put(&sha256, "font/collection", bytes)
        .expect("stored");
    fonts
        .fonts
        .push(font("collection", json!({ "resource": sha256 })));
    fonts
}

/// A collection's first face must fit where an unwrapped face does, however
/// often its records name one table: 82 KB whose 4,096 records name one
/// 16 KiB table make a face of 64 MiB, refused before it is cut out.
#[test]
fn a_collection_whose_records_repeat_a_table_is_held_to_the_cap() {
    let fonts = with_collection(collection_sharing_one_table(4096, 16 << 10));
    let story = story(
        json!({ "font": "collection" }),
        "abc",
        Value::Null,
        Value::Null,
    );
    let large = large_blocks();
    let error = TextEngine::new()
        .lay_out(&fonts.request(&story, 10_000.0))
        .expect_err("refused");
    assert_eq!(
        (error.code, error.font),
        (LayoutErrorCode::FontTooLarge, Some(1))
    );
    assert_eq!(large_blocks(), large);
}

/// A face refused for its own bytes stays refused: a later layout gets the
/// same error without the face being read again. 64 KB whose 3,000 records
/// name one 16 KiB table make a face of 47 MiB, under the limit, which is
/// cut out of its collection once, a large block, and is no font.
#[test]
fn a_face_refused_for_its_bytes_is_not_read_again() {
    let fonts = with_collection(collection_sharing_one_table(3000, 16 << 10));
    let story = story(
        json!({ "font": "collection" }),
        "abc",
        Value::Null,
        Value::Null,
    );
    let mut engine = TextEngine::new();
    let mut counts = Vec::new();
    for _ in 0..3 {
        let large = large_blocks();
        let error = engine
            .lay_out(&fonts.request(&story, 10_000.0))
            .expect_err("refused");
        assert_eq!(
            (error.code, error.font),
            (LayoutErrorCode::FontUnreadable, Some(1))
        );
        counts.push(large_blocks() - large);
    }
    assert!(counts[0] > 0, "{counts:?}");
    assert_eq!(&counts[1..], [0, 0]);
    // A new engine reads it again.
    let large = large_blocks();
    let _ = TextEngine::new().lay_out(&fonts.request(&story, 10_000.0));
    assert!(large_blocks() > large);
}

/// A face of `tables` empty tables, each a distinct tag in order, and no
/// `name` table.
fn nameless(tables: u16) -> Vec<u8> {
    let mut file = vec![0, 1, 0, 0];
    file.extend_from_slice(&tables.to_be_bytes());
    file.extend_from_slice(&[0; 6]);
    for index in 0..u32::from(tables) {
        let tag = [
            b'a' + (index / 6760 % 26) as u8,
            b'a' + (index / 260 % 26) as u8,
            b'a' + (index / 10 % 26) as u8,
            b'0' + (index % 10) as u8,
        ];
        file.extend_from_slice(&tag);
        file.extend_from_slice(&[0; 12]);
    }
    file
}

/// A face without a `name` table that has too many tables for one more to
/// be counted in its header (story E4-12 gives such a face an empty `name`
/// table when it can) is refused, as fontique refuses a face without one,
/// in every build and without a panic: 4,096 tables, and 65,535, a table
/// directory of 1 MiB.
#[test]
fn a_nameless_face_of_too_many_tables_is_unreadable() {
    let story = story(
        json!({ "font": "collection" }),
        "abc",
        Value::Null,
        Value::Null,
    );
    for tables in [4096, 65_535] {
        let fonts = with_collection(nameless(tables));
        let error = TextEngine::new()
            .lay_out(&fonts.request(&story, 10_000.0))
            .expect_err("refused");
        assert_eq!(
            (error.code, error.font),
            (LayoutErrorCode::FontUnreadable, Some(1)),
            "{tables} tables"
        );
    }
}

/// A collection lays out as its first face alone (v5 draws the first face):
/// a character the first face lacks draws its `.notdef`, not the next
/// face's glyph. `dejavu-sans-collection.ttc` holds
/// `dejavu-sans-no-u2010.ttf` and a face with only the space and `A` to `Z`.
#[test]
fn a_collection_lays_out_as_its_first_face() {
    let text = "Abc Def";
    let story = story(json!({}), text, Value::Null, Value::Null);
    let laid = |file: &str| {
        let fonts = Fonts::new(&[("f0", file)]);
        let layout = lay_out(&mut TextEngine::new(), &fonts.request(&story, 100_000.0));
        let paragraph = &layout.paragraphs[0].layout;
        (
            paragraph.lines.clone(),
            paragraph.clusters.clone(),
            paragraph.glyphs.clone(),
        )
    };
    let collection = laid("dejavu-sans-collection.ttc");
    assert_eq!(collection, laid("dejavu-sans-no-u2010.ttf"));
    let missing: Vec<&str> = collection
        .1
        .iter()
        .filter(|cluster| cluster.flags.contains(ClusterFlags::MISSING))
        .map(|cluster| &text[cluster.text.bytes()])
        .collect();
    assert_eq!(missing, ["A", "D"]);
}

/// A document's own data must have its resource's hash: other bytes are
/// refused, and do not become the face that later documents get under it.
#[test]
fn a_documents_data_must_have_its_hash() {
    use base64::Engine as _;
    let book = face_bytes("dejavu-sans-400.ttf");
    let sha256 = sha256_hex(&book);
    let resource = |bytes: &[u8]| -> Resource {
        serde_json::from_value(json!({
            "sha256": sha256,
            "mediaType": "font/ttf",
            "byteLength": bytes.len(),
            "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
        }))
        .expect("a resource")
    };
    fn request<'a>(
        story: &'a Story,
        fonts: &'a [Font],
        resources: &'a [Resource],
    ) -> LayoutRequest<'a> {
        LayoutRequest {
            story,
            fonts,
            sources: FontSources {
                store: None,
                resources,
            },
            width: 100_000.0,
            wrap: true,
            scale: 1.0,
        }
    }
    let fonts = [font("f0", json!({ "resource": sha256 }))];
    let story = story(json!({}), "Kiln notes", Value::Null, Value::Null);
    let mut engine = TextEngine::new();
    let bold = [resource(&face_bytes("dejavu-sans-700.ttf"))];
    let error = engine
        .lay_out(&request(&story, &fonts, &bold))
        .expect_err("refused");
    assert_eq!(
        (error.code, error.font),
        (LayoutErrorCode::ResourceHashMismatch, Some(0))
    );
    let honest = [resource(&book)];
    let laid = lay_out(&mut engine, &request(&story, &fonts, &honest));
    let stored = Fonts::new(&[("f0", "dejavu-sans-400.ttf")]);
    let expected = lay_out(&mut TextEngine::new(), &stored.request(&story, 100_000.0));
    assert_eq!(laid.paragraphs, expected.paragraphs);
}

/// Unwrapped lines break only at forced breaks and are aligned in the box;
/// one wider than the box starts at its left edge.
#[test]
fn unwrapped_lines_keep_to_one_line_and_align_in_the_box() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let text = "A line far wider than its narrow box";
    for (align, fits_at) in [("left", 0.0), ("center", 0.5), ("right", 1.0)] {
        let story = story(json!({ "align": align }), text, Value::Null, Value::Null);
        let mut request = fonts.request(&story, 20_000.0);
        request.wrap = false;
        let layout = lay_out(&mut engine, &request);
        let line = &layout.paragraphs[0].layout.lines[0];
        assert_eq!(layout.lines().count(), 1);
        assert!(line.width > 20_000.0);
        assert!(line.x.abs() < 1e-3, "{align}: {}", line.x);
        request.width = 200_000.0;
        let layout = lay_out(&mut engine, &request);
        let line = &layout.paragraphs[0].layout.lines[0];
        assert!(
            (line.x - (200_000.0 - line.width) * fits_at).abs() < 1e-2,
            "{align}"
        );
    }
}

/// The clusters of each line tile it in visual order, cover the text once,
/// in UTF-8 and UTF-16, and hold their glyphs; a character outside the
/// Basic Multilingual Plane counts two UTF-16 units (story E4-14's table).
#[test]
fn clusters_tile_their_lines_and_cover_the_text_once() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let text = "Кружка 😀 ffi fl Ωμέγα — «grès» Thé\u{AD}ière\u{202F}!\nβ";
    let story = story(
        json!({ "align": "center", "letterSpacing": 80 }),
        text,
        Value::Null,
        Value::Null,
    );
    for width in [9000.0, 23_000.0, 90_000.0] {
        let layout = lay_out(&mut engine, &fonts.request(&story, width));
        let mut covered = Vec::new();
        for placed in &layout.paragraphs {
            let paragraph = &placed.layout;
            for line in &paragraph.lines {
                let clusters =
                    &paragraph.clusters[line.clusters.start as usize..line.clusters.end as usize];
                let mut x = line.x;
                for (offset, cluster) in clusters.iter().enumerate() {
                    assert!((cluster.x - x).abs() < 1e-2, "clusters tile the line");
                    x += cluster.advance;
                    let range = cluster.text.offset_by(placed.start);
                    covered.push((range.start, range.end));
                    assert_eq!(
                        text[..range.start.byte as usize].encode_utf16().count(),
                        range.start.utf16 as usize
                    );
                    for glyph in &paragraph.glyphs
                        [cluster.glyphs.start as usize..cluster.glyphs.end as usize]
                    {
                        assert_eq!(glyph.cluster, line.clusters.start + offset as u32);
                    }
                    // A cluster of one glyph starts it.
                    if cluster.glyphs.len() == 1 && !cluster.flags.contains(ClusterFlags::RTL) {
                        let glyph = paragraph.glyphs[cluster.glyphs.start as usize];
                        assert!(
                            (glyph.x - cluster.x).abs() < 1.0,
                            "{:?}",
                            &text[range.bytes()]
                        );
                    }
                }
                let runs = &paragraph.glyph_runs
                    [line.glyph_runs.start as usize..line.glyph_runs.end as usize];
                let glyphs: usize = runs.iter().map(|run| run.glyphs.len()).sum();
                let held: usize = clusters.iter().map(|c| c.glyphs.len()).sum();
                assert_eq!(glyphs, held);
            }
        }
        covered.sort_by_key(|&(start, _)| start.byte);
        let mut at = 0;
        for (start, end) in covered {
            // The line feed between paragraphs is in no cluster.
            if text[at as usize..].starts_with('\n') && start.byte == at + 1 {
                at += 1;
            }
            assert_eq!(start.byte, at);
            at = end.byte;
        }
        assert_eq!(at as usize, text.len());
        let emoji = layout.paragraphs[0]
            .layout
            .clusters
            .iter()
            .find(|c| &text[c.text.bytes()] == "😀")
            .expect("the emoji's cluster");
        assert_eq!(emoji.text.end.utf16 - emoji.text.start.utf16, 2);
        assert!(emoji.flags.contains(ClusterFlags::MISSING));
    }
}

/// Greek and Cyrillic, scripts 1.0 supports, lay out in DejaVu Sans with
/// nothing missing.
#[test]
fn greek_and_cyrillic_lay_out() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let text = "Ελληνικά κεραμικά και Кириллица керамика";
    let story = story(
        json!({ "align": "justify" }),
        text,
        Value::Null,
        Value::Null,
    );
    let layout = lay_out(&mut engine, &fonts.request(&story, 40_000.0));
    let paragraph = &layout.paragraphs[0].layout;
    assert!(paragraph.lines.len() >= 2);
    assert!(
        paragraph
            .clusters
            .iter()
            .all(|c| !c.flags.contains(ClusterFlags::MISSING))
    );
    assert_eq!(paragraph.clusters.len(), text.chars().count());
    let words = paragraph
        .clusters
        .iter()
        .filter(|c| {
            c.flags.contains(ClusterFlags::WORD_START) && !c.flags.contains(ClusterFlags::SPACE)
        })
        .count();
    assert_eq!(words, 5);
}

/// The errors, each with where it is.
#[test]
fn errors_name_their_code_font_and_run() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let error = |engine: &mut TextEngine, request: &LayoutRequest<'_>| {
        let error = engine.lay_out(request).expect_err("an error");
        (error.code, error.font, error.run)
    };

    let unknown = story(
        json!({ "font": "nowhere" }),
        "abc",
        Value::Null,
        Value::Null,
    );
    assert_eq!(
        error(&mut engine, &fonts.request(&unknown, 10_000.0)),
        (LayoutErrorCode::UnknownFont, None, None)
    );
    let unknown_run = story(
        json!({}),
        "abc",
        json!([{ "text": "a" }, { "text": "bc", "font": "nowhere" }]),
        Value::Null,
    );
    assert_eq!(
        error(&mut engine, &fonts.request(&unknown_run, 10_000.0)),
        (LayoutErrorCode::UnknownFont, None, Some(1))
    );
    let short = story(json!({}), "abc", json!([{ "text": "ab" }]), Value::Null);
    assert_eq!(
        error(&mut engine, &fonts.request(&short, 10_000.0)).0,
        LayoutErrorCode::StoryRuns
    );

    let mut more = Fonts::dejavu();
    more.fonts
        .push(font("bitmap", json!({ "builtin": "bitmap-8x8" })));
    more.fonts
        .push(font("gone", json!({ "resource": "0".repeat(64) })));
    let junk = b"not a font at all".to_vec();
    let junk_sha = sha256_hex(&junk);
    more.store.put(&junk_sha, "font/ttf", junk).expect("stored");
    more.fonts
        .push(font("junk", json!({ "resource": junk_sha })));
    let woff = [b"wOF2".as_slice(), &[0; 60]].concat();
    let woff_sha = sha256_hex(&woff);
    more.store
        .put(&woff_sha, "font/woff2", woff)
        .expect("stored");
    more.fonts
        .push(font("bad-woff", json!({ "resource": woff_sha })));
    for (id, index, code) in [
        // Text in the bitmap face needs a dpi, which only a frame's layout
        // has (story E4-51).
        ("bitmap", 2, LayoutErrorCode::BitmapNoDpi),
        ("gone", 3, LayoutErrorCode::ResourceMissing),
        ("junk", 4, LayoutErrorCode::FontUnreadable),
        ("bad-woff", 5, LayoutErrorCode::FontUnreadable),
    ] {
        let story = story(
            json!({}),
            "abc",
            json!([{ "text": "ab" }, { "text": "c", "font": id }]),
            Value::Null,
        );
        assert_eq!(
            error(&mut engine, &more.request(&story, 10_000.0)),
            (code, Some(index), Some(1)),
            "{id}"
        );
    }

    let fine = story(json!({}), "abc", Value::Null, Value::Null);
    for (width, scale) in [
        (f32::NAN, 1.0),
        (-1.0, 1.0),
        (10.0, 0.0),
        (10.0, f32::INFINITY),
    ] {
        let mut request = fonts.request(&fine, width);
        request.scale = scale;
        assert_eq!(error(&mut engine, &request).0, LayoutErrorCode::OutOfRange);
    }

    // A face the engine already holds is still a missing resource for a
    // document whose store lacks it.
    lay_out(&mut engine, &fonts.request(&fine, 10_000.0));
    let empty = Fonts {
        fonts: fonts.fonts.clone(),
        store: ResourceStore::new(),
    };
    assert_eq!(
        error(&mut engine, &empty.request(&fine, 10_000.0)),
        (LayoutErrorCode::ResourceMissing, Some(0), None)
    );
    for code in [
        LayoutErrorCode::ResourceMissing,
        LayoutErrorCode::ResourceHashMismatch,
        LayoutErrorCode::FontUnreadable,
        LayoutErrorCode::FontTooLarge,
        LayoutErrorCode::UnknownFont,
        LayoutErrorCode::BitmapNoDpi,
        LayoutErrorCode::StoryRuns,
        LayoutErrorCode::OutOfRange,
    ] {
        assert!(code.as_str().contains('.') && code.message().ends_with('.'));
    }
}

/// `retain_faces` drops the faces of the resources it does not keep, and
/// what the engine refused of them, and makes the font collection anew with
/// the faces it keeps alone; those lay out as before in the new collection,
/// and a dropped face is read again, laying out as it did.
#[test]
fn a_face_dropped_from_the_engine_is_read_again() {
    let fonts = Fonts::dejavu();
    let bold = story(
        json!({ "font": "f1" }),
        "Speckled stoneware mug",
        Value::Null,
        Value::Null,
    );
    let book = story(
        json!({}),
        "Speckled stoneware mug",
        Value::Null,
        Value::Null,
    );
    let mut engine = TextEngine::new();
    let book_first = lay_out(&mut engine, &fonts.request(&book, 30_000.0));
    let bold_first = lay_out(&mut engine, &fonts.request(&bold, 30_000.0));
    assert_eq!(engine.faces(), 2);
    assert_eq!(engine.registered_families(), 2);
    let FontSource::Resource(kept) = &fonts.fonts[1].source else {
        panic!("a resource");
    };
    let kept = kept.as_str().to_owned();
    assert_eq!(engine.retain_faces(|sha256| sha256 == kept), 1);
    assert_eq!(engine.faces(), 1);
    assert_eq!(engine.registered_families(), 1);
    assert_eq!(engine.retain_faces(|sha256| sha256 == kept), 0);
    assert_eq!(engine.registered_families(), 1);
    engine.clear_cache();
    let paragraphs = |layout: &StoryLayout| -> Vec<ParagraphLayout> {
        layout
            .paragraphs
            .iter()
            .map(|paragraph| (*paragraph.layout).clone())
            .collect()
    };
    let bold_again = lay_out(&mut engine, &fonts.request(&bold, 30_000.0));
    assert_eq!(paragraphs(&bold_again), paragraphs(&bold_first));
    let book_again = lay_out(&mut engine, &fonts.request(&book, 30_000.0));
    assert_eq!(paragraphs(&book_again), paragraphs(&book_first));
    assert_eq!(engine.faces(), 2);
    assert_eq!(engine.registered_families(), 2);
    assert_eq!(engine.retain_faces(|_| false), 2);
    assert_eq!(engine.faces(), 0);
    assert_eq!(engine.registered_families(), 0);
}
