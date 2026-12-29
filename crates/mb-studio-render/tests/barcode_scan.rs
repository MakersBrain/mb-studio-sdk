// SPDX-License-Identifier: AGPL-3.0-or-later
//! Printed barcodes read as their data. Each barcode is drawn on a page of
//! its own at 203 and 300 dpi through the two paths that print it: the
//! projection onto v5 and v5's renderer, dithered, as the thermal print,
//! its preview and the PNG and PDF exports draw it today, and the scene,
//! drawn to dots as `scene_support::codes` draws it for story E4-17.
//!
//! - A Code 39, read from a row of its dots, starts and stops with the
//!   standard's `*`, and its `$`, `/`, `+` and `%` are the standard's: v5's
//!   table drew `*` as `%` and those four as other characters, so no
//!   scanner read a Code 39 it printed.
//! - zbar's `zbarimg` reads every page's PNG (v5's `export::png`) as its
//!   symbology and data: Code 39 with every character it has but `*`, and
//!   EAN-13, UPC-A and Code 128, which read before, as controls. That test
//!   skips where `zbarimg` is not on `PATH`, naming the `nix shell` command
//!   that provides it, and fails instead with [`REQUIRE`] set, as CI's
//!   `rust-tests` job sets it after installing Ubuntu's `zbar-tools`; this
//!   is the PDF tools' switch (`tests/pdf_support`) for one more program.
#![cfg(all(feature = "model", feature = "v5"))]

mod scene_support;

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::project::{ProjectOptions, project_page};
use mb_studio_render::scene::{SceneOptions, build_page_by_id};
use mb_studio_render::v5::export;
use mb_studio_render::v5::raster::MonoRaster;
use mb_studio_render::v5::render;
use serde_json::json;

use scene_support::codes::{Dots, draw_codes};

/// The environment variable that turns a missing `zbarimg` from a skip into
/// a failure. CI's `rust-tests` job sets it to `1`.
const REQUIRE: &str = "MB_STUDIO_REQUIRE_SCAN_TOOLS";

/// The command that runs the tests with `zbarimg`, for a machine without it.
const NIX_SHELL: &str = "nix shell nixpkgs#zbar -c cargo test --workspace --all-features --locked";

/// The page: 80 by 30 mm, the barcode's box 70 by 20 mm in its middle, so
/// that 5 mm of white on each side make the quiet zones.
const PAGE: (u64, u64) = (80_000, 30_000);
const BOX: (u64, u64, u64, u64) = (5_000, 5_000, 70_000, 20_000);

/// Code 39 data that hold every character it has but `*`, among them the
/// space and the four that v5's table drew wrong, `$`, `/`, `+` and `%`.
const CODE39: [&str; 5] = [
    "0123456789",
    "ABCDEFGHIJKLM",
    "NOPQRSTUVWXYZ",
    "A$B/C+D%E",
    "MB-42 LOT.7",
];

/// The standard's modules, `1` for a bar, of the characters v5's table drew
/// wrong: `*` (it drew `%`), `$` (`*`), `/` (`$`), `+` (`/`) and `%` (`+`).
const STANDARD: [(char, &str); 5] = [
    ('*', "100010111011101"),
    ('$', "100010001000101"),
    ('/', "100010001010001"),
    ('+', "100010100010001"),
    ('%', "101000100010001"),
];

fn barcode_page(symbology: &str, data: &str, dpi: u64) -> StudioDocument {
    let (x, y, width, height) = BOX;
    let value = json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "scan",
        "title": "Scan",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "pages": [{
            "id": "p",
            "size": {"width": PAGE.0, "height": PAGE.1},
            "elements": [{
                "id": "b", "type": "barcode",
                "transform": {"x": x, "y": y, "width": width, "height": height},
                "data": data, "symbology": symbology, "humanReadable": true
            }]
        }],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{
            "id": "o", "name": "O", "kind": "image", "colour": {"space": "mono"}, "dpi": dpi
        }]
    });
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{symbology} {data:?}: {errors:?}"))
}

/// The page as the print path prints it: projected onto v5 in the form the
/// editor prints, rendered and dithered with the setting the projection
/// writes.
fn v5_dots(document: &StudioDocument) -> MonoRaster {
    let options = ProjectOptions {
        thermal: true,
        ..ProjectOptions::default()
    };
    let projected = project_page(document, "p", "o", &options).unwrap();
    render::render(&projected, render::options_for_document(&projected)).unwrap()
}

/// The page's scene, its codes drawn to dots on a white page as large as
/// `size`'s.
fn scene_dots(document: &StudioDocument, size: &MonoRaster) -> MonoRaster {
    let scene = build_page_by_id(document, "p", "o", &SceneOptions::default()).unwrap();
    let mut page = Dots::white(size.width, size.height);
    draw_codes(&scene, &mut page);
    MonoRaster {
        width: page.width,
        height: page.height,
        pixels: page
            .pixels
            .iter()
            .map(|&level| u8::from(level < 128))
            .collect(),
    }
}

