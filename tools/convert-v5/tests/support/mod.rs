// SPDX-License-Identifier: AGPL-3.0-or-later
//! Helpers shared by the converter's tests.
#![allow(dead_code)]

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate};
use mb_studio_render::project::{ProjectError, ProjectOptions, project_page};
use mb_studio_render::v5::{Document, raster::Dither, render};
use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The repository root.
pub fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `fixtures/<folder>` of this crate.
pub fn fixtures(folder: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(folder)
}

/// The corpus names: every `<name>.mbs.json` in `fixtures/v5`, in byte order.
pub fn corpus() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(fixtures("v5"))
        .expect("fixtures/v5")
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".mbs.json").map(str::to_owned))
        .collect();
    names.sort();
    assert_eq!(names.len(), 18, "the corpus has 18 files");
    names
}

/// The bytes of a corpus file.
pub fn corpus_file(name: &str) -> Vec<u8> {
    let path = fixtures("v5").join(format!("{name}.mbs.json"));
    fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// A v5 file whose v6 output is larger than the 16 MiB a flat file may be:
/// `product-label` with three more PNG resources of 4.5 MiB each (6 MiB of
/// base64, under v5's 8 MiB per resource), whose bytes differ so they are
/// not merged, then changed by `edit`. As a package's `document.json`,
/// without the resources' bytes, it is a few kilobytes.
pub fn over_flat_limit(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    use base64::Engine;
    let mut value: Value = serde_json::from_slice(&corpus_file("product-label")).unwrap();
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    for index in 0..3 {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        while bytes.len() < 4_500_000 {
            // A xorshift sequence: bytes that differ in every resource.
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.extend_from_slice(&state.to_le_bytes());
        }
        value["resources"].as_array_mut().unwrap().push(json!({
            "id": format!("large-{index}"),
            "mediaType": "image/png",
            "sha256": format!("{:x}", Sha256::digest(&bytes)),
            "dataBase64": base64::engine::general_purpose::STANDARD.encode(&bytes),
        }));
    }
    edit(&mut value);
    serde_json::to_vec(&value).unwrap()
}

/// Reads JSON and fails unless the keys of every object appear in code
/// point order, as written. A `serde_json::Value` cannot tell, because its
/// map sorts the keys again when it reads them.
struct SortedKeys;

impl<'de> Deserialize<'de> for SortedKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(SortedKeys)
    }
}

impl<'de> Visitor<'de> for SortedKeys {
    type Value = SortedKeys;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        let mut previous: Option<String> = None;
        while let Some(key) = map.next_key::<String>()? {
            if let Some(previous) = &previous
                && previous.as_str() >= key.as_str()
            {
                return Err(serde::de::Error::custom(format!(
                    "key {key:?} after {previous:?}"
                )));
            }
            map.next_value::<SortedKeys>()?;
            previous = Some(key);
        }
        Ok(SortedKeys)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<SortedKeys>()?.is_some() {}
        Ok(SortedKeys)
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(SortedKeys)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(SortedKeys)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(SortedKeys)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(SortedKeys)
    }

    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(SortedKeys)
    }

    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(SortedKeys)
    }
}

/// Fails unless every object in `json` has its keys in code point order.
pub fn assert_keys_sorted(json: &[u8]) {
    serde_json::from_slice::<SortedKeys>(json).unwrap_or_else(|error| panic!("{error}"));
    // And the checker does catch unsorted keys.
    assert!(serde_json::from_slice::<SortedKeys>(br#"{"b": 1, "a": 2}"#).is_err());
}

/// Fails unless `json` has the canonical layout: UTF-8, LF line ends, one
/// final newline, indents of two spaces, and the bytes the canonical writer
/// gives for the value they hold.
pub fn assert_canonical_text(json: &[u8]) {
    let text = std::str::from_utf8(json).expect("UTF-8");
    assert!(!text.contains('\r'), "CR in the output");
    assert!(!text.contains('\t'), "a tab in the layout");
    assert!(
        text.ends_with("}\n") && !text.ends_with("\n\n"),
        "one final newline"
    );
    for line in text.lines() {
        let indent = line.len() - line.trim_start_matches(' ').len();
        assert_eq!(indent % 2, 0, "odd indent: {line}");
    }
    // The exact read: serde_json would misread some path values (see the
    // README, "Reading numbers exactly").
    let value = convert_v5::json::parse(text).unwrap().to_value();
    assert_eq!(convert_v5::canonical::write(&value), json, "not canonical");
}

/// Checks a converted document against the whole `model::validate`: the
/// schema and the rules. `convert` refuses an output that fails it (E1-18),
/// so this checks that check from outside, on the bytes as written.
pub fn assert_valid(bytes: &[u8]) {
    validate(bytes, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"));
}

/// The variant names of `Dither`, spelled out so that a change to its
/// `Debug` output cannot change the thermal records.
fn dither_name(dither: Dither) -> String {
    match dither {
        Dither::Auto => "Auto".into(),
        Dither::Threshold(level) => format!("Threshold({level})"),
        Dither::Bayer2 => "Bayer2".into(),
        Dither::Bayer4 => "Bayer4".into(),
        Dither::FloydSteinberg => "FloydSteinberg".into(),
        Dither::Atkinson => "Atkinson".into(),
    }
}

/// A raster of the thermal records (`tests/thermal_records.rs`): `document`
/// rendered as the SDK renders it for every host
/// (`render::options_for_document`, then `render::render`), twice, which
/// must give the same, and described by the dither used, its size, its
/// black dots and the SHA-256 of the raster packed eight dots to a byte,
/// most significant bit first. A document the renderer refuses is described
/// by the error instead, as users get it.
pub fn raster_record(label: &str, document: &Document) -> Value {
    let options = render::options_for_document(document);
    let dither = dither_name(options.dither);
    let first = render::render(document, options);
    let again = render::render(document, render::options_for_document(document));
    match (first, again) {
        (Ok(raster), Ok(again)) => {
            assert_eq!(
                (raster.width, raster.height, &raster.pixels),
                (again.width, again.height, &again.pixels),
                "{label} renders differently the second time"
            );
            let packed = raster.pack_msb().unwrap();
            json!({
                "dither": dither,
                "width": raster.width,
                "height": raster.height,
                "black": raster.pixels.iter().filter(|&&pixel| pixel == 1).count(),
                "sha256": format!("{:x}", Sha256::digest(&packed)),
            })
        }
        (Err(error), Err(again)) => {
            assert_eq!(
                error.to_string(),
                again.to_string(),
                "{label} fails differently"
            );
            json!({ "dither": dither, "error": error.to_string() })
        }
        _ => panic!("{label} renders only one of two times"),
    }
}

/// The converted golden `fixtures/expected/<name>.mbs.json`, as
/// `model::validate` reads it.
pub fn golden(name: &str) -> StudioDocument {
    let path = fixtures("expected").join(format!("{name}.mbs.json"));
    let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    validate(bytes, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{}: {errors:?}", path.display()))
}

/// A converted golden projected onto v5 (story E3-01) for its one page and
/// its one output profile, the thermal profile the converter writes.
pub fn project_golden(
    document: &StudioDocument,
    options: &ProjectOptions<'_>,
) -> Result<Document, ProjectError> {
    assert_eq!(document.pages.len(), 1);
    assert_eq!(document.outputs.len(), 1);
    project_page(
        document,
        document.pages[0].id.as_str(),
        document.outputs[0].id.as_str(),
        options,
    )
}
