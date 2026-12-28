// SPDX-License-Identifier: AGPL-3.0-or-later
//! The PDF tools of `tests/pdf_support` on one page written here by hand
//! (story E4-47): each tool reads the page and finds what it holds. CI's
//! `rust-tests` job installs the tools and sets `MB_STUDIO_REQUIRE_PDF_TOOLS`,
//! so there these tests show that every tool is installed and works as the
//! PDF tests use it; on a machine without a tool they skip, naming the
//! `nix shell` command that provides it.
//!
//! The page is 200 by 100 points, so one pixel is one point at 72 dpi, and
//! pixel row `y` is the page's `100 - y`:
//!
//! - "Studio PDF tools" in Helvetica, not embedded, at (10, 80), in black;
//! - a 2 by 2 grey image, black and white squares, from (170, 70) to
//!   (190, 90);
//! - a black band (DeviceCMYK `0 0 0 1`) from (10, 10) to (190, 50);
//! - over it, two rectangles of the spot colour `Foil`, from y 20 to 40: one
//!   with overprint from x 30 to 70, one without it from x 130 to 170.

#[allow(dead_code)]
mod pdf_support;

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use pdf_support::{NIX_SHELL, PdfTools, REQUIRE, Tool};

/// The page's content stream.
const CONTENT: &[u8] = b"BT /F1 12 Tf 10 80 Td (Studio PDF tools) Tj ET
q 20 0 0 20 170 70 cm /Im Do Q
0 0 0 1 k 10 10 180 40 re f
/Foil cs 1 scn
q /Overprint gs 30 20 40 20 re f Q
130 20 40 20 re f
";

/// The page as a PDF file: its eight objects, then the cross-reference table
/// and the trailer.
fn page() -> Vec<u8> {
    let stream = |dictionary: &str, data: &[u8]| {
        let mut object =
            format!("<< {dictionary} /Length {} >>\nstream\n", data.len()).into_bytes();
        object.extend_from_slice(data);
        object.extend_from_slice(b"\nendstream");
        object
    };
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << \
          /Font << /F1 4 0 R >> /ColorSpace << /Foil 5 0 R >> \
          /ExtGState << /Overprint 6 0 R >> /XObject << /Im 7 0 R >> >> /Contents 8 0 R >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"[/Separation /Foil /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
          /C0 [0 0 0 0] /C1 [0 0.25 1 0] /N 1 >>]"
            .to_vec(),
        b"<< /Type /ExtGState /OP true /op true /OPM 1 >>".to_vec(),
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
             /BitsPerComponent 8",
            &[0, 255, 255, 0],
        ),
        stream("", CONTENT),
    ];
    let mut file = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(file.len());
        file.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        file.extend_from_slice(object);
        file.extend_from_slice(b"\nendobj\n");
    }
    let table = file.len();
    file.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        file.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    file.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    file
}

/// The page, written into a fresh folder for `test`.
fn page_file(test: &str) -> PathBuf {
    let path = pdf_support::scratch(test).join("page.pdf");
    fs::write(&path, page()).unwrap();
    path
}

#[test]
fn qpdf_finds_no_error_in_the_page() {
    let test = "qpdf_finds_no_error_in_the_page";
    let Some(tools) = PdfTools::find(test, &[Tool::Qpdf]) else {
        return;
    };
    let pdf = page_file(test);
    let report = tools.run_text(Tool::Qpdf, [OsStr::new("--check"), pdf.as_os_str()]);
    assert!(
        report.contains("No syntax or stream encoding errors found"),
        "{report}"
    );
}

#[test]
fn pdfinfo_reads_the_page_count_and_size() {
    let test = "pdfinfo_reads_the_page_count_and_size";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdfinfo]) else {
        return;
    };
    let pdf = page_file(test);
    let info = tools.run_text(Tool::Pdfinfo, [&pdf]);
    let field = |name: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .unwrap_or_else(|| panic!("no {name} in:\n{info}"))
            .trim()
            .to_owned()
    };
    assert_eq!(field("Pages"), "1");
    assert_eq!(field("Page size"), "200 x 100 pts");
}

#[test]
fn pdffonts_lists_the_font() {
    let test = "pdffonts_lists_the_font";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdffonts]) else {
        return;
    };
    let pdf = page_file(test);
    let fonts = tools.run_text(Tool::Pdffonts, [&pdf]);
    // A heading, a rule, then a line per font: name, type, encoding, and
    // whether it is embedded, a subset and has a ToUnicode map.
    let rows: Vec<Vec<&str>> = fonts
        .lines()
        .skip(2)
        .map(|line| line.split_whitespace().collect())
        .collect();
    assert_eq!(rows.len(), 1, "{fonts}");
    assert_eq!(rows[0][..3], ["Helvetica", "Type", "1"], "{fonts}");
    assert_eq!(rows[0][4..7], ["no", "no", "no"], "{fonts}");
}

#[test]
fn pdftotext_extracts_the_text() {
    let test = "pdftotext_extracts_the_text";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftotext]) else {
        return;
    };
    let pdf = page_file(test);
    let text = tools.run_text(Tool::Pdftotext, [pdf.as_os_str(), OsStr::new("-")]);
    assert_eq!(text.trim(), "Studio PDF tools");
}

