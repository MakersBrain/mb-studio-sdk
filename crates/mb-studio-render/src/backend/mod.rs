// SPDX-License-Identifier: AGPL-3.0-or-later
//! The backends that draw a page's scene ([`crate::scene`]) into an output
//! (epic E4 of mb-studio's `docs/stories/e4-scene-backends.md`).
//!
//! [`svg`] writes each scene as one SVG of the page, sized in millimetres,
//! as editable vectors (story E4-29). [`pdf`], with the `pdf` feature,
//! writes each scene as one vector PDF page at its physical size (story
//! E4-23). The raster and dots backends of stories E4-17 and E4-18 are to
//! join them here.

mod geometry;
#[cfg(all(feature = "pdf", mb_studio_forks))]
pub mod pdf;
pub mod svg;
