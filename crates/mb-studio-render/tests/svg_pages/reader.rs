// SPDX-License-Identifier: AGPL-3.0-or-later
//! Today's reader of an exported code (acceptance criterion 2 of story
//! E4-29): the rules of mb-studio's `importedSvgElementFromSvg` and
//! `singleGraphic` (`packages/studio-editor/src/formats/imports.ts` on
//! mb-studio's main), written out again over roxmltree, which the SVG
//! renderer already brings. It reads one graphic: an `<svg>` whose
//! attributes are only `xmlns`, `xmlns:xlink`, `width`, `height`,
//! `viewBox`, `id` and `version`, of at most six elements, which holds one
//! item but an empty `<defs>`, an attribute-less `<g>` of one child being
//! that child; the item a code's `<g>` whose attributes are only its
//! `data-mb` markers, `id`, an `opacity` of 1 and a `transform` of
//! `rotate(0 ...)`, whose first child is a `<path>` with only `d`, `id` and
//! a `fill` of `black`; a QR code's group has no other child, and a
//! barcode's has a `<text>` of its human-readable line as its second when
//! `data-mb-human-readable` is `true`, and none otherwise.
//!
//! The reader checks a barcode's data with mb-studio's encoder, and its
//! human-readable `<text>` against the encoder's text; the scene's encoder
//! has already refused data the symbology cannot encode, so this port
//! leaves the data unchecked.

use resvg::usvg::roxmltree::{Document, Node};

/// What the reader gives back for a code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// A QR code element.
    Qr {
        data: String,
        error_correction: String,
        quiet_zone: Option<u8>,
        fit_to_box: bool,
    },
    /// A barcode element, its symbology by the v6 name.
    Barcode {
        data: String,
        symbology: String,
        human_readable: bool,
    },
}

/// The element children of `node`.
fn children<'a, 'i>(node: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    node.children().filter(Node::is_element).collect()
}

/// Whether every attribute of `node` is one of `allowed`.
fn only(node: Node<'_, '_>, allowed: &[&str]) -> bool {
    node.attributes()
        .all(|attribute| attribute.namespace().is_none() && allowed.contains(&attribute.name()))
}

/// `singleGraphic`: the one graphic of `source`, if it is one.
fn single_graphic<'a, 'i>(document: &'a Document<'i>) -> Option<Node<'a, 'i>> {
    // At most svg, empty defs, outer group, code group, path and
    // human-readable text.
    if document.descendants().filter(Node::is_element).count() > 6 {
        return None;
    }
    let root = document.root_element();
    // roxmltree keeps `xmlns` and `xmlns:xlink` as namespaces, not
    // attributes.
    if root.tag_name().name() != "svg"
        || !only(root, &["width", "height", "viewBox", "id", "version"])
    {
        return None;
    }
    let items: Vec<Node<'_, '_>> = children(root)
        .into_iter()
        .filter(|node| node.tag_name().name() != "defs" || !children(*node).is_empty())
        .collect();
    let [item] = items.as_slice() else {
        return None;
    };
    let item = *item;
    if item.tag_name().name() == "g"
        && item.attributes().len() == 0
        && let [only_child] = children(item).as_slice()
    {
        return Some(*only_child);
    }
    Some(item)
}

/// `importedSvgElementFromSvg`, for a code: what it gives back for the SVG
/// `source`, or `None` where it gives back nothing or a path.
pub fn read(source: &str) -> Option<Imported> {
    let document = Document::parse(source).ok()?;
    let node = single_graphic(&document)?;
    if node.tag_name().name() != "g" {
        return None;
    }
    let nodes = children(node);
    let path = *nodes.first()?;
    if path.tag_name().name() != "path"
        || path.attribute("d").is_none_or(str::is_empty)
        || !children(path).is_empty()
    {
        return None;
    }
    if !only(path, &["d", "id", "fill"])
        || path.attribute("fill").is_some_and(|fill| fill != "black")
    {
        return None;
    }
    if node.attributes().any(|attribute| {
        attribute.namespace().is_some()
            || (!attribute.name().starts_with("data-mb")
                && !["id", "opacity", "transform"].contains(&attribute.name()))
    }) {
        return None;
    }
    if node
        .attribute("transform")
        .is_some_and(|transform| !is_unturned(transform))
    {
        return None;
    }
    if node
        .attribute("opacity")
        .is_some_and(|opacity| opacity != "1")
    {
        return None;
    }
    let data = node
        .attribute("data-mb-data")
        .filter(|data| !data.is_empty())?;
    match node.attribute("data-mb") {
        Some("qr") if nodes.len() == 1 => {
            let level = node.attribute("data-mb-error-correction")?;
            if !matches!(level, "L" | "M" | "Q" | "H") {
                return None;
            }
            let quiet_zone = node
                .attribute("data-mb-quiet-zone")
                .and_then(|zone| zone.parse::<u8>().ok())
                .filter(|zone| *zone <= 16);
            Some(Imported::Qr {
                data: data.to_owned(),
                error_correction: level.to_owned(),
                quiet_zone,
                fit_to_box: node.attribute("data-mb-fit-to-box") == Some("true"),
            })
        }
        Some("barcode") => {
            let human_readable = node.attribute("data-mb-human-readable") == Some("true");
            if nodes.len() != if human_readable { 2 } else { 1 } {
                return None;
            }
            let symbology = match node.attribute("data-mb-symbology")? {
                "code128" => "code128",
                "ean13" => "ean13",
                "upca" => "upc-a",
                "code39" => "code39",
                _ => return None,
            };
            if human_readable {
                let label = nodes[1];
                if label.tag_name().name() != "text" || !children(label).is_empty() {
                    return None;
                }
            }
            Some(Imported::Barcode {
                data: data.to_owned(),
                symbology: symbology.to_owned(),
                human_readable,
            })
        }
        _ => None,
    }
}

/// `/^rotate\(0(?:\s+[-\d.]+\s+[-\d.]+)?\)$/`.
fn is_unturned(transform: &str) -> bool {
    let Some(inside) = transform
        .strip_prefix("rotate(0")
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return false;
    };
    if inside.is_empty() {
        return true;
    }
    let number = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|character| character.is_ascii_digit() || matches!(character, '-' | '.'))
    };
    let parts: Vec<&str> = inside.split_whitespace().collect();
    inside.starts_with(char::is_whitespace)
        && parts.len() == 2
        && parts.iter().all(|part| number(part))
}

/// Each code's `<g>` of the page `svg` as an SVG of its own, as a design
/// tool saves one graphic of a page: the page's `<svg>` with its `width`,
/// `height` and `viewBox`, and the group.
pub fn codes(svg: &str) -> Vec<String> {
    let document = Document::parse(svg).unwrap();
    let root = document.root_element();
    let head = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{}\" height=\"{}\" viewBox=\"{}\">",
        root.attribute("width").unwrap(),
        root.attribute("height").unwrap(),
        root.attribute("viewBox").unwrap()
    );
    document
        .descendants()
        .filter(|node| node.has_attribute("data-mb") && node.tag_name().name() == "g")
        .map(|node| format!("{head}{}</svg>\n", &svg[node.range()]))
        .collect()
}
