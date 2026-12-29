// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-51 in the layout and the scene: a story that mixes the built-in
//! bitmap face with an outline face, laid out by `layout_frame` at 203 dpi
//! and drawn by the scene. Where its lines break, the characters its glyph
//! runs and pieces hold, the direction of its text in the bitmap face
//! beside right-to-left text, and how a line ends in that face.
//!
//! The outline faces are subsets of DejaVu Sans in `fixtures/layout/fonts/`
//! (that folder's README): `dejavu-sans-400.ttf`, and
//! `dejavu-sans-no-space.ttf`, which has neither a space nor a word joiner,
//! nor a left-to-right mark. The crate archive, which cannot build
//! `text-layout`, leaves this file and the fixtures out.

use base64::Engine as _;
use mb_studio_render::layout::{
    ClusterFlags, FontSources, FrameContext, FrameLayout, TextEngine, TextFrame, layout_frame,
};
use mb_studio_render::model::{Container, DocumentLimits, Element, StudioDocument, validate_value};
use mb_studio_render::scene::{Item, SceneOptions, build_page_by_id};
use mb_studio_render::store::sha256_hex;
use serde_json::{Value, json};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout/fonts");

/// The bitmap face, `bm`; DejaVu Sans Book, `dv`; and the same without a
/// space, a word joiner or a left-to-right mark, `ns`. Each outline face
/// with its resource, its bytes in the document.
fn faces() -> (Vec<Value>, Vec<Value>) {
    let mut fonts = vec![json!({
        "id": "bm", "family": "Built-in 8x8", "weight": 400, "style": "normal",
        "source": { "builtin": "bitmap-8x8" },
    })];
    let mut resources = Vec::new();
    for (id, file) in [
        ("dv", "dejavu-sans-400.ttf"),
        ("ns", "dejavu-sans-no-space.ttf"),
    ] {
        let bytes = std::fs::read(format!("{FONTS}/{file}")).expect("a face");
        let sha256 = sha256_hex(&bytes);
        resources.push(json!({
            "sha256": sha256, "name": file, "mediaType": "font/ttf",
            "byteLength": bytes.len(),
            "dataBase64": base64::engine::general_purpose::STANDARD.encode(&bytes),
        }));
        fonts.push(json!({
            "id": id, "family": id, "weight": 400, "style": "normal",
            "source": { "resource": sha256 },
        }));
    }
    (fonts, resources)
}

