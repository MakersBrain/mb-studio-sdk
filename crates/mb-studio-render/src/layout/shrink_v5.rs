// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-10: shrink-to-fit's scale against v5's, on the corpus frames that
//! shrink, spike S2's 45 shrink-to-fit frames
//! (`fixtures/layout/s2/frames-200.json`, each one paragraph in DejaVu Sans
//! without runs, line height 1100), and on nine one-line frames bound by
//! their height, which no corpus frame is.
//!
//! v5 prints such a frame, which the projection makes a text element without
//! runs, through `v5/render.rs`'s `text_embedded`: the size rounded to whole
//! dots at the profile's dpi (at least 8), started at the box's height and
//! stepped down one dot at a time while the text, shaped by rustybuzz as one
//! line, is wider than the box or the size is taller than it. The search of
//! `layout_frame` keeps micrometres and steps by permille, and fits one line
//! by its size, as v5 does, whatever its line height (decision 16 of the E4
//! stories). `shrink-v5.json` in `fixtures/layout/frames/` records both at
//! 203 dpi, the corpus's thermal dpi, and why they differ (that folder's
//! README); `UPDATE_LAYOUT=1 cargo test -p mb-studio-render --all-features
//! --lib shrink_v5` rewrites it.

use serde_json::{Value, json};

use super::{
    FontSources, FrameContext, FrameLayout, Overflow, TextEngine, TextFrame, VerticalAlign,
};
use crate::model::{Font, Story};
use crate::store::{ResourceStore, sha256_hex};
use crate::v5::render::{embedded_advance, micrometres_to_dots};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout");
const DPI: u16 = 203;
const FACES: [&str; 2] = ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"];

/// The frames bound by their height: a text in DejaVu Sans Book and its box,
/// in micrometres, each laid out at a size 1.5 times the box's height, so
/// that both v5 and E4-10 shrink it to the box's height.
const HEIGHT_BOUND: [(&str, i64, i64); 3] = [
    ("Mug", 30_000, 4_000),
    ("4.50", 40_000, 9_000),
    ("SALE", 50_000, 10_000),
];

/// v5's size in dots for a text of `size` micrometres in a box of `width`
/// by `height` micrometres, at the start of its search and at its end, as
/// `text_embedded` steps it.
fn v5_sizes(
    face: &rustybuzz::Face<'_>,
    text: &str,
    size: i64,
    width: i64,
    height: i64,
) -> (i32, i32) {
    let dots = |micrometres: i64| micrometres_to_dots(micrometres, DPI);
    let w = dots(width).max(1) as i32;
    let h = dots(height).max(1) as i32;
    let start = dots(size).max(8) as i32;
    let mut size = start.min(h.max(1));
    while size > 1 && (embedded_advance(face, text, size, 0) > w || size > h) {
        size -= 1;
    }
    (start, size)
}

/// `story` laid out by `engine` in a shrink-to-fit frame `width` by `height`
/// micrometres, aligned to its top, without an inset.
fn shrink(
    engine: &mut TextEngine,
    store: &ResourceStore,
    fonts: &[Font],
    story: &Story,
    width: i64,
    height: i64,
) -> FrameLayout {
    super::layout_frame(
        &TextFrame {
            width: width as u64,
            height: height as u64,
            inset: 0,
            overflow: Overflow::ShrinkToFit,
            vertical_align: VerticalAlign::Top,
        },
        story,
        fonts,
        &mut FrameContext {
            engine,
            sources: FontSources {
                store: Some(store),
                resources: &[],
            },
            scale: None,
            dpi: None,
        },
    )
    .expect("the frame lays out")
}

/// What binds a frame one line tall that E4-10 laid out at `permille`, of a
/// text `size` micrometres before scaling, in a box `height` tall: nothing,
/// or the size the next permille would give, taller than the box, else the
/// width.
fn e4_binds(permille: u16, size: i64, height: i64) -> &'static str {
    if permille == 1000 {
        "none"
    } else if size as f64 * (f64::from(permille) + 1.0) / 1000.0 > height as f64 {
        "height"
    } else {
        "width"
    }
}

