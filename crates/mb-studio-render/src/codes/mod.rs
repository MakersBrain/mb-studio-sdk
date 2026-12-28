// SPDX-License-Identifier: AGPL-3.0-or-later
//! The encoders of the machine-readable codes, which every drawing of a
//! code shares (story E4-08), so that two drawings of one code cannot
//! differ in their modules.
//!
//! - `barcode`, with `v5`: v5's barcode encoders, which the v5 renderer
//!   calls.
//! - `qr`, with `model` and `v5`: the QR code of the npm `qrcode` package
//!   that the editor shows, which the projection's fitted QR codes (story
//!   E3-02) take, and the snapping of a fitted code's modules to whole
//!   printer dots.

pub(crate) mod barcode;
#[cfg(feature = "model")]
pub(crate) mod qr;
