// SPDX-License-Identifier: AGPL-3.0-or-later
//! The programs the PDF tests check their files with (story E4-47):
//! Ghostscript's `gs`, poppler's `pdfinfo`, `pdffonts`, `pdftotext`,
//! `pdftoppm` and `pdfimages`, and `qpdf`. They are found on `PATH`; no crate
//! stands in for them.
//!
//! A test asks [`PdfTools::find`] for the tools it runs, and returns when it
//! gets `None`:
//!
//! ```ignore
//! #[allow(dead_code)]
//! mod pdf_support;
//!
//! use pdf_support::{PdfTools, Tool};
//!
//! #[test]
//! fn the_spot_overprints() {
//!     let Some(tools) = PdfTools::find("the_spot_overprints", &[Tool::Gs]) else {
//!         return;
//!     };
//!     let pdf = pdf_support::scratch("the_spot_overprints").join("page.pdf");
//!     std::fs::write(&pdf, page_with_a_spot()).unwrap();
//!     let plates = tools.separations(&pdf, 1, 72);
//!     assert_eq!(plates.plate("Black").ink(50, 70), 255);
//!     assert_eq!(plates.plate("Foil").ink(50, 70), 255);
//! }
//! ```
//!
//! Where a tool is missing, `find` writes a line naming the test, the missing
//! programs and the `nix shell` command that provides them ([`NIX_SHELL`]) to
//! the standard error, past the test harness's capture so that it shows, and
//! returns `None`: the test passes without checking anything. With
//! [`REQUIRE`] set to anything but `0`, as CI's `rust-tests` job sets it after
//! installing the tools, `find` panics with that message instead, so CI never
//! skips a PDF check.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The environment variable that turns a missing tool from a skip into a
/// failure. CI's `rust-tests` job sets it to `1`.
pub const REQUIRE: &str = "MB_STUDIO_REQUIRE_PDF_TOOLS";

/// The command that runs the tests with the tools, for a machine without
/// them. The nixpkgs attribute of poppler's tools is `poppler-utils`: current
/// nixpkgs refuses the older name `poppler_utils`.
pub const NIX_SHELL: &str = "nix shell nixpkgs#ghostscript nixpkgs#poppler-utils nixpkgs#qpdf \
                             -c cargo test --workspace --all-features --locked";

/// One of the PDF tools. CI installs them from Ubuntu's `ghostscript`,
/// `poppler-utils` and `qpdf` packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Ghostscript: renders, and the `tiffsep` plates of
    /// [`PdfTools::separations`].
    Gs,
    /// The page count, the page sizes and the document's metadata.
    Pdfinfo,
    /// The fonts of each page: type, encoding, embedded, subset, ToUnicode.
    Pdffonts,
    /// The text of each page, as a reader would copy it.
    Pdftotext,
    /// poppler's render of a page, as in [`PdfTools::render_grey`].
    Pdftoppm,
    /// The images of each page: size, colour space, bits, encoding.
    Pdfimages,
    /// `qpdf --check`: the file's structure and its streams.
    Qpdf,
}

impl Tool {
    /// Every tool, in the order the story lists them.
    pub const ALL: [Tool; 7] = [
        Tool::Gs,
        Tool::Pdfinfo,
        Tool::Pdffonts,
        Tool::Pdftotext,
        Tool::Pdftoppm,
        Tool::Pdfimages,
        Tool::Qpdf,
    ];

    /// The program's name on `PATH`.
    pub fn program(self) -> &'static str {
        match self {
            Tool::Gs => "gs",
            Tool::Pdfinfo => "pdfinfo",
            Tool::Pdffonts => "pdffonts",
            Tool::Pdftotext => "pdftotext",
            Tool::Pdftoppm => "pdftoppm",
            Tool::Pdfimages => "pdfimages",
            Tool::Qpdf => "qpdf",
        }
    }
}

/// Proof that the tools a test asked for are on `PATH`; it runs only those.
#[derive(Debug)]
pub struct PdfTools {
    tools: Vec<Tool>,
}