#[test]
fn pdftoppm_renders_the_band() {
    let test = "pdftoppm_renders_the_band";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let pdf = page_file(test);
    let grey = tools.render_grey(&pdf, 1, 72);
    assert_eq!((grey.width, grey.height), (200, 100));
    assert!(
        grey.at(100, 70) < 64,
        "the band is dark: {}",
        grey.at(100, 70)
    );
    assert_eq!(grey.at(100, 40), 255, "the page is white above the band");
}

#[test]
fn pdfimages_lists_the_image() {
    let test = "pdfimages_lists_the_image";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdfimages]) else {
        return;
    };
    let pdf = page_file(test);
    let list = tools.run_text(Tool::Pdfimages, [OsStr::new("-list"), pdf.as_os_str()]);
    // A heading, a rule, then a line per image: page, number, type, width,
    // height, colour space, components, bits per component.
    let rows: Vec<Vec<&str>> = list
        .lines()
        .skip(2)
        .map(|line| line.split_whitespace().collect())
        .collect();
    assert_eq!(rows.len(), 1, "{list}");
    assert_eq!(
        rows[0][..8],
        ["1", "0", "image", "2", "2", "gray", "1", "8"],
        "{list}"
    );
}

#[test]
fn gs_separates_the_spot_and_keeps_the_ink_under_overprint() {
    let test = "gs_separates_the_spot_and_keeps_the_ink_under_overprint";
    let Some(tools) = PdfTools::find(test, &[Tool::Gs]) else {
        return;
    };
    let pdf = page_file(test);
    let plates = tools.separations(&pdf, 1, 72);
    assert_eq!(
        plates.names(),
        ["Black", "Cyan", "Foil", "Magenta", "Yellow"]
    );
    let black = plates.plate("Black");
    let foil = plates.plate("Foil");
    assert_eq!((black.width, black.height), (200, 100));
    // (x, y) in pixels, then the ink of the Black and Foil plates.
    for (x, y, on_black, on_foil, place) in [
        (100, 70, 255, 0, "the band alone"),
        (50, 70, 255, 255, "the overprinting spot keeps the band"),
        (150, 70, 0, 255, "the knockout spot clears the band"),
        (100, 40, 0, 0, "above the band"),
    ] {
        assert_eq!(
            (black.ink(x, y), foil.ink(x, y)),
            (on_black, on_foil),
            "Black and Foil at ({x}, {y}), {place}"
        );
    }
    for process in ["Cyan", "Magenta", "Yellow"] {
        assert_eq!(
            plates.plate(process).ink(50, 70),
            0,
            "{process} under the spot"
        );
    }
}

#[test]
fn the_switch_is_set_unless_empty_or_0() {
    let requires = |value: Option<&str>| pdf_support::requires(value.map(OsStr::new));
    assert!(!requires(None));
    assert!(!requires(Some("")));
    assert!(!requires(Some("0")));
    assert!(requires(Some("1")));
    assert!(requires(Some("true")));
}

#[test]
fn a_missing_tool_skips_with_the_nix_shell_line() {
    // Writes this test's own skip notice, for a gs it pretends is missing.
    let test = "a_missing_tool_skips_with_the_nix_shell_line";
    let none = |_: &str| false;
    assert!(PdfTools::find_with(test, &[Tool::Gs], false, none).is_none());
    let notice = pdf_support::skip_notice("a_test", &["gs", "qpdf"]);
    assert!(
        notice.starts_with("a_test: skipped, gs, qpdf not found on PATH."),
        "{notice}"
    );
    assert!(notice.ends_with(NIX_SHELL), "{notice}");
    assert!(
        NIX_SHELL
            .starts_with("nix shell nixpkgs#ghostscript nixpkgs#poppler-utils nixpkgs#qpdf -c "),
        "{NIX_SHELL}"
    );
}

#[test]
#[should_panic(expected = "a_test: gs not found on PATH, and MB_STUDIO_REQUIRE_PDF_TOOLS is set.")]
fn a_missing_tool_fails_under_the_switch() {
    assert_eq!(REQUIRE, "MB_STUDIO_REQUIRE_PDF_TOOLS");
    let failure = pdf_support::failure("a_test", &["gs"]);
    assert!(failure.ends_with(NIX_SHELL), "{failure}");
    let only_qpdf = |program: &str| program == "qpdf";
    PdfTools::find_with("a_test", &[Tool::Qpdf, Tool::Gs], true, only_qpdf);
}

#[test]
fn every_tool_is_found_when_all_are_there() {
    let all = |_: &str| true;
    assert!(PdfTools::find_with("a_test", &Tool::ALL, true, all).is_some());
    let programs: Vec<&str> = Tool::ALL.iter().map(|tool| tool.program()).collect();
    assert_eq!(
        programs,
        [
            "gs",
            "pdfinfo",
            "pdffonts",
            "pdftotext",
            "pdftoppm",
            "pdfimages",
            "qpdf"
        ]
    );
}

#[test]
#[should_panic(expected = "ask PdfTools::find for gs before running it")]
fn a_tool_runs_only_when_asked_for() {
    let all = |_: &str| true;
    let tools = PdfTools::find_with("a_test", &[Tool::Qpdf], true, all).unwrap();
    tools.output(Tool::Gs, ["--version"]);
}
