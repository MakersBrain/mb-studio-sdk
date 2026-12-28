// SPDX-License-Identifier: AGPL-3.0-or-later
//! The usvg options a placed SVG is parsed with.
//!
//! usvg's default options read an `<image>` or `<feImage>` whose reference
//! has no scheme as a path on the file system: a native build would draw a
//! local file into the print, or read from a device or a pipe. These options
//! resolve only data URLs, with usvg's default resolver for them, and no
//! other reference, so no SVG reads a file. An SVG embedded through a data
//! URL is parsed by usvg with no images at all (`load_sub_svg`). Everything
//! else is usvg's default: the font settings and the dpi, and no text, as
//! the crate builds resvg without it.

use resvg::usvg;

/// usvg's default options, but that an image is read only from a data URL,
/// never from a file.
pub(crate) fn safe_svg_options() -> usvg::Options<'static> {
    usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    }
}