impl PdfTools {
    /// The tools `tools`, or `None` when one is missing and [`REQUIRE`] is not
    /// set; panics when one is missing and it is. `test` names the test in the
    /// message.
    pub fn find(test: &str, tools: &[Tool]) -> Option<PdfTools> {
        // Straight to the standard error: the harness captures what
        // `eprintln!` writes and shows it only for a failed test, and a
        // skipped check must show.
        Self::find_with(
            test,
            tools,
            requires(env::var_os(REQUIRE).as_deref()),
            on_path,
            &mut io::stderr(),
        )
    }

    /// [`PdfTools::find`] with the switch, the lookup and the writer of the
    /// skip notice given, for the tests of the switch itself.
    pub fn find_with(
        test: &str,
        tools: &[Tool],
        required: bool,
        found: impl Fn(&str) -> bool,
        notices: &mut dyn Write,
    ) -> Option<PdfTools> {
        let missing: Vec<&str> = tools
            .iter()
            .map(|tool| tool.program())
            .filter(|program| !found(program))
            .collect();
        if missing.is_empty() {
            return Some(PdfTools {
                tools: tools.to_vec(),
            });
        }
        if required {
            panic!("{}", failure(test, &missing));
        }
        let _ = writeln!(notices, "{}", skip_notice(test, &missing));
        None
    }

