// SPDX-License-Identifier: AGPL-3.0-or-later
//! What an exported SVG may hold (acceptance criterion 3 of story E4-29):
//! no script, no reference outside the file, and no markup of a placed SVG.
//!
//! [`check`] parses the SVG and holds every node to a list: the elements
//! the backend writes and nothing else, so no `<script>`, `<style>`,
//! `<foreignObject>`, `<a>` or `<text>`; their attributes and nothing else,
//! so no event handler and no `style`; every `href` a reference to an
//! element of the file or a data URL of a PNG or a JPEG whose bytes begin
//! as one; every `url(...)` a reference to an element of the file; no
//! comment, processing instruction, document type or text.

use std::collections::BTreeSet;

use base64::Engine as _;
use resvg::usvg::roxmltree::{Document, Node, NodeType};

/// The SVG namespace.
const SVG: &str = "http://www.w3.org/2000/svg";
/// The XLink namespace.
const XLINK: &str = "http://www.w3.org/1999/xlink";

/// The elements the backend writes, each with the attributes it may carry
/// but the presentation attributes of [`PAINTING`].
const ELEMENTS: &[(&str, &[&str])] = &[
    (
        "svg",
        &[
            "width",
            "height",
            "viewBox",
            "x",
            "y",
            "preserveAspectRatio",
            "overflow",
        ],
    ),
    ("defs", &[]),
    ("g", &["transform", "opacity", "clip-path", "mask"]),
    ("rect", &["x", "y", "width", "height", "rx", "ry"]),
    ("ellipse", &["cx", "cy", "rx", "ry"]),
    ("line", &["x1", "y1", "x2", "y2"]),
    ("polygon", &["points"]),
    ("path", &["d"]),
    ("image", &["width", "height", "preserveAspectRatio", "id"]),
    ("use", &[]),
    (
        "linearGradient",
        &[
            "id",
            "gradientUnits",
            "x1",
            "y1",
            "x2",
            "y2",
            "spreadMethod",
        ],
    ),
    (
        "radialGradient",
        &[
            "id",
            "gradientUnits",
            "cx",
            "cy",
            "r",
            "fx",
            "fy",
            "gradientTransform",
            "spreadMethod",
        ],
    ),
    ("stop", &["offset", "stop-color", "stop-opacity"]),
    (
        "pattern",
        &["id", "patternUnits", "x", "y", "width", "height"],
    ),
    ("clipPath", &["id", "clipPathUnits"]),
    (
        "mask",
        &[
            "id",
            "maskUnits",
            "maskContentUnits",
            "x",
            "y",
            "width",
            "height",
        ],
    ),
];

/// The presentation attributes a shape, a path or a group may carry.
const PAINTING: &[&str] = &[
    "fill",
    "fill-opacity",
    "fill-rule",
    "clip-rule",
    "stroke",
    "stroke-opacity",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
];

/// The `data-mb` markers of a code's group.
const MARKERS: &[&str] = &[
    "data-mb",
    "data-mb-data",
    "data-mb-template",
    "data-mb-error-correction",
    "data-mb-quiet-zone",
    "data-mb-fit-to-box",
    "data-mb-symbology",
    "data-mb-human-readable",
];

/// The elements that may carry the presentation attributes.
const PAINTED: &[&str] = &["g", "rect", "ellipse", "line", "polygon", "path"];

/// Holds the SVG `text` to the rules of the module; the first rule it
/// breaks.
pub fn check(text: &str) -> Result<(), String> {
    if !text.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg ") {
        return Err("it does not begin with the XML declaration and <svg>".into());
    }
    let document = Document::parse(text).map_err(|error| format!("it does not parse: {error}"))?;
    let ids: BTreeSet<&str> = document
        .descendants()
        .filter_map(|node| node.attribute("id"))
        .collect();
    let root = document.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG) {
        return Err("its root is not an SVG <svg>".into());
    }
    for node in document.root().descendants() {
        match node.node_type() {
            NodeType::Root => {}
            NodeType::Element => element(node, &ids)?,
            NodeType::Text if node.text().is_some_and(|text| text.trim().is_empty()) => {}
            other => return Err(format!("it holds a node of type {other:?}: {node:?}")),
        }
    }
    Ok(())
}

