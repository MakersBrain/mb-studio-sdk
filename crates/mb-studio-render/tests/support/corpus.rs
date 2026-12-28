// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where this crate's tests read the corpus: the 18 converted goldens and
//! their thermal records, and the v5 documents the editor printed them from.
//! Every test reads them through this one file, so that story E3-46, which
//! moves the goldens and their records to `fixtures/v6/corpus/` and deletes
//! the v5 documents with `tools/convert-v5`, changes the paths here and
//! nowhere else.
//!
//! Include it with `#[path = "support/corpus.rs"] mod corpus;`. The corpus is
//! outside the crate, so the crate archive leaves out this folder and every
//! test that includes it (`Cargo.toml`, `exclude`).
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// The converted goldens, `<name>.mbs.json`, and their thermal records,
/// `<name>.thermal.json`, from the workspace root.
pub const GOLDENS: &str = "tools/convert-v5/fixtures/expected";

/// The documents the editor sent to print each corpus file,
/// `<name>.thermal-input.json`, from the workspace root (story E1-11).
pub const V5_INPUTS: &str = "tools/convert-v5/fixtures/v5";

/// The workspace root.
pub fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The folder of the converted goldens and their thermal records.
pub fn goldens() -> PathBuf {
    workspace().join(GOLDENS)
}

/// The folder of the v5 documents the editor printed.
pub fn v5_inputs() -> PathBuf {
    workspace().join(V5_INPUTS)
}

/// The corpus names, from the goldens' file names, in byte order.
pub fn names() -> Vec<String> {
    let folder = goldens();
    let mut names: Vec<String> = fs::read_dir(&folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".mbs.json").map(str::to_owned))
        .collect();
    names.sort();
    assert_eq!(names.len(), 18, "the corpus has 18 converted goldens");
    names
}

/// The bytes of the converted golden `name`.
pub fn golden_bytes(name: &str) -> Vec<u8> {
    let path = goldens().join(format!("{name}.mbs.json"));
    fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The thermal record of the corpus file `name` (`.thermal.json`).
pub fn thermal_record(name: &str) -> serde_json::Value {
    let path = goldens().join(format!("{name}.thermal.json"));
    let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
