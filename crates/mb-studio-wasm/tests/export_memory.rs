// SPDX-License-Identifier: AGPL-3.0-or-later
//! The memory of a large v6 export (story E3-05): a document with an image
//! of over 4 MB in its own `dataBase64`, as a flat file holds it or as the
//! worker sends a resource the store refused, exported 1,000 times onto a
//! label sheet. Each label shares the image's bytes, so the export takes a
//! bounded memory, where copying the image's data into each projected label
//! took some 3 GB natively and stopped the WebAssembly module
//! (`RuntimeError: unreachable`) for a 5 MB document.
//!
//! The test is alone in its file, so that the process's peak memory
//! (`VmHWM`, read on Linux) is that of this export.
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// The most the peak memory may grow during the export. It grows by about
/// 100 MiB, most of it the 28 sheets and their PDF.
const MAX_GROWTH_MIB: u64 = 400;

fn template() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/convert-v5/fixtures/expected/template.mbs.json");
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// A PNG of `side` x `side` grey noise, which does not compress.
fn noise_png(side: u32) -> Vec<u8> {
    let mut state = 0x2545_f491_u32;
    let pixels = (0..side * side)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect();
    let image = image::GrayImage::from_raw(side, side, pixels).unwrap();
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// The peak resident memory of the process so far, in MiB, on Linux.
fn peak_mib() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
}

#[test]
fn a_large_inline_image_exported_a_thousand_times_takes_bounded_memory() {
    let png = noise_png(2100);
    let hash = mb_studio_render::store::sha256_hex(&png);
    let mut document = template();
    document["outputs"].as_array_mut().unwrap().push(json!({
        "id": "sheet", "name": "Sheet", "kind": "label-sheet", "colour": { "space": "mono" },
        "raster": { "dither": "auto", "threshold": 128 },
        "imposition": { "firstSlot": 0, "fillOrder": "row-major", "sheet": {
            "kind": "grid", "paperWidth": 210_000, "paperHeight": 297_000, "rows": 12,
            "columns": 3, "labelWidth": 60_000, "labelHeight": 22_000, "marginLeft": 10_000,
            "marginTop": 5_500, "gapX": 5_000, "gapY": 2_000 } }
    }));
    let data = base64(&png);
    let resources = document
        .as_object_mut()
        .unwrap()
        .entry("resources")
        .or_insert_with(|| json!([]));
    resources.as_array_mut().unwrap().push(json!({
        "sha256": hash, "byteLength": png.len(), "mediaType": "image/png", "name": "noise.png",
        "dataBase64": data
    }));
    document["pages"][0]["elements"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "noise", "name": "Noise", "type": "image", "resource": hash, "fit": "contain",
            "transform": { "x": 45_000, "y": 1_000, "width": 10_000, "height": 10_000, "rotation": 0 }
        }));
    let bytes = serde_json::to_vec(&document).unwrap();
    assert!(bytes.len() > 5_300_000, "{} bytes", bytes.len());
    let request = json!({ "format": "pdf", "profile": "sheet", "copies": 1000 });
    let before = peak_mib();
    let pdf = mb_studio_wasm::export_document(&bytes, &request.to_string())
        .unwrap_or_else(|error| panic!("{}", error.text()))
        .bytes;
    assert!(pdf.starts_with(b"%PDF-"));
    if let (Some(before), Some(after)) = (before, peak_mib()) {
        eprintln!("peak memory: {before} MiB before the export, {after} MiB after");
        assert!(
            after.saturating_sub(before) <= MAX_GROWTH_MIB,
            "the peak memory grew from {before} MiB to {after} MiB"
        );
    }
}

/// The canonical base64 of `bytes`, as a flat file holds a resource.
fn base64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}