    /// Runs `tool` with `args` and returns its output, whatever its exit
    /// status. Ghostscript always runs with `-dSAFER` first, so a file cannot
    /// reach outside the files it is given.
    pub fn output<I, S>(&self, tool: Tool, args: I) -> Output
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        assert!(
            self.tools.contains(&tool),
            "ask PdfTools::find for {} before running it",
            tool.program()
        );
        let mut command = Command::new(tool.program());
        if tool == Tool::Gs {
            command.arg("-dSAFER");
        }
        command
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("cannot run {}: {error}", tool.program()))
    }

    /// Runs `tool` with `args` and returns its standard output; panics with
    /// its standard error unless it exits with 0. `qpdf --check` exits with 3
    /// for warnings, so this passes only a file without them.
    pub fn run<I, S>(&self, tool: Tool, args: I) -> Vec<u8>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.run_checked(tool, args, false)
    }

    /// [`PdfTools::run`], and panics too when `tool` writes anything to its
    /// standard error. Ghostscript and pdftoppm report there what they
    /// repaired or skipped in a damaged file, and still exit with 0.
    pub fn run_clean<I, S>(&self, tool: Tool, args: I) -> Vec<u8>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.run_checked(tool, args, true)
    }

    fn run_checked<I, S>(&self, tool: Tool, args: I, clean: bool) -> Vec<u8>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<OsString> = args.into_iter().map(|arg| arg.as_ref().into()).collect();
        let output = self.output(tool, &args);
        let shown = args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            output.status.success(),
            "{} {shown} failed ({}):\n{}{}",
            tool.program(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !clean || output.stderr.is_empty(),
            "{} {shown} reported errors:\n{}",
            tool.program(),
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    /// [`PdfTools::run`], with the standard output as UTF-8 text.
    pub fn run_text<I, S>(&self, tool: Tool, args: I) -> String
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        String::from_utf8(self.run(tool, args))
            .unwrap_or_else(|error| panic!("{} wrote other than UTF-8: {error}", tool.program()))
    }

    /// Ghostscript's `tiffsep` plates of page `page` (from 1) of `pdf` at `dpi`:
    /// `Cyan`, `Magenta`, `Yellow` and `Black`, and one for each spot colour
    /// the page uses, under its separation name. Overprint is on
    /// (`-dOverprint=/enable`), so a colour painted with overprint leaves the
    /// other plates as they were, and one painted without it clears them.
    /// A file Ghostscript would repair or read in part, such as a wrong
    /// cross-reference table, a wrong stream `/Length`, a truncated file or an
    /// unknown operator, fails instead ([`PdfTools::run_clean`]). With
    /// `-dPDFSTOPONERROR`, Ghostscript 10.08 stops on the first three, while
    /// 10.02, Ubuntu 24.04's, stops only on the truncated file; both report
    /// what they repaired or skipped on the standard error, which `-q` would
    /// silence. The plates are written next to `pdf`, in a folder named after
    /// it.
    ///
    /// tiffsep percent-encodes a byte of a separation name that a file name
    /// cannot hold, `/`, `:`, `%` and every byte past ASCII among them (`Föil`
    /// is `page(F%C3%B6il).tif`), and drops control bytes; the names are
    /// decoded back, as UTF-8, so `plate("Föil")` finds that plate.
    pub fn separations(&self, pdf: &Path, page: u32, dpi: u32) -> Separations {
        let folder = PathBuf::from(format!("{}-plates-{page}", pdf.display()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", folder.display()));
        let mut output = OsString::from("-sOutputFile=");
        output.push(folder.join("page.tif"));
        let args: Vec<OsString> = [
            "-dBATCH",
            "-dNOPAUSE",
            "-dPDFSTOPONERROR",
            "-sDEVICE=tiffsep",
            "-sCompression=none",
            "-dOverprint=/enable",
        ]
        .into_iter()
        .map(OsString::from)
        .chain([
            format!("-r{dpi}").into(),
            format!("-dFirstPage={page}").into(),
            format!("-dLastPage={page}").into(),
            output,
            pdf.into(),
        ])
        .collect();
        self.run_clean(Tool::Gs, &args);

        let mut plates = BTreeMap::new();
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            // page.tif is the composite; each plate is page(<name>).tif.
            if let Some(colorant) = name
                .strip_prefix("page(")
                .and_then(|rest| rest.strip_suffix(").tif"))
            {
                plates.insert(percent_decoded(colorant), Plate::read(&path));
            }
        }
        Separations { plates }
    }

    /// poppler's render of page `page` (from 1) of `pdf` at `dpi`, in grey
    /// (`pdftoppm -gray`). The file is written next to `pdf`. pdftoppm reports
    /// what it could not read, an unknown operator for one, on its standard
    /// error and still exits with 0, so anything there fails the render
    /// ([`PdfTools::run_clean`]).
    pub fn render_grey(&self, pdf: &Path, page: u32, dpi: u32) -> Grey {
        let file = self.pdftoppm(
            pdf,
            page,
            "grey",
            &["-gray".into(), "-r".into(), dpi.to_string().into()],
        );
        Grey::read_pgm(&file)
    }

    /// poppler's render of page `page` (from 1) of `pdf` at `dpi` in grey,
    /// without anti-aliasing (`pdftoppm -gray -aa no -aaVector no`): each
    /// pixel black or white as poppler decides a dot is in a shape or not,
    /// as a printer's dots are (story E4-23, decision 19's criterion).
    pub fn render_grey_aliased(&self, pdf: &Path, page: u32, dpi: u32) -> Grey {
        let args = ["-gray", "-aa", "no", "-aaVector", "no", "-r"].map(OsString::from);
        let mut args = args.to_vec();
        args.push(dpi.to_string().into());
        let file = self.pdftoppm(pdf, page, "aliased", &args);
        Grey::read_pgm(&file)
    }

    /// poppler's render of page `page` (from 1) of `pdf` at `dpi`, in colour
    /// (`pdftoppm`, a binary PPM), as [`PdfTools::render_grey`] renders it in
    /// grey (story E4-12).
    pub fn render_rgb(&self, pdf: &Path, page: u32, dpi: u32) -> Rgb {
        let file = self.pdftoppm(pdf, page, "rgb", &["-r".into(), dpi.to_string().into()]);
        Rgb::read_ppm(&file)
    }

    /// poppler's render of page `page` (from 1) of `pdf` in colour, its
    /// media box scaled to exactly `width` by `height` pixels
    /// (`pdftoppm -scale-to-x -scale-to-y`), so that it lines up pixel for
    /// pixel with a render of the page's scene at the same size (story
    /// E4-23).
    pub fn render_rgb_sized(&self, pdf: &Path, page: u32, width: u32, height: u32) -> Rgb {
        let args: Vec<OsString> = vec![
            "-scale-to-x".into(),
            width.to_string().into(),
            "-scale-to-y".into(),
            height.to_string().into(),
        ];
        let file = self.pdftoppm(pdf, page, "sized", &args);
        Rgb::read_ppm(&file)
    }

    /// The fonts `pdffonts` lists for `pdf`, every page's, each font object
    /// once (story E4-24).
    pub fn fonts(&self, pdf: &Path) -> Vec<PdfFont> {
        let text = self.run_text(Tool::Pdffonts, [pdf]);
        text.lines()
            .skip(2)
            .map(|line| {
                // The name may hold spaces; the six columns after the type
                // and encoding are single words, counted from the right.
                let words: Vec<&str> = line.split_whitespace().collect();
                let yes = |word: &str| match word {
                    "yes" => true,
                    "no" => false,
                    _ => panic!("pdffonts wrote {word:?} where yes or no goes: {line}"),
                };
                let n = words.len();
                assert!(n >= 8, "a pdffonts line of fewer than 8 columns: {line}");
                PdfFont {
                    name: words[0].to_owned(),
                    kind: words[1..n - 6].join(" "),
                    encoding: words[n - 6].to_owned(),
                    embedded: yes(words[n - 5]),
                    subset: yes(words[n - 4]),
                    unicode: yes(words[n - 3]),
                }
            })
            .collect()
    }

    /// The text of page `page` (from 1) of `pdf` as `pdftotext -raw` reads
    /// it, in the order the page's content draws it (story E4-24).
    pub fn text(&self, pdf: &Path, page: u32) -> String {
        let page = page.to_string();
        let args: Vec<OsString> = vec![
            "-raw".into(),
            "-enc".into(),
            "UTF-8".into(),
            "-f".into(),
            page.clone().into(),
            "-l".into(),
            page.into(),
            pdf.into(),
            "-".into(),
        ];
        self.run_text(Tool::Pdftotext, &args)
    }

    /// The bytes of pdftoppm's render of page `page` of `pdf` with `args`,
    /// written next to `pdf` with `name` in its file name.
    fn pdftoppm(&self, pdf: &Path, page: u32, name: &str, args: &[OsString]) -> Vec<u8> {
        let root = PathBuf::from(format!("{}-{name}-{page}", pdf.display()));
        let mut all: Vec<OsString> = vec!["-singlefile".into()];
        all.extend(args.iter().cloned());
        all.extend([
            "-f".into(),
            page.to_string().into(),
            "-l".into(),
            page.to_string().into(),
            pdf.into(),
            root.clone().into(),
        ]);
        self.run_clean(Tool::Pdftoppm, &all);
        let grey = args.iter().any(|arg| arg == "-gray");
        let file = PathBuf::from(format!(
            "{}.{}",
            root.display(),
            if grey { "pgm" } else { "ppm" }
        ));
        fs::read(&file)
            .unwrap_or_else(|error| panic!("pdftoppm wrote no {}: {error}", file.display()))
    }
}