/// Holds one element to the rules.
fn element(node: Node<'_, '_>, ids: &BTreeSet<&str>) -> Result<(), String> {
    let name = node.tag_name().name();
    if node.tag_name().namespace() != Some(SVG) {
        return Err(format!("<{name}> is not in the SVG namespace"));
    }
    let allowed = ELEMENTS
        .iter()
        .find(|(element, _)| *element == name)
        .map(|(_, attributes)| *attributes)
        .ok_or_else(|| format!("it holds a <{name}>"))?;
    for attribute in node.attributes() {
        let key = attribute.name();
        let value = attribute.value();
        match attribute.namespace() {
            Some(XLINK) if key == "href" && matches!(name, "image" | "use") => {
                href(value, ids).map_err(|why| format!("<{name} xlink:href>: {why}"))?;
                continue;
            }
            Some(namespace) => return Err(format!("<{name}> has {namespace} {key}")),
            None => {}
        }
        let known = allowed.contains(&key)
            || (PAINTED.contains(&name) && PAINTING.contains(&key))
            || (name == "rect" && key == "data-mb")
            || (name == "g" && MARKERS.contains(&key));
        if !known {
            return Err(format!("<{name}> has the attribute {key}"));
        }
        if name == "rect" && key == "data-mb" && value != "background" {
            return Err(format!("<rect data-mb=\"{value}\">"));
        }
        if !key.starts_with("data-mb") {
            urls(value, ids).map_err(|why| format!("<{name} {key}>: {why}"))?;
        }
    }
    Ok(())
}

/// Holds an `href` to the rules: an element of the file, or the data URL
/// of a PNG or a JPEG.
fn href(value: &str, ids: &BTreeSet<&str>) -> Result<(), String> {
    if let Some(id) = value.strip_prefix('#') {
        return if ids.contains(id) {
            Ok(())
        } else {
            Err(format!("#{id} is not in the file"))
        };
    }
    let (signature, data): (&[u8], _) =
        if let Some(data) = value.strip_prefix("data:image/png;base64,") {
            (b"\x89PNG\r\n\x1a\n", data)
        } else if let Some(data) = value.strip_prefix("data:image/jpeg;base64,") {
            (b"\xff\xd8\xff", data)
        } else {
            return Err(format!(
                "{:.60} is neither in the file nor a PNG or a JPEG",
                value
            ));
        };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|error| format!("its base64 does not decode: {error}"))?;
    if bytes.starts_with(signature) {
        Ok(())
    } else {
        Err("its bytes are not its media type's".into())
    }
}

/// Holds each `url(...)` of an attribute's value to the rules: an element
/// of the file.
fn urls(value: &str, ids: &BTreeSet<&str>) -> Result<(), String> {
    let mut rest = value;
    while let Some(start) = rest.find("url(") {
        let inside = &rest[start + 4..];
        let end = inside.find(')').ok_or("a url( without its )")?;
        let target = &inside[..end];
        match target.strip_prefix('#') {
            Some(id) if ids.contains(id) => {}
            _ => return Err(format!("url({target}) is not an element of the file")),
        }
        rest = &inside[end..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check;

    const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg \
                        xmlns=\"http://www.w3.org/2000/svg\" \
                        xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"1mm\" height=\"1mm\" \
                        viewBox=\"0 0 1 1\">";

    /// The check refuses what it is there to refuse.
    #[test]
    fn the_check_refuses_scripts_references_and_markup() {
        let page = |body: &str| format!("{HEAD}{body}</svg>\n");
        assert_eq!(check(&page("<rect width=\"1\" height=\"1\"/>")), Ok(()));
        for refused in [
            "<script>alert(1)</script>",
            "<rect width=\"1\" height=\"1\" onclick=\"alert(1)\"/>",
            "<rect width=\"1\" height=\"1\" style=\"fill:red\"/>",
            "<rect width=\"1\" height=\"1\" fill=\"url(https://example.com/#a)\"/>",
            "<rect width=\"1\" height=\"1\" fill=\"url(#absent)\"/>",
            "<image xlink:href=\"https://example.com/a.png\"/>",
            "<image xlink:href=\"data:image/svg+xml;base64,PHN2Zy8+\"/>",
            "<image xlink:href=\"data:image/png;base64,PHN2Zy8+\"/>",
            "<use xlink:href=\"other.svg#a\"/>",
            "<foreignObject/>",
            "<text>a</text>",
            "<!-- a comment -->",
            "<a xlink:href=\"https://example.com/\"/>",
        ] {
            assert!(check(&page(refused)).is_err(), "{refused}");
        }
    }
}
