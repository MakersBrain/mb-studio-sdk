// SPDX-License-Identifier: AGPL-3.0-or-later
//! The template expressions of v5 documents: the version-neutral evaluator
//! of [`crate::template`], which moved there from this module (story E3-03),
//! under the names the v5 code and `mb-studio-wasm` have always used.
pub use crate::template::{Context, TemplateError, evaluate, evaluate_with_context, expressions};
