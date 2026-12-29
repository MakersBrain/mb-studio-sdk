// SPDX-License-Identifier: AGPL-3.0-or-later
//! The backends that draw a page's scene ([`crate::scene`]) into an output
//! (epic E4 of mb-studio's `docs/stories/e4-scene-backends.md`).
//!
//! [`pdf`], with the `pdf` feature, writes each scene as one vector PDF page
//! at its physical size (story E4-23). The raster, dots and SVG backends of
//! stories E4-17, E4-18 and E4-29 are to join it here.

pub mod pdf;
