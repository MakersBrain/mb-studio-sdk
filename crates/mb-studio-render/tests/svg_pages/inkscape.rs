// SPDX-License-Identifier: AGPL-3.0-or-later
//! Inkscape's render of an SVG page, for the check that a design tool draws
//! the backend's SVGs as poppler draws the PDF backend's pages (the review
//! of story E4-29 found that Inkscape 1.4 does not clip a nested viewport
//! to itself, so a cropped or covering image spilled out of its box).
//!
//! The program is found on `PATH`, as the PDF tools are
//! (`tests/pdf_support`). Where it is missing, [`Inkscape::find`] writes a
//! line naming the test and the `nix shell` command that provides it to the
//! standard error and returns `None`, so the test passes without checking
//! anything; with [`REQUIRE`] set to anything but empty or `0` it panics
//! instead. CI installs no Inkscape and sets no [`REQUIRE`].

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use resvg::tiny_skia::Pixmap;

/// The environment variable that turns a missing Inkscape from a skip into
/// a failure.
pub const REQUIRE: &str = "MB_STUDIO_REQUIRE_INKSCAPE";

/// The command that runs the check with Inkscape, for a machine without it.
pub const NIX_SHELL: &str = "nix shell nixpkgs#inkscape nixpkgs#poppler-utils \
                             -c cargo test -p mb-studio-render --all-features --locked \
                             --test svg_pages";

/// Proof that `inkscape` runs.
#[derive(Debug)]
pub struct Inkscape;

impl Inkscape {
    /// Inkscape, or `None` when it does not run and [`REQUIRE`] is not set;
    /// panics when it does not run and it is. `test` names the test in the
    /// message.
    pub fn find(test: &str) -> Option<Inkscape> {
        let runs = Command::new("inkscape")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success());
        if runs {
            return Some(Inkscape);
        }
        let message = format!("{test}: inkscape is not on PATH; run `{NIX_SHELL}`");
        let required = env::var_os(REQUIRE).is_some_and(|value| !value.is_empty() && value != "0");
        if required {
            panic!("{message} ({REQUIRE} is set)");
        }
        // Straight to the standard error, past the harness's capture, so
        // that the skip shows.
        let _ = writeln!(io::stderr(), "{message}; skipped");
        None
    }

    /// Inkscape's render of the SVG at `svg`, `width` by `height` pixels
    /// over white, written beside it. Inkscape keeps its preferences under
    /// `HOME`, which is the SVG's folder here, so that it reads and writes
    /// nothing of the user's.
    pub fn render(&self, svg: &Path, width: u32, height: u32) -> Pixmap {
        let folder = svg.parent().unwrap();
        let png = svg.with_extension("inkscape.png");
        let output = Command::new("inkscape")
            .env("HOME", folder)
            .args([
                "--export-type=png",
                &format!("--export-width={width}"),
                &format!("--export-height={height}"),
                "--export-background=white",
                "--export-background-opacity=1",
                "-o",
            ])
            .arg(&png)
            .arg(svg)
            .output()
            .unwrap_or_else(|error| panic!("cannot run inkscape: {error}"));
        assert!(
            output.status.success(),
            "inkscape {}: {}",
            svg.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        let pixmap =
            Pixmap::load_png(&png).unwrap_or_else(|error| panic!("{}: {error}", png.display()));
        assert_eq!((pixmap.width(), pixmap.height()), (width, height));
        pixmap
    }
}
