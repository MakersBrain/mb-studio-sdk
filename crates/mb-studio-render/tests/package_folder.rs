// SPDX-License-Identifier: AGPL-3.0-or-later
//! The reference reader of `schema/studio-package.md` over a folder of
//! packages built elsewhere, so that a reader or writer in another
//! repository compares its results with the oracle's on packages it makes
//! itself. mb-studio's package reader records them for its differential
//! test (story E3-17), and its package writer for the packages it writes
//! (story E3-18).
//!
//! ```sh
//! MB_PACKAGE_FOLDER=<folder> MB_PACKAGE_RESULTS=<file> \
//!     cargo test -p mb-studio-render --test package_folder
//! ```
//!
//! It reads every `.mbs` file directly in `MB_PACKAGE_FOLDER` (not in its
//! subfolders), in byte order of the names, with
//! `package_support::reader::read_package`, and gives one JSON line for each:
//!
//! ```json
//! {"accepted":true,"file":"label","notices":[{"code":"package.unknown_entry","item":5}]}
//! {"accepted":false,"code":"package.crc_mismatch","file":"damaged","item":4}
//! ```
//!
//! `file` is the file's name without `.mbs`, and `item` the report's
//! `details.item`, or `null` when it has none. The lines go to the file
//! `MB_PACKAGE_RESULTS` names, or else to the standard output, which the
//! test harness shows with `-- --nocapture` among its own lines. Without
//! `MB_PACKAGE_FOLDER` the test reads the committed fixtures instead, so
//! that the folder walk and the lines stay tested where nobody sets it.

#![cfg(feature = "model")]

#[allow(dead_code)]
mod package_support;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use package_support::reader::read_package;
use serde_json::{Value, json};

/// The folder whose packages are read.
const FOLDER: &str = "MB_PACKAGE_FOLDER";
/// The file the lines go to, instead of the standard output.
const RESULTS: &str = "MB_PACKAGE_RESULTS";

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The `.mbs` files directly in `folder`, in byte order of their names.
fn packages(folder: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("cannot list {}: {error}", folder.display()))
        .map(|entry| entry.expect("a readable folder entry").path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "mbs"))
        .collect();
    paths.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    paths
}

/// The reference reader's result for one package, as one line.
fn line(path: &Path) -> Value {
    let bytes =
        fs::read(path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let file = path
        .file_stem()
        .expect("a file name")
        .to_string_lossy()
        .into_owned();
    match read_package(&bytes) {
        Ok(package) => json!({
            "file": file,
            "accepted": true,
            "notices": package
                .notices
                .iter()
                .map(|notice| json!({ "code": notice.code.as_str(), "item": notice.item }))
                .collect::<Vec<_>>(),
        }),
        Err(report) => json!({
            "file": file,
            "accepted": false,
            "code": report.code.as_str(),
            "item": report.item,
        }),
    }
}

/// The lines for every package of `folder`.
fn lines(folder: &Path) -> Vec<Value> {
    packages(folder).iter().map(|path| line(path)).collect()
}

fn text(lines: &[Value]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

#[test]
fn reads_every_package_of_the_folder() {
    let Some(folder) = std::env::var_os(FOLDER) else {
        // Nobody named a folder: the committed fixtures stand in for one.
        for (kind, accepted, count) in [("valid", true, 15), ("invalid", false, 68)] {
            let found = lines(&crate_dir().join("fixtures/package").join(kind));
            assert_eq!(found.len(), count, "fixtures/package/{kind}");
            for line in &found {
                assert_eq!(line["accepted"], accepted, "{kind}: {line}");
            }
        }
        return;
    };
    let found = lines(Path::new(&folder));
    assert!(
        !found.is_empty(),
        "{FOLDER} holds no .mbs file: {}",
        Path::new(&folder).display()
    );
    let text = text(&found);
    match std::env::var_os(RESULTS) {
        Some(path) => write(&path, &text),
        None => print!("{text}"),
    }
}

fn write(path: &OsString, text: &str) {
    fs::write(path, text)
        .unwrap_or_else(|error| panic!("cannot write {}: {error}", Path::new(path).display()));
}

/// A fresh, empty folder for one test.
fn scratch(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("package-folder")
        .join(test);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn each_line_names_the_file_and_the_result() {
    let folder = scratch("lines");
    let copy = |kind: &str, fixture: &str, name: &str| {
        let from = crate_dir()
            .join("fixtures/package")
            .join(kind)
            .join(fixture);
        fs::copy(from, folder.join(name)).unwrap();
    };
    copy("valid", "label-thermal.mbs", "b-label.mbs");
    copy("valid", "ignored-entries-not-inflated.mbs", "a.notices.mbs");
    copy("invalid", "crc-mismatch.mbs", "c-damaged.mbs");
    copy("invalid", "not-a-zip.mbs", "d-not-a-zip.mbs");
    // Neither is read: a file of another kind, and a folder named like a package.
    copy("valid", "label-thermal.mbs", "label-thermal.zip");
    fs::create_dir(folder.join("e-folder.mbs")).unwrap();

    let found = lines(&folder);
    assert_eq!(
        text(&found),
        concat!(
            r#"{"accepted":true,"file":"a.notices","notices":[{"code":"package.unknown_entry","item":5},"#,
            r#"{"code":"package.unreferenced_resource","item":6}]}"#,
            "\n",
            r#"{"accepted":true,"file":"b-label","notices":[]}"#,
            "\n",
            r#"{"accepted":false,"code":"package.crc_mismatch","file":"c-damaged","item":4}"#,
            "\n",
            r#"{"accepted":false,"code":"package.malformed","file":"d-not-a-zip","item":null}"#,
            "\n",
        )
    );
}