/// One font of a PDF, as `pdffonts` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfFont {
    /// Its `/BaseFont`, with the six capitals and `+` of a subset's tag.
    pub name: String,
    /// Its type, such as `CID TrueType`.
    pub kind: String,
    /// Its encoding, such as `Identity-H`.
    pub encoding: String,
    /// Whether the PDF holds the font's program.
    pub embedded: bool,
    /// Whether the program is a subset of the font's glyphs.
    pub subset: bool,
    /// Whether it has a `ToUnicode` map.
    pub unicode: bool,
}

/// Whether the value of [`REQUIRE`] asks for every tool: set, and neither
/// empty nor `0`.
pub fn requires(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "0")
}

/// The line a test that misses `missing` writes when it skips.
pub fn skip_notice(test: &str, missing: &[&str]) -> String {
    format!(
        "{test}: skipped, {} not found on PATH. Run the PDF tests with the tools: {NIX_SHELL}",
        missing.join(", ")
    )
}

/// The message a test that misses `missing` panics with under [`REQUIRE`].
pub fn failure(test: &str, missing: &[&str]) -> String {
    format!(
        "{test}: {} not found on PATH, and {REQUIRE} is set. Install Ghostscript, poppler's \
         tools and qpdf (Ubuntu: apt-get install ghostscript poppler-utils qpdf), or run the \
         PDF tests with them: {NIX_SHELL}",
        missing.join(", ")
    )
}