/// A 203 dpi thermal page holding one text frame, `width` micrometres wide
/// and 40 mm tall, top-aligned, that `overflow`s, its story `text` in `dv`
/// at 3 mm unless `defaults` say otherwise, with `runs` when not `null`.
fn document(
    width: i64,
    overflow: &str,
    defaults: Value,
    text: &str,
    runs: Value,
) -> StudioDocument {
    let (fonts, resources) = faces();
    let mut merged = json!({ "font": "dv", "size": 3000 });
    for (key, value) in defaults.as_object().expect("defaults") {
        merged[key] = value.clone();
    }
    let mut story = json!({ "id": "s0", "defaults": merged, "text": text });
    if !runs.is_null() {
        story["runs"] = runs;
    }
    let value = json!({
        "format": "makersbrain.studio", "version": 6, "id": "mixed", "title": "Mixed",
        "createdAt": "2026-12-29T10:00:00Z", "modifiedAt": "2026-12-29T10:00:00Z",
        "display": { "unit": "mm" },
        "pages": [{
            "id": "p1", "size": { "width": 100000, "height": 80000 },
            "elements": [{
                "id": "t0", "type": "text", "story": "s0", "overflow": overflow,
                "verticalAlign": "top",
                "transform": { "x": 10000, "y": 10000, "width": width, "height": 40000 },
            }],
        }],
        "stories": [story], "fonts": fonts, "resources": resources,
        "outputs": [{
            "id": "o-thermal", "name": "Thermal", "kind": "thermal",
            "colour": { "space": "mono" }, "dpi": 203,
            "raster": { "dither": "threshold", "threshold": 128 },
            "printer": { "model": "m110" },
        }],
    });
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// The frame of `document` laid out at 203 dpi.
fn lay(document: &StudioDocument) -> FrameLayout {
    let element = &document.pages[0].elements[0];
    let Element::Text { .. } = element else {
        panic!("a text frame");
    };
    layout_frame(
        &TextFrame::of(element).expect("a frame"),
        &document.stories[0],
        &document.fonts,
        &mut FrameContext {
            engine: &mut TextEngine::new(),
            sources: FontSources {
                store: None,
                resources: &document.resources,
            },
            scale: None,
            dpi: Some(203),
        },
    )
    .expect("the frame lays out")
}

/// Each line's text.
fn lines(laid: &FrameLayout, text: &str) -> Vec<String> {
    laid.story
        .lines()
        .map(|(paragraph, line)| text[line.text.offset_by(paragraph.start).bytes()].to_owned())
        .collect()
}

/// The texts of the glyph runs the scene draws for the frame of `document`.
fn glyph_runs(document: &StudioDocument) -> Vec<String> {
    let scene = build_page_by_id(document, "p1", "o-thermal", &SceneOptions::default())
        .expect("the page builds");
    let mut runs = Vec::new();
    for item in &scene.items {
        let Item::Group(group) = item else { continue };
        for item in &group.items {
            if let Item::GlyphRun(run) = item {
                runs.push(run.text.clone());
            }
        }
    }
    runs
}

/// The text of each of the frame's pieces, line by line, and whether the
/// piece is in the bitmap face.
fn pieces(laid: &FrameLayout, text: &str) -> Vec<Vec<(String, bool)>> {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    laid.metrics()
        .lines
        .iter()
        .map(|line| {
            line.pieces
                .iter()
                .map(|piece| {
                    let range = piece.text.start.utf16 as usize..piece.text.end.utf16 as usize;
                    (
                        String::from_utf16(&utf16[range]).expect("UTF-16"),
                        piece.bitmap.is_some(),
                    )
                })
                .collect()
        })
        .collect()
}

/// The outline characters of `laid`, in visual order, each with how many
/// glyphs its cluster holds and its flags.
fn outline_clusters(laid: &FrameLayout, text: &str) -> Vec<(String, usize, ClusterFlags)> {
    let mut out = Vec::new();
    for paragraph in &laid.story.paragraphs {
        let layout = &paragraph.layout;
        for cluster in &layout.clusters {
            if layout.spans[cluster.span as usize].face.as_ref() == "bitmap-8x8" {
                continue;
            }
            out.push((
                text[cluster.text.offset_by(paragraph.start).bytes()].to_owned(),
                cluster.glyphs.len(),
                cluster.flags,
            ));
        }
    }
    out
}

/// The review of story E4-51: an outline character beside text in the
/// bitmap face keeps its glyph in a face that has neither a word joiner nor
/// a space. The layout keeps the two together with a word joiner, which
/// such a face shapes into the character after it, as a ligature that the
/// joiner's cluster starts: the character's cluster takes its glyphs. In
/// the glyph runs, the pieces and the clusters, every outline character is
/// drawn, as it is in a face with a space (`dv`).
#[test]
fn an_outline_character_beside_bitmap_text_keeps_its_glyph_in_a_face_without_a_joiner() {
    let cases = [
        (
            "cupAA",
            json!([{ "text": "cup", "font": "bm" }, { "text": "AA" }]),
            "AA",
        ),
        (
            "AAcupAA",
            json!([{ "text": "AA" }, { "text": "cup", "font": "bm" }, { "text": "AA" }]),
            "AAAA",
        ),
        (
            "EUR12,50",
            json!([{ "text": "EUR", "font": "bm" }, { "text": "12,50" }]),
            "12,50",
        ),
        (
            "12,50EUR",
            json!([{ "text": "12,50" }, { "text": "EUR", "font": "bm" }]),
            "12,50",
        ),
    ];
    for face in ["ns", "dv"] {
        for (text, runs, outline) in &cases {
            let document = document(
                60_000,
                "word-wrap",
                json!({ "font": face }),
                text,
                runs.clone(),
            );
            let laid = lay(&document);
            assert_eq!(lines(&laid, text), [*text], "{face} {text}");
            assert_eq!(glyph_runs(&document).concat(), *outline, "{face} {text}");
            let outline_pieces: String = pieces(&laid, text)[0]
                .iter()
                .filter(|(_, bitmap)| !bitmap)
                .map(|(text, _)| text.as_str())
                .collect();
            assert_eq!(outline_pieces, *outline, "{face} {text}");
            let clusters = outline_clusters(&laid, text);
            assert_eq!(
                clusters
                    .iter()
                    .map(|(text, ..)| text.as_str())
                    .collect::<String>(),
                *outline,
                "{face} {text}"
            );
            for (character, glyphs, flags) in &clusters {
                assert_eq!(*glyphs, 1, "{face} {text}: {character}");
                assert!(
                    !flags.contains(ClusterFlags::LIGATURE_CONTINUATION)
                        && !flags.contains(ClusterFlags::MISSING),
                    "{face} {text}: {character} {flags:?}"
                );
            }
        }
    }
}
