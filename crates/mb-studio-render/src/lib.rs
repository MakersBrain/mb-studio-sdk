// SPDX-License-Identifier: AGPL-3.0-or-later
//! Studio documents: the v6 document model, and the v5 documents the editor
//! prints today.
//!
//! The `model` module, behind the `model` feature (on by default), holds the
//! types generated from `schema/studio-v6.schema.json`, their validation and
//! the document limits. Later features add layout, the scene,
//! the output backends, import, imposition and colour.
//!
//! The `v5` module, behind the `v5` feature, holds the v5 document code that
//! moved here from mb-printer-core (story E2-11): the documents, templates,
//! records, the renderer, the exports, sheets and La Poste stamps. The
//! `import-pdf` feature adds `v5::pdf_import`.
//!
//! The `import` module, with either feature, holds the imports every
//! document version shares (story E3-05): the La Poste stamps cut out of a
//! page, and with `import-pdf` the PDF pages rendered to grey pixels, which
//! `v5::laposte` and `v5::pdf_import` wrap; with `model` and `import-pdf` it
//! also returns a PDF's pages and a La Poste sheet's stamps as v6 content.
//!
//! The `template` module, with either feature, holds the template
//! expressions every document version shares (story E3-03); with `model` it
//! also fills a v6 document with a record, computes its derived columns and
//! lists the fields its expressions read.
//!
//! The `project` module, with both features, projects one page of a v6
//! document and one of its output profiles onto the v5 document that the v5
//! renderer draws (story E3-01), so that v6 prints the dots the editor prints
//! today until the scene replaces it.
//!
//! The `scene` module, with `model`, builds the scene of one page of a v6
//! document through one of its output profiles (story E4-04): the one
//! drawing of the page, in paint order, that the backends are to draw.
//!
//! The `store` module, with either feature, holds the resource store by hash
//! that the engine reads resources from (story E2-35), which keeps what a
//! keep-list names, within a ceiling of 256 MiB (story E2-47). The
//! `hash-count` feature, for test builds only, counts the resources it
//! hashes.
//!
//! This crate depends on no crate of mb-printer-sdk (plan 3.2), which is how it
//! moved to the `mb-studio-sdk` repository unchanged. It builds for native Rust
//! and `wasm32-unknown-unknown`.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "model")]
pub mod model;
// The generated types and the schema check call `::regress::Regex`: the name is
// this crate, whose `Regex` matches the schema's patterns without the regress
// crate (src/model/pattern.rs, story E2-40).
#[cfg(feature = "model")]
extern crate self as regress;
#[cfg(feature = "model")]
use model::pattern::Regex;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod import;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod impose;
#[cfg(all(feature = "model", feature = "v5"))]
pub mod project;
#[cfg(feature = "model")]
pub mod scene;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod store;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod template;
#[cfg(feature = "v5")]
pub mod v5;