/// A fresh, empty folder for one test's files, under the test crate's name so
/// that two test files may name a test alike.
pub fn scratch(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("pdf-tools")
        .join(env!("CARGO_CRATE_NAME"))
        .join(test);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// `name` with each `%` and two hexadecimal digits replaced by the byte they
/// give, read as UTF-8; a byte that is not UTF-8 becomes U+FFFD.
pub fn percent_decoded(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .filter(|pair| pair.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                decoded.push(byte);
                at += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn on_path(program: &str) -> bool {
    let Some(path) = env::var_os("PATH") else {
        return false;
    };
    let file = format!("{program}{}", env::consts::EXE_SUFFIX);
    env::split_paths(&path).any(|folder| is_executable(&folder.join(&file)))
}

#[cfg(unix)]
fn is_executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(file)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(file: &Path) -> bool {
    file.is_file()
}

/// The plates of one page, by colorant name.
#[derive(Debug)]
pub struct Separations {
    plates: BTreeMap<String, Plate>,
}

impl Separations {
    /// The plate of `colorant`; panics, naming the plates there are, when the
    /// page has none.
    pub fn plate(&self, colorant: &str) -> &Plate {
        self.plates.get(colorant).unwrap_or_else(|| {
            panic!(
                "no {colorant} plate; the plates are {}",
                self.names().join(", ")
            )
        })
    }

    /// The colorant names, in byte order.
    pub fn names(&self) -> Vec<&str> {
        self.plates.keys().map(String::as_str).collect()
    }
}

/// One `tiffsep` plate: how much of its colorant each pixel gets.
#[derive(Debug)]
pub struct Plate {
    pub width: u32,
    pub height: u32,
    ink: Vec<u8>,
}

impl Plate {
    /// The ink at pixel (`x`, `y`), from the top left: 0 for none, 255 for
    /// full.
    pub fn ink(&self, x: u32, y: u32) -> u8 {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) is outside the {} by {} plate",
            self.width,
            self.height
        );
        self.ink[(y * self.width + x) as usize]
    }

    /// Reads a plate as `tiffsep -sCompression=none` writes it: one page,
    /// eight-bit grey in strips, without compression.
    fn read(path: &Path) -> Plate {
        let bytes = fs::read(path).unwrap();
        let tiff = Tiff::new(&bytes, path);
        let field = |tag: u16| {
            tiff.field(tag)
                .unwrap_or_else(|| panic!("{} has no TIFF tag {tag}", path.display()))
        };
        let one = |tag: u16| field(tag)[0];
        let (width, height) = (one(256), one(257));
        assert_eq!(one(258), 8, "{}: bits per sample", path.display());
        assert_eq!(one(259), 1, "{}: compression", path.display());
        if let Some(samples) = tiff.field(277) {
            assert_eq!(samples[0], 1, "{}: samples per pixel", path.display());
        }
        let mut ink = Vec::with_capacity((width * height) as usize);
        for (offset, count) in field(273).iter().zip(field(279).iter()) {
            let (offset, count) = (*offset as usize, *count as usize);
            ink.extend_from_slice(
                bytes
                    .get(offset..offset + count)
                    .unwrap_or_else(|| panic!("{}: a strip past the end", path.display())),
            );
        }
        assert_eq!(
            ink.len(),
            (width * height) as usize,
            "{}: pixels",
            path.display()
        );
        // tiffsep writes each plate as grey with 0 as black (photometric 1,
        // BlackIsZero; Ghostscript 10.02 and 10.08 do), full ink showing
        // black, so the ink is 255 less the byte; a plate written with 0 as
        // white (photometric 0) holds the ink itself.
        match one(262) {
            0 => {}
            1 => ink.iter_mut().for_each(|value| *value = 255 - *value),
            other => panic!("{}: photometric interpretation {other}", path.display()),
        }
        Plate { width, height, ink }
    }
}

/// The first image file directory of a TIFF file.
struct Tiff<'a> {
    bytes: &'a [u8],
    little: bool,
    entries: usize,
    first: usize,
}