/// What binds v5's size of `fitted` dots, started at `start`, in a box
/// `height` micrometres tall.
fn v5_binds(start: i32, fitted: i32, height: i64) -> &'static str {
    if fitted == start {
        "none"
    } else if fitted + 1 > micrometres_to_dots(height, DPI) as i32 {
        "height"
    } else {
        "width"
    }
}

#[test]
fn shrink_to_fit_against_v5_on_the_corpus_frames_that_shrink() {
    let bytes: Vec<Vec<u8>> = FACES
        .iter()
        .map(|file| std::fs::read(format!("{FIXTURES}/fonts/{file}")).expect("a face"))
        .collect();
    let mut store = ResourceStore::new();
    let mut fonts: Vec<Font> = Vec::new();
    for (index, face) in bytes.iter().enumerate() {
        let sha256 = sha256_hex(face);
        store
            .put(&sha256, "font/ttf", face.clone())
            .expect("the store takes the face");
        fonts.push(
            serde_json::from_value(json!({
                "id": format!("f{index}"), "family": "DejaVu Sans", "weight": 400,
                "style": "normal", "source": { "resource": sha256 },
            }))
            .expect("a font"),
        );
    }
    let shapers: Vec<rustybuzz::Face<'_>> = bytes
        .iter()
        .map(|face| rustybuzz::Face::from_slice(face, 0).expect("an OpenType face"))
        .collect();
    let read = |file: &str| -> Vec<Value> {
        serde_json::from_str(
            &std::fs::read_to_string(format!("{FIXTURES}/s2/{file}")).expect("S2's data"),
        )
        .expect("JSON")
    };
    let frames = read("frames-200.json");
    let s2_lines = read("lines-s2.json");
    let mut engine = TextEngine::new();
    let mut records = Vec::new();
    let dot = 25_400.0 / f64::from(DPI);
    for (frame, s2) in frames.iter().zip(&s2_lines) {
        if frame["overflow"] != "shrink-to-fit" {
            continue;
        }
        let number = |value: &Value| value.as_i64().expect("a whole number");
        let (width, height) = (number(&frame["width"]), number(&frame["height"]));
        let defaults = &frame["defaults"];
        let font = number(&defaults["font"]) as usize;
        let size = number(&defaults["size"]);
        let text = frame["text"].as_str().expect("text");
        // Every corpus frame that shrinks is one paragraph without runs or
        // letter spacing, which v5 shrinks in `text_embedded`.
        assert!(frame["runs"].as_array().is_some_and(Vec::is_empty));
        assert!(!text.contains('\n') && defaults.get("letterSpacing").is_none());
        let story: Story = serde_json::from_value(json!({
            "id": "story", "text": text,
            "defaults": {
                "font": format!("f{font}"), "size": size,
                "align": defaults["align"], "lineHeight": defaults["lineHeight"],
            },
        }))
        .expect("a story");
        let laid = shrink(&mut engine, &store, &fonts, &story, width, height);
        let permille = laid.scale.expect("a scale");
        let line = &laid.story.paragraphs[0].layout.lines[0];
        // What the scale above E4-10's would break: the width, or the height.
        let binds = e4_binds(permille, size, height);
        let (start, fitted) = v5_sizes(&shapers[font], text, size, width, height);
        let v5_binds = v5_binds(start, fitted, height);
        let e4_size = size as f64 * f64::from(permille) / 1000.0;
        let v5_size = f64::from(fitted) * 25_400.0 / f64::from(DPI);
        // What the README says of the two: the same frames shrink, each for
        // its width; E4-10's scale is S2's closed form floored to a permille;
        // v5's size, in whole dots, is at most one dot smaller when it
        // shrinks, and within half a dot, its rounding, when it does not.
        let name = frame["name"].as_str().expect("a name");
        assert_eq!(binds, v5_binds, "{name}");
        let closed = s2["scale"].as_f64().expect("S2's scale");
        assert_eq!(
            u32::from(permille),
            ((closed * 1000.0).floor() as u32).min(1000),
            "{name}"
        );
        if permille < 1000 {
            assert!(v5_size <= e4_size && e4_size - v5_size < dot, "{name}");
        } else {
            assert!((v5_size - e4_size).abs() <= dot / 2.0, "{name}");
        }
        let round = |value: f64| (value * 10.0).round() / 10.0;
        records.push(json!({
            "name": frame["name"],
            "box": [width, height],
            "size": size,
            "e4": {
                "permille": permille,
                "size": round(e4_size),
                "lineWidth": round(f64::from(line.natural_width)),
                "lineHeight": round(f64::from(laid.story.height)),
                "binds": binds,
            },
            "v5": {
                "startDots": start,
                "dots": fitted,
                "size": round(v5_size),
                "binds": v5_binds,
            },
            "s2": s2["scale"],
            "v5OverE4": (v5_size / e4_size * 1000.0).round() / 1000.0,
        }));
    }
    assert_eq!(records.len(), 45);
    // The frames bound by their height, which no corpus frame is: E4-10's
    // size is within one dot of v5's, whatever the line height, for one
    // line fits by its size (decision 16).
    for (text, width, height) in HEIGHT_BOUND {
        let size = height * 3 / 2;
        for line_height in [1000, 1100, 1200] {
            let story: Story = serde_json::from_value(json!({
                "id": "story", "text": text,
                "defaults": { "font": "f0", "size": size, "lineHeight": line_height },
            }))
            .expect("a story");
            let laid = shrink(&mut engine, &store, &fonts, &story, width, height);
            let permille = laid.scale.expect("a scale");
            let line = &laid.story.paragraphs[0].layout.lines[0];
            let binds = e4_binds(permille, size, height);
            let (start, fitted) = v5_sizes(&shapers[0], text, size, width, height);
            let v5_binds = v5_binds(start, fitted, height);
            let e4_size = size as f64 * f64::from(permille) / 1000.0;
            let v5_size = f64::from(fitted) * 25_400.0 / f64::from(DPI);
            let case = format!("{text:?} at {line_height}");
            assert_eq!((binds, v5_binds), ("height", "height"), "{case}");
            assert!((v5_size - e4_size).abs() < dot, "{case}");
            assert!(laid.overflows && laid.dropped() == 0, "{case}");
            let round = |value: f64| (value * 10.0).round() / 10.0;
            records.push(json!({
                "set": "height",
                "name": format!("{text} at {line_height}"),
                "box": [width, height],
                "size": size,
                "lineHeightPermille": line_height,
                "e4": {
                    "permille": permille,
                    "size": round(e4_size),
                    "lineWidth": round(f64::from(line.natural_width)),
                    "lineHeight": round(f64::from(laid.story.height)),
                    "binds": binds,
                },
                "v5": {
                    "startDots": start,
                    "dots": fitted,
                    "size": round(v5_size),
                    "binds": v5_binds,
                },
                "v5OverE4": (v5_size / e4_size * 1000.0).round() / 1000.0,
            }));
        }
    }
    let written = format!(
        "[\n{}\n]\n",
        records
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join(",\n")
    );
    let path = format!("{FIXTURES}/frames/shrink-v5.json");
    if std::env::var_os("UPDATE_LAYOUT").is_some() {
        std::fs::write(&path, &written).expect("write the record");
    }
    assert!(
        std::fs::read_to_string(&path).expect("the record") == written,
        "fixtures/layout/frames/shrink-v5.json differs; rerun with UPDATE_LAYOUT=1 and review"
    );
}
