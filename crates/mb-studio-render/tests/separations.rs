// SPDX-License-Identifier: AGPL-3.0-or-later
//! The overprint switch of the MakersBrain fork of krilla (story E4-02):
//! `Surface::push_overprint(fill, stroke)`, ended with `pop`, which the fork
//! adds to krilla 0.8.2 and crates.io's krilla lacks. The fork has no test of
//! its own, so the SDK has this one: a page written with krilla and read back
//! as Ghostscript's `tiffsep` plates (`tests/pdf_support`). CI's `rust-tests`
//! job installs Ghostscript; on a machine without it the test skips, naming
//! the `nix shell` command that provides it.
//!
//! The page is written by a writer for this test only. The PDF backend (story
//! E4-23) replaces it, and the test then writes its page through the backend.
//! The crate archive, which resolves crates.io's krilla, leaves this file out
//! (`exclude` in `Cargo.toml`).
//!
//! The page is 200 by 100 points. krilla puts the origin at the top left, so at
//! 72 dpi pixel (x, y) is point (x, y). From the bottom of the paint order:
//!
//! - a process band in DeviceCMYK ([`BAND`]) from (10, 30) to (190, 70);
//! - with overprint, between `push_overprint(true, true)` and `pop`: a fill of
//!   the spot colour `Varnish` from (30, 20) to (70, 80), and a line of the
//!   spot colour `CutContour`, 4 points wide, at x 100 from y 20 to 80;
//! - without overprint: a fill of the spot colour `Orange` from (130, 20) to
//!   (170, 80).
//!
//! The spots are Separation colours at full tint. The plates keep the band
//! under `Varnish` and `CutContour`, which overprint, and lose it under
//! `Orange`, which knocks out, as special channels and ink spots do in story
//! E4-26.

#[allow(dead_code)]
mod pdf_support;

use std::fs;

use krilla::color::{Color, cmyk, separation};
use krilla::geom::{Path, PathBuilder, Rect, Size};
use krilla::page::PageSettings;
use krilla::paint::{Fill, Paint, Stroke};
use krilla::surface::Surface;
use krilla::{Document, SerializeSettings};
use pdf_support::{PdfTools, Tool};

/// The band's ink on the Cyan, Magenta, Yellow and Black plates: a different
/// amount on each, so that a plate read for another shows.
const BAND: [u8; 4] = [255, 192, 128, 64];

/// The process plates, in the order of [`BAND`].
const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

/// The spot plates, in the order the probes list them.
const SPOTS: [&str; 3] = ["Varnish", "CutContour", "Orange"];

/// A pixel of the plates at 72 dpi, and the ink each plate has there.
struct Probe {
    x: u32,
    y: u32,
    /// The ink of the process plates, in the order of [`PROCESS`].
    process: [u8; 4],
    /// The ink of the spot plates, in the order of [`SPOTS`].
    spots: [u8; 3],
    /// What is drawn there.
    place: &'static str,
}

impl Probe {
    fn new(x: u32, y: u32, process: [u8; 4], spots: [u8; 3], place: &'static str) -> Probe {
        Probe {
            x,
            y,
            process,
            spots,
            place,
        }
    }
}

/// The rectangle from (`left`, `top`) to (`right`, `bottom`), in points.
fn rectangle(left: f32, top: f32, right: f32, bottom: f32) -> Path {
    let mut builder = PathBuilder::new();
    builder.push_rect(Rect::from_ltrb(left, top, right, bottom).expect("a rectangle"));
    builder.finish().expect("a path")
}

/// The spot colour `name` at full tint, with `fallback` as its process
/// alternate.
fn spot(name: &str, fallback: cmyk::Color) -> Paint {
    let space = separation::SeparationSpace::new(
        separation::SeparationColorant::Custom(name.to_owned()),
        fallback.into(),
    );
    Color::from(separation::Color::new(255, space)).into()
}

/// Fills `path` with `paint`, without a stroke.
fn fill(surface: &mut Surface, path: &Path, paint: Paint) {
    surface.set_stroke(None);
    surface.set_fill(Some(Fill {
        paint,
        ..Default::default()
    }));
    surface.draw_path(path);
}

/// The test's page, written with krilla. This is the writer that story E4-23
/// replaces with the PDF backend.
fn page() -> Vec<u8> {
    let mut document = Document::new_with(SerializeSettings::default());
    let size = Size::from_wh(200.0, 100.0).expect("a page size");
    let mut page = document.start_page_with(PageSettings::new(size));
    let mut surface = page.surface();

    let [c, m, y, k] = BAND;
    fill(
        &mut surface,
        &rectangle(10.0, 30.0, 190.0, 70.0),
        cmyk::Color::new(c, m, y, k).into(),
    );

    // The fork's switch: what is drawn until `pop` overprints.
    surface.push_overprint(true, true);
    fill(
        &mut surface,
        &rectangle(30.0, 20.0, 70.0, 80.0),
        spot("Varnish", cmyk::Color::new(0, 0, 64, 0)),
    );
    let mut line = PathBuilder::new();
    line.move_to(100.0, 20.0);
    line.line_to(100.0, 80.0);
    surface.set_fill(None);
    surface.set_stroke(Some(Stroke {
        paint: spot("CutContour", cmyk::Color::new(0, 255, 0, 0)),
        width: 4.0,
        ..Default::default()
    }));
    surface.draw_path(&line.finish().expect("a path"));
    surface.pop();

    fill(
        &mut surface,
        &rectangle(130.0, 20.0, 170.0, 80.0),
        spot("Orange", cmyk::Color::new(0, 128, 255, 0)),
    );

    surface.finish();
    page.finish();
    document.finish().expect("krilla writes the page")
}

#[test]
fn overprinting_spots_keep_the_process_inks_and_knockout_spots_clear_them() {
    let test = "overprinting_spots_keep_the_process_inks_and_knockout_spots_clear_them";
    let Some(tools) = PdfTools::find(test, &[Tool::Gs]) else {
        return;
    };
    let pdf = pdf_support::scratch(test).join("page.pdf");
    fs::write(&pdf, page()).unwrap();
    let plates = tools.separations(&pdf, 1, 72);

    let mut names = [PROCESS.as_slice(), SPOTS.as_slice()].concat();
    names.sort_unstable();
    assert_eq!(plates.names(), names, "one plate for each colorant");
    let black = plates.plate("Black");
    assert_eq!((black.width, black.height), (200, 100));

    const NONE: [u8; 4] = [0; 4];
    let probes = [
        Probe::new(20, 50, BAND, [0, 0, 0], "the band alone"),
        Probe::new(50, 50, BAND, [255, 0, 0], "Varnish overprints the band"),
        Probe::new(100, 50, BAND, [0, 255, 0], "CutContour overprints the band"),
        Probe::new(150, 50, NONE, [0, 0, 255], "Orange knocks out the band"),
        Probe::new(50, 25, NONE, [255, 0, 0], "Varnish above the band"),
        Probe::new(150, 75, NONE, [0, 0, 255], "Orange below the band"),
        Probe::new(100, 10, NONE, [0, 0, 0], "the paper above it all"),
    ];
    for Probe {
        x,
        y,
        process,
        spots,
        place,
    } in probes
    {
        let ink = |names: &[&str]| -> Vec<u8> {
            names
                .iter()
                .map(|name| plates.plate(name).ink(x, y))
                .collect()
        };
        assert_eq!(
            (ink(&PROCESS), ink(&SPOTS)),
            (process.to_vec(), spots.to_vec()),
            "the ink of {PROCESS:?} and {SPOTS:?} at ({x}, {y}): {place}"
        );
    }
}