impl<'a> Tiff<'a> {
    fn new(bytes: &'a [u8], path: &Path) -> Tiff<'a> {
        let little = match bytes.get(..2) {
            Some(b"II") => true,
            Some(b"MM") => false,
            _ => panic!("{} is not a TIFF file", path.display()),
        };
        let mut tiff = Tiff {
            bytes,
            little,
            entries: 0,
            first: 0,
        };
        assert_eq!(
            tiff.u16(2),
            42,
            "{} is not a classic TIFF file",
            path.display()
        );
        let directory = tiff.u32(4) as usize;
        tiff.entries = tiff.u16(directory) as usize;
        tiff.first = directory + 2;
        tiff
    }

    fn u16(&self, at: usize) -> u16 {
        let pair = [self.bytes[at], self.bytes[at + 1]];
        if self.little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    }

    fn u32(&self, at: usize) -> u32 {
        let quad = [
            self.bytes[at],
            self.bytes[at + 1],
            self.bytes[at + 2],
            self.bytes[at + 3],
        ];
        if self.little {
            u32::from_le_bytes(quad)
        } else {
            u32::from_be_bytes(quad)
        }
    }

    /// The values of `tag`, a SHORT or LONG field, or `None` without it.
    fn field(&self, tag: u16) -> Option<Vec<u32>> {
        (0..self.entries).find_map(|index| {
            let entry = self.first + index * 12;
            if self.u16(entry) != tag {
                return None;
            }
            let size = match self.u16(entry + 2) {
                3 => 2,
                4 => 4,
                kind => panic!("TIFF tag {tag} has type {kind}, not SHORT or LONG"),
            };
            let count = self.u32(entry + 4) as usize;
            let start = if size * count <= 4 {
                entry + 8
            } else {
                self.u32(entry + 8) as usize
            };
            Some(
                (0..count)
                    .map(|item| {
                        let at = start + item * size;
                        if size == 2 {
                            u32::from(self.u16(at))
                        } else {
                            self.u32(at)
                        }
                    })
                    .collect(),
            )
        })
    }
}

/// A grey render: 0 is black, 255 white.
#[derive(Debug)]
pub struct Grey {
    pub width: u32,
    pub height: u32,
    pixels: Vec<u8>,
}

impl Grey {
    /// The grey at pixel (`x`, `y`), from the top left.
    pub fn at(&self, x: u32, y: u32) -> u8 {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) is outside the {} by {} render",
            self.width,
            self.height
        );
        self.pixels[(y * self.width + x) as usize]
    }

    /// Reads a binary PGM (`P5`) with a maximum of 255, as `pdftoppm -gray`
    /// writes it.
    fn read_pgm(bytes: &[u8]) -> Grey {
        // The header is four tokens, P5, width, height and maximum, each
        // after white space, then one white space byte and the pixels.
        let mut at = 0;
        let mut token = || {
            while bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            let start = at;
            while !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            std::str::from_utf8(&bytes[start..at]).unwrap().to_owned()
        };
        assert_eq!(token(), "P5", "pdftoppm -gray writes a binary PGM");
        let width: u32 = token().parse().unwrap();
        let height: u32 = token().parse().unwrap();
        assert_eq!(token(), "255", "an eight-bit PGM");
        let pixels = bytes[at + 1..].to_vec();
        assert_eq!(pixels.len(), (width * height) as usize, "PGM pixels");
        Grey {
            width,
            height,
            pixels,
        }
    }
}

/// A colour render: 8-bit red, green and blue.
#[derive(Debug)]
pub struct Rgb {
    pub width: u32,
    pub height: u32,
    pixels: Vec<u8>,
}

impl Rgb {
    /// The red, green and blue at pixel (`x`, `y`), from the top left.
    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) is outside the {} by {} render",
            self.width,
            self.height
        );
        let at = 3 * (y * self.width + x) as usize;
        [self.pixels[at], self.pixels[at + 1], self.pixels[at + 2]]
    }

    /// Reads a binary PPM (`P6`) with a maximum of 255, as `pdftoppm`
    /// writes it.
    fn read_ppm(bytes: &[u8]) -> Rgb {
        let mut at = 0;
        let mut token = || {
            while bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            let start = at;
            while !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            std::str::from_utf8(&bytes[start..at]).unwrap().to_owned()
        };
        assert_eq!(token(), "P6", "pdftoppm writes a binary PPM");
        let width: u32 = token().parse().unwrap();
        let height: u32 = token().parse().unwrap();
        assert_eq!(token(), "255", "an eight-bit PPM");
        let pixels = bytes[at + 1..].to_vec();
        assert_eq!(pixels.len(), (3 * width * height) as usize, "PPM pixels");
        Rgb {
            width,
            height,
            pixels,
        }
    }
}