/// The page through each path, by name.
fn both_paths(document: &StudioDocument) -> [(&'static str, MonoRaster); 2] {
    let v5 = v5_dots(document);
    let scene = scene_dots(document, &v5);
    [("v5", v5), ("scene", scene)]
}

/// The modules of the bars, `1` for a bar, read across the row a quarter of
/// the way down the box, from its first bar to its last.
fn modules(page: &MonoRaster, dpi: u64) -> String {
    let row = ((BOX.1 + BOX.3 / 4) * dpi / 25_400) as u32;
    let dark: Vec<bool> = (0..page.width)
        .map(|column| page.pixels[(row * page.width + column) as usize] == 1)
        .collect();
    let first = dark.iter().position(|&bar| bar).expect("a bar on the row");
    let last = dark.iter().rposition(|&bar| bar).unwrap();
    let mut runs: Vec<(bool, usize)> = Vec::new();
    for &bar in &dark[first..=last] {
        match runs.last_mut() {
            Some((kind, length)) if *kind == bar => *length += 1,
            _ => runs.push((bar, 1)),
        }
    }
    let module = runs.iter().map(|&(_, length)| length).min().unwrap();
    runs.iter()
        .map(|&(bar, length)| {
            assert_eq!(length % module, 0, "whole modules");
            (if bar { "1" } else { "0" }).repeat(length / module)
        })
        .collect()
}

#[test]
fn a_code39_starts_and_stops_with_star_and_draws_the_standard_s_characters() {
    let module_of = |character: char| {
        STANDARD
            .iter()
            .find(|(standard, _)| *standard == character)
            .map(|&(_, modules)| modules)
    };
    let star = module_of('*').unwrap();
    for dpi in [203, 300] {
        for data in CODE39 {
            for (path, page) in both_paths(&barcode_page("code39", data, dpi)) {
                let drawn = modules(&page, dpi);
                let label = format!("{path}, {dpi} dpi, {data:?}");
                // Each character 15 modules and a narrow space after each but
                // the last.
                assert_eq!(drawn.len(), (data.len() + 2) * 16 - 1, "{label}");
                assert_eq!(&drawn[..15], star, "{label}: the start");
                assert_eq!(&drawn[drawn.len() - 15..], star, "{label}: the stop");
                for (index, character) in data.chars().enumerate() {
                    if let Some(standard) = module_of(character) {
                        let at = (index + 1) * 16;
                        assert_eq!(&drawn[at..at + 15], standard, "{label}: {character:?}");
                    }
                }
            }
        }
    }
}

/// Whether `zbarimg` runs, or `None` after a skip notice when it does not
/// and [`REQUIRE`] is not set; panics when it does not and it is.
fn zbarimg(test: &str) -> Option<()> {
    let runs = Command::new("zbarimg")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());
    if runs {
        return Some(());
    }
    let required = env::var_os(REQUIRE).is_some_and(|value| !value.is_empty() && value != "0");
    assert!(
        !required,
        "{test}: zbarimg not found on PATH, and {REQUIRE} is set. Install zbar's tools \
         (Ubuntu: apt-get install zbar-tools), or run the tests with them: {NIX_SHELL}"
    );
    // Straight to the standard error, past the harness's capture, so that
    // the skip shows.
    let _ = writeln!(
        io::stderr(),
        "{test}: skipped, zbarimg not found on PATH. Run the tests with it: {NIX_SHELL}"
    );
    None
}

/// A fresh, empty folder for the test's files.
fn scratch(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("barcode-scan")
        .join(test);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// What `zbarimg` reads from the PNG: one `symbology:data` line a code.
/// zbar reads a UPC-A as the EAN-13 it is, with a leading 0, unless asked
/// for UPC-A (`-Supca.enable`); it reads Code 39 without the full ASCII
/// pairs, so `%E` stays `%E`.
fn scan(png: &Path) -> String {
    let output = Command::new("zbarimg")
        .args(["--quiet", "-Supca.enable"])
        .arg(png)
        .output()
        .unwrap_or_else(|error| panic!("cannot run zbarimg: {error}"));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn every_printed_barcode_scans_as_its_data() {
    let test = "every_printed_barcode_scans_as_its_data";
    let Some(()) = zbarimg(test) else {
        return;
    };
    let folder = scratch(test);
    let mut cases: Vec<(&str, &str, String)> = CODE39
        .iter()
        .map(|&data| ("code39", data, format!("CODE-39:{data}")))
        .collect();
    cases.extend([
        ("ean13", "5901234123457", "EAN-13:5901234123457".to_owned()),
        ("ean13", "4006381333931", "EAN-13:4006381333931".to_owned()),
        ("upc-a", "036000291452", "UPC-A:036000291452".to_owned()),
        ("upc-a", "012345678905", "UPC-A:012345678905".to_owned()),
        ("code128", "42", "CODE-128:42".to_owned()),
        (
            "code128",
            "MakersBrain #2026-42",
            "CODE-128:MakersBrain #2026-42".to_owned(),
        ),
    ]);
    let mut failures = Vec::new();
    let mut scanned = 0;
    for dpi in [203, 300] {
        for (index, (symbology, data, expected)) in cases.iter().enumerate() {
            for (path, page) in both_paths(&barcode_page(symbology, data, dpi)) {
                let png = folder.join(format!("{symbology}-{index}-{path}-{dpi}.png"));
                fs::write(&png, export::png(&page, dpi as u16).unwrap()).unwrap();
                let read = scan(&png);
                if read.trim_end() != expected {
                    failures.push(format!(
                        "{path}, {dpi} dpi, {symbology} {data:?}: zbarimg read {read:?}, not \
                         {expected:?} ({})",
                        png.display()
                    ));
                }
                scanned += 1;
            }
        }
    }
    assert_eq!(scanned, 2 * cases.len() * 2);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
