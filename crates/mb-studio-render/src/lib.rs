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
//! The `scene` module, with both features, builds the scene of one page of a
//! v6 document through an output profile, the document's or another (story
//! E4-04): the one drawing of the page, in paint order, that the backends
//! are to draw, its images cropped and fitted exactly and its placed SVGs as
//! vectors (story E4-07), and its text in the built-in bitmap face as the
//! cells v5 prints (story E4-11).
//!
//! The `font_embedding` module, with either feature, reads what a font's
//! licence lets a file do with it, the embedding permissions of its OS/2
//! `fsType` (story E4-24).
//!
//! The `store` module, with either feature, holds the resource store by hash
//! that the engine reads resources from (story E2-35), which keeps what a
//! keep-list names, within a ceiling of 256 MiB (story E2-47). The
//! `hash-count` feature, for test builds only, counts the resources it
//! hashes.
//!
//! The `layout` module, with the `text-layout` feature, lays out a v6 story's
//! paragraphs with parley (story E4-09): lines, clusters and glyphs in
//! micrometres, from the document's font resources, with a paragraph cache,
//! and fits a story in its text frame (story E4-10): the inset, the vertical
//! alignment and the five overflow modes, shrink-to-fit's search included;
//! a story in the built-in bitmap face it lays out in whole dots, as v5 does
//! (story E4-11), by the rules v5's renderer and the scene share, which live
//! outside the layout module so that v5 builds without it.
//! The feature takes parley from the MakersBrain fork that the mb-studio-sdk
//! workspace patches in (story E4-01). The `pdf` feature adds krilla, from the
//! MakersBrain fork with its overprint switch (story E4-02), and with `model`
//! and `v5` the `backend::pdf` module, which writes page scenes as vector PDF
//! pages at their physical size (story E4-23). The crate archive, which
//! `cargo package` writes without the workspace's `[patch]` and without the
//! layout module, cannot build either: there, and in any other workspace,
//! each feature is a compile error that names its fork (`build.rs`).
//!
//! The `backend::svg` module, with `model` and `v5`, writes a page scene as
//! an SVG of the page sized in millimetres, editable vectors (story E4-29).
//! It needs no fork, so the crate archive has it, without the glyph runs of
//! the text layout.
//!
//! This crate depends on no crate of mb-printer-sdk (plan 3.2), which is how it
//! moved to the `mb-studio-sdk` repository unchanged. It builds for native Rust
//! and `wasm32-unknown-unknown`.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Decision 8 of the E4 stories: the feature stops here rather than with
// errors from crates.io's parley 0.14.0, which lacks the fork's soft hyphen
// fixes and differs in its API. The message names the fork's repository and
// branch, not its commit, which the workspace's [patch.crates-io] pins; keep
// the branch and the return condition in step with it.
#[cfg(all(feature = "text-layout", not(mb_studio_forks)))]
compile_error!(
    "mb-studio-render's `text-layout` feature needs parley from the MakersBrain fork \
     (https://github.com/MakersBrain/parley, branch makersbrain/soft-hyphen-first-opportunity, \
     at the rev that the [patch.crates-io] of the mb-studio-sdk workspace's Cargo.toml pins), \
     and builds only as a member of that workspace. Either this build resolves crates.io's \
     parley, as the crate archive attached to a release and other workspaces that take the \
     crate do, so they have no text layout; or cargo ran outside the mb-studio-sdk checkout, \
     so the checkout's .cargo/config.toml, which tells crates/mb-studio-render/build.rs where \
     the workspace is, did not apply: run cargo from inside the checkout. The fork goes, and \
     the feature builds everywhere, once a parley release carries linebender/parley#999 and \
     the fork's first-opportunity fix."
);

// The same for the `pdf` feature (story E4-02): crates.io's krilla 0.8.2 has
// no `Surface::push_overprint`, so without the fork a spot colour would knock
// out the inks under it. Keep the branch and the return condition in step with
// the workspace's [patch.crates-io], as above.
#[cfg(all(feature = "pdf", not(mb_studio_forks)))]
compile_error!(
    "mb-studio-render's `pdf` feature needs krilla from the MakersBrain fork \
     (https://github.com/MakersBrain/krilla, branch makersbrain/overprint, at the rev that \
     the [patch.crates-io] of the mb-studio-sdk workspace's Cargo.toml pins), and builds only \
     as a member of that workspace. Either this build resolves crates.io's krilla, as the \
     crate archive attached to a release and other workspaces that take the crate do, so they \
     have no PDF export; or cargo ran outside the mb-studio-sdk checkout, so the checkout's \
     .cargo/config.toml, which tells crates/mb-studio-render/build.rs where the workspace is, \
     did not apply: run cargo from inside the checkout. The fork goes, and the feature builds \
     everywhere, once a krilla release can set overprint as the fork's \
     `Surface::push_overprint` does."
);

#[cfg(feature = "model")]
pub mod model;
// The generated types and the schema check call `::regress::Regex`: the name is
// this crate, whose `Regex` matches the schema's patterns without the regress
// crate (src/model/pattern.rs, story E2-40).
#[cfg(feature = "model")]
extern crate self as regress;
#[cfg(feature = "model")]
use model::pattern::Regex;
// The backends that draw the scene: the SVG backend (story E4-29), and the
// PDF backend, with `pdf` (story E4-23). Without the fork, the compile error
// above is the build's only error.
#[cfg(all(feature = "model", feature = "v5"))]
pub mod backend;
// The bitmap face's whole-dot rules and v5's text breakers, which v5's
// renderer, the text layout and the scene share (story E4-11).
#[cfg(any(feature = "v5", all(feature = "text-layout", mb_studio_forks)))]
mod bitmap;
#[cfg(feature = "v5")]
mod codes;
// What a font's licence lets a file do with it, its OS/2 `fsType`, which
// the PDF backend reads (story E4-24) and the SVG backend is to read.
#[cfg(any(feature = "model", feature = "v5"))]
pub mod font_embedding;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod import;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod impose;
// Without the fork, the compile error above is the build's only error.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub mod layout;
#[cfg(all(feature = "model", feature = "v5"))]
pub mod project;
#[cfg(all(feature = "model", feature = "v5"))]
pub mod scene;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod store;
#[cfg(feature = "v5")]
mod svg_options;
#[cfg(any(feature = "model", feature = "v5"))]
pub mod template;
#[cfg(feature = "v5")]
pub mod v5;
// The WOFF headers' sizes, which the text layout (story E4-09) and v5's
// renderer check before wuff decompresses a face.
#[cfg(any(feature = "v5", all(feature = "text-layout", mb_studio_forks)))]
mod woff;
