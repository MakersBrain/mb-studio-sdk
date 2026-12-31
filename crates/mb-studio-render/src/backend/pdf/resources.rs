// SPDX-License-Identifier: AGPL-3.0-or-later
//! The images and faces a PDF's pages draw, each read once per resource hash
//! for the whole document, before the page that first draws it is begun.

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use std::collections::BTreeSet;
use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use krilla::Data;
use krilla::image::Image as PdfImage;

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::font_embedding::FontEmbedding;
#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::model::FontSource;
#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::scene::GlyphOutlines;
use crate::scene::{Item, PageScene, resource_bytes};

use super::{PdfErrorCode, PdfNotice, PdfSources};

/// How the glyph runs of one face are drawn (story E4-24).
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub(super) enum Face {
    /// As text in the face, which krilla subsets and embeds once for the
    /// whole document, however many runs and pages draw it, with the
    /// `ToUnicode` of the runs' clusters.
    Text(TextFace),
    /// As the outlines of its glyphs: a face whose licence does not let a
    /// PDF embed it ([`FontEmbedding::embeds_in_pdf`]), or that krilla
    /// cannot read or subset.
    Outlines(GlyphOutlines),
}

/// A face drawn as text, with what its text objects need besides krilla's
/// font.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub(super) struct TextFace {
    /// The face, as krilla embeds it.
    pub(super) font: krilla::text::Font,
    /// How far right of its origin any glyph of the face may reach, in ems
    /// ([`GlyphOutlines::right`]): a text object's box reaches that far
    /// past its last glyph.
    pub(super) right: f64,
    /// The face's glyph for U+002D HYPHEN-MINUS, which a soft hyphen at a
    /// break draws in a face without U+2010 (story E4-09).
    pub(super) hyphen: Option<u32>,
    /// How many glyphs the face has (its `maxp` table): a glyph a run of a
    /// later page gives past them is shown as glyph 0 ([`shown_glyph`]).
    pub(super) glyphs: u32,
}

/// The glyph krilla is given for the glyph `glyph` of a face of `count`
/// glyphs: `glyph`, or glyph 0, `.notdef`, for one past the face's glyphs,
/// which a malformed `cmap` can map a character to and krilla cannot take.
/// Only a page after the first to draw a face gives krilla such a glyph: a
/// face that the first page draws one in is drawn as outlines.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub(super) fn shown_glyph(glyph: u32, count: u32) -> u32 {
    if glyph < count { glyph } else { 0 }
}

/// What the document's pages have read so far.
#[derive(Default)]
pub(super) struct Resources {
    /// Each image, by the SHA-256 of its bytes: krilla writes one image
    /// object for each, however many times it is drawn.
    images: HashMap<String, PdfImage>,
    /// Each glyph run's face, by the SHA-256 of its resource.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    faces: HashMap<String, Face>,
    /// What the document could not keep as asked, in the order the pages
    /// first met it: each family whose text is drawn as outlines, once.
    notices: Vec<PdfNotice>,
    /// The faces, by the SHA-256 of their resources, that krilla refused
    /// when it wrote the document before ([`super::write_pdf`]): each is
    /// drawn as outlines.
    #[cfg_attr(not(all(feature = "text-layout", mb_studio_forks)), allow(dead_code))]
    unembeddable: HashSet<String>,
}

impl Resources {
    /// The resources of a document in which each face of `unembeddable`,
    /// by the SHA-256 of its resource, is drawn as outlines.
    pub(super) fn drawing_as_outlines(unembeddable: HashSet<String>) -> Self {
        Self {
            unembeddable,
            ..Self::default()
        }
    }

    /// The SHA-256 of the resource of each face drawn as text in `font`:
    /// two faces whose files krilla cannot tell apart are one font to it.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    pub(super) fn faces_of(&self, font: &krilla::text::Font) -> Vec<String> {
        self.faces
            .iter()
            .filter_map(|(hash, face)| match face {
                Face::Text(text) if text.font == *font => Some(hash.clone()),
                _ => None,
            })
            .collect()
    }

    /// A build without the text layout draws no face as text.
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    #[allow(clippy::unused_self)]
    pub(super) fn faces_of(&self, _font: &krilla::text::Font) -> Vec<String> {
        Vec::new()
    }

    /// Reads every image and face `scene` draws that no page before it has.
    pub(super) fn read(
        &mut self,
        scene: &PageScene,
        sources: &PdfSources<'_>,
    ) -> Result<(), PdfErrorCode> {
        let mut stack: Vec<&Item> = scene.items.iter().rev().collect();
        while let Some(item) = stack.pop() {
            match item {
                Item::Group(group) => stack.extend(group.items.iter().rev()),
                Item::Image(image) => {
                    if !self.images.contains_key(&image.resource) {
                        let read = read_image(&image.resource, scene, sources)?;
                        self.images.insert(image.resource.clone(), read);
                    }
                }
                Item::GlyphRun(run) => self.read_face(&run.font, scene, sources)?,
                Item::Shape(_) | Item::BitmapText(_) => {}
            }
        }
        Ok(())
    }

    /// The image whose bytes have the SHA-256 `hash`, once read.
    pub(super) fn image(&self, hash: &str) -> Option<&PdfImage> {
        self.images.get(hash)
    }

    /// How the face of the resource `hash` is drawn, once read.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    pub(super) fn face(&self, hash: &str) -> Option<&Face> {
        self.faces.get(hash)
    }

    /// The notices, once the document is written.
    pub(super) fn into_notices(self) -> Vec<PdfNotice> {
        self.notices
    }

    /// Reads the face of the resource `hash`, which `scene` draws first:
    /// from the text engine that laid the scene out, else from the
    /// document's resource. A face whose licence lets a PDF embed it, that
    /// krilla reads as the layout does, that has every glyph `scene` draws
    /// in it, whose subset of those glyphs krilla writes, and that krilla
    /// did not refuse before
    /// ([`Resources::drawing_as_outlines`]), is drawn as text. Any other is
    /// drawn as outlines, and each family of the document's fonts that
    /// names it gets a notice: [`PdfNotice::FontOutlined`] where its
    /// licence forbids embedding it, [`PdfNotice::FontUnembeddable`] where
    /// the PDF cannot embed it.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    fn read_face(
        &mut self,
        hash: &str,
        scene: &PageScene,
        sources: &PdfSources<'_>,
    ) -> Result<(), PdfErrorCode> {
        if self.faces.contains_key(hash) {
            return Ok(());
        }
        let sfnt = match sources.text.and_then(|engine| engine.face_data(hash)) {
            Some(sfnt) => sfnt.to_vec(),
            None => {
                let resource = sources
                    .document
                    .resources
                    .iter()
                    .find(|resource| resource.sha256.as_str() == hash)
                    .ok_or(PdfErrorCode::ResourceMissing)?;
                let bytes = resource_bytes(resource, sources.store).map_err(missing_or_unread)?;
                crate::layout::face_sfnt(bytes.into_owned()).ok_or(PdfErrorCode::Resource)?
            }
        };
        let outlines = GlyphOutlines::new(&sfnt).ok_or(PdfErrorCode::Resource)?;
        let face = if FontEmbedding::of(&sfnt).embeds_in_pdf() {
            let count = glyph_count(&sfnt);
            let tried = glyphs_of(scene, hash);
            let font = (krilla_reads(&sfnt)
                && tried.iter().all(|&glyph| glyph < count)
                && !self.unembeddable.contains(hash))
            .then(|| krilla::text::Font::new(Data::from(sfnt), 0))
            .flatten()
            .filter(|font| subsets(font, &tried));
            if let Some(font) = font {
                Face::Text(TextFace {
                    font,
                    right: outlines.right(),
                    hyphen: outlines.glyph_for('-'),
                    glyphs: count,
                })
            } else {
                self.report(hash, sources, |font| PdfNotice::FontUnembeddable { font });
                Face::Outlines(outlines)
            }
        } else {
            self.report(hash, sources, |font| PdfNotice::FontOutlined { font });
            Face::Outlines(outlines)
        };
        self.faces.insert(hash.to_owned(), face);
        Ok(())
    }

    /// Reports `notice` for each family of the document's fonts whose face
    /// is the resource `hash` and is drawn as outlines, each once.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    fn report(&mut self, hash: &str, sources: &PdfSources<'_>, notice: fn(String) -> PdfNotice) {
        for family in families(hash, sources) {
            let notice = notice(family);
            if !self.notices.contains(&notice) {
                self.notices.push(notice);
            }
        }
    }

    /// A build without the text layout cannot draw a glyph run.
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    #[allow(clippy::unused_self)]
    fn read_face(
        &mut self,
        _hash: &str,
        _scene: &PageScene,
        _sources: &PdfSources<'_>,
    ) -> Result<(), PdfErrorCode> {
        Err(PdfErrorCode::Resource)
    }
}

/// The families of the document's fonts whose source is the resource
/// `hash`, each once, in the document's order. Every face a glyph run of a
/// document draws is one of its fonts'.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn families(hash: &str, sources: &PdfSources<'_>) -> Vec<String> {
    let mut families: Vec<String> = Vec::new();
    for font in &sources.document.fonts {
        let FontSource::Resource(resource) = &font.source else {
            continue;
        };
        if resource.as_str() == hash && !families.iter().any(|family| **family == *font.family) {
            families.push(font.family.to_string());
        }
    }
    families
}

/// Whether krilla reads, draws and subsets `sfnt` as the layout reads it.
/// krilla's font reader, the read-fonts 0.39 under its skrifa, reads some
/// malformed tables otherwise than the layout's read-fonts 0.47, and stops
/// the export on some of them, as krilla stops it on malformed colour
/// bitmap strike sizes. A face with a malformed table directory, malformed
/// `head`, `hhea`, `post`, `name` or `fvar` tables of those kinds, or
/// malformed colour bitmap strike sizes ([`strikes_sized`]), is drawn as
/// outlines, as one krilla cannot read, and as the layout drew it. What
/// subsetter, which krilla subsets with, cannot subset, the trial finds
/// ([`subsets`]). No gate here catches the rest: some malformed CFF and
/// CFF2 tables stop subsetter itself, and colour bitmap tables malformed
/// otherwise may stop krilla.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn krilla_reads(sfnt: &[u8]) -> bool {
    use read_fonts::TableProvider as _;
    let Ok(font) = read_fonts::FontRef::from_index(sfnt, 0) else {
        return false;
    };
    // Each table once, in order, so that every reader finds the same one.
    let directory = font
        .table_directory()
        .table_records()
        .windows(2)
        .all(|pair| pair[0].tag() < pair[1].tag());
    let post = font.post().is_ok_and(|post| {
        post.version() == read_fonts::types::Version16Dot16::VERSION_2_0
            && post.num_glyphs().is_none()
    });
    let head = font
        .head()
        .is_ok_and(|head| (16..=16_384).contains(&head.units_per_em()));
    let name = font.name().is_ok_and(|name| {
        krilla_postscript_name(&name).is_some_and(|name| cut_inside_a_character(&name))
    });
    let axes = font
        .data_for_tag(read_fonts::types::Tag::new(b"fvar"))
        .and_then(|fvar| fvar.read_at::<u16>(8).ok())
        .is_some_and(|count| count > 64);
    directory && head && font.hhea().is_ok() && !post && !name && !axes && strikes_sized(&font)
}

/// Whether no strike of `font`'s colour bitmap tables, `CBLC` and `sbix`,
/// is malformed in its size: each read from its table's bytes, as far as
/// the table reaches, whatever count of strikes it gives.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn strikes_sized(font: &read_fonts::FontRef<'_>) -> bool {
    // A `CBLC` size's pixels per em high is byte 45 of its 48.
    let cblc =
        records(font, b"CBLC", 48).is_none_or(|(_, mut sizes)| sizes.all(|size| size[45] != 0));
    // An `sbix` strike's pixels per em are its first 16 bits, at the
    // 32-bit offset its record gives.
    let sbix = records(font, b"sbix", 4).is_none_or(|(sbix, mut strikes)| {
        strikes.all(|strike| {
            let offset = u32::from_be_bytes([strike[0], strike[1], strike[2], strike[3]]);
            usize::try_from(offset)
                .ok()
                .and_then(|offset| sbix.read_at::<u16>(offset).ok())
                != Some(0)
        })
    });
    cblc && sbix
}

/// The table `tag` of `font`, if it has one, with its records of `size`
/// bytes from byte 8: as many as the 32-bit count at byte 4 gives that the
/// table holds whole.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn records<'a>(
    font: &read_fonts::FontRef<'a>,
    tag: &[u8; 4],
    size: usize,
) -> Option<(read_fonts::FontData<'a>, impl Iterator<Item = &'a [u8]>)> {
    use read_fonts::TableProvider as _;
    let table = font.data_for_tag(read_fonts::types::Tag::new(tag))?;
    let count = table
        .read_at::<u32>(4)
        .map_or(0, |count| usize::try_from(count).unwrap_or(usize::MAX));
    let records = table
        .as_bytes()
        .get(8..)
        .unwrap_or_default()
        .chunks_exact(size)
        .take(count);
    Some((table, records))
}

/// The PostScript name krilla gives a face whose `name` table is `name`:
/// the first record of name ID 6 whose string lies in the table, decoded
/// as the read-fonts 0.39 under krilla decodes it.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn krilla_postscript_name(name: &read_fonts::tables::name::Name<'_>) -> Option<String> {
    use read_fonts::tables::name::{Encoding, MacRomanMapping};
    let storage = name.string_data();
    name.name_record().iter().find_map(|record| {
        if record.name_id() != read_fonts::types::NameId::POSTSCRIPT_NAME {
            return None;
        }
        let start = record.string_offset().to_u32() as usize;
        let bytes = storage
            .as_bytes()
            .get(start..start + usize::from(record.length()))?;
        Some(
            match Encoding::new(record.platform_id(), record.encoding_id()) {
                Encoding::Utf16Be => utf16_as_krilla_reads_it(bytes),
                Encoding::MacRoman => bytes
                    .iter()
                    .map(|&byte| MacRomanMapping.decode(byte))
                    .collect(),
                Encoding::Unknown => String::new(),
            },
        )
    })
}

/// The UTF-16BE string `bytes` as the read-fonts 0.39 under krilla decodes
/// it: a high surrogate and the unit after it are one character, whatever
/// that unit is.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn utf16_as_krilla_reads_it(bytes: &[u8]) -> String {
    let mut units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u32::from(u16::from_be_bytes(pair)));
    let mut text = String::new();
    while let Some(unit) = units.next() {
        let scalar = if (0xD800..0xDC00).contains(&unit) {
            units
                .next()
                .map_or(u32::from(char::REPLACEMENT_CHARACTER), |low| {
                    ((unit & 0x3FF) << 10) + (low & 0x3FF) + 0x1_0000
                })
        } else {
            unit
        };
        text.push(char::from_u32(scalar).unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    text
}

/// Whether krilla, which shortens a face's PostScript name to the bytes
/// the PDF's font name has room for, 109 for a face it embeds and 115 for
/// one it draws as Type 3 glyphs, would cut `name` inside a character.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn cut_inside_a_character(name: &str) -> bool {
    [109, 115]
        .into_iter()
        .any(|cut| name.len() > cut && !name.is_char_boundary(cut))
}

/// How many glyphs the face `sfnt` has, as its `maxp` table gives them; 0
/// without one.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub(super) fn glyph_count(sfnt: &[u8]) -> u32 {
    use read_fonts::TableProvider as _;
    read_fonts::FontRef::from_index(sfnt, 0)
        .and_then(|font| font.maxp())
        .map_or(0, |maxp| u32::from(maxp.num_glyphs()))
}

/// The glyphs `scene` draws in the face of the resource `hash`, each once.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn glyphs_of(scene: &PageScene, hash: &str) -> BTreeSet<u32> {
    let mut glyphs = BTreeSet::new();
    let mut stack: Vec<&Item> = scene.items.iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group(group) => stack.extend(&group.items),
            Item::GlyphRun(run) if run.font == hash => {
                glyphs.extend(run.glyphs.iter().map(|glyph| glyph.id));
            }
            _ => {}
        }
    }
    glyphs
}

/// A glyph of a probe's text.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
struct Probe(krilla::text::GlyphId);

#[cfg(all(feature = "text-layout", mb_studio_forks))]
impl krilla::text::Glyph for Probe {
    fn glyph_id(&self) -> krilla::text::GlyphId {
        self.0
    }

    fn text_range(&self) -> std::ops::Range<usize> {
        0..0
    }

    fn x_advance(&self, _size: f32) -> f32 {
        0.0
    }

    fn x_offset(&self, _size: f32) -> f32 {
        0.0
    }

    fn y_offset(&self, _size: f32) -> f32 {
        0.0
    }

    fn y_advance(&self, _size: f32) -> f32 {
        0.0
    }

    fn location(&self) -> Option<krilla::surface::Location> {
        None
    }
}

/// Whether krilla writes `font` as a subset of `glyphs`: a document of one
/// page that shows them, written and dropped. krilla subsets a face only
/// when it writes the whole document, where a face it cannot subset, such
/// as one with a malformed table, would refuse the export; a face is so
/// tried with the glyphs of the page that first draws it, before that page
/// is drawn. A glyph only a later page draws is not tried: should krilla
/// refuse the face with it, [`super::write_pdf`] writes the document again
/// with the face as outlines.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn subsets(font: &krilla::text::Font, glyphs: &BTreeSet<u32>) -> bool {
    let Some(size) = krilla::geom::Size::from_wh(1.0, 1.0) else {
        return false;
    };
    let mut document = krilla::Document::new_with(krilla::SerializeSettings::default());
    let mut page = document.start_page_with(krilla::page::PageSettings::new(size));
    let mut surface = page.surface();
    let shown: Vec<Probe> = glyphs
        .iter()
        .map(|&glyph| Probe(krilla::text::GlyphId::new(glyph)))
        .collect();
    surface.draw_glyphs(
        krilla::geom::Point::from_xy(0.0, 0.0),
        &shown,
        font.clone(),
        "",
        1.0,
        false,
    );
    surface.finish();
    page.finish();
    document.finish().is_ok()
}

/// The scene's error for a resource's bytes as the PDF's.
fn missing_or_unread(error: crate::scene::SceneErrorCode) -> PdfErrorCode {
    match error {
        crate::scene::SceneErrorCode::ResourceMissing => PdfErrorCode::ResourceMissing,
        _ => PdfErrorCode::Resource,
    }
}

/// The image whose bytes have the SHA-256 `hash`: one the scene's placed
/// SVGs embed, else a resource of the document. A JPEG keeps its bytes,
/// which krilla writes as they are; a PNG is decoded, and its pixels are
/// compressed again when the document is written.
fn read_image(
    hash: &str,
    scene: &PageScene,
    sources: &PdfSources<'_>,
) -> Result<PdfImage, PdfErrorCode> {
    let (media_type, bytes) =
        if let Some(embedded) = scene.embedded.iter().find(|image| image.sha256 == hash) {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&embedded.data_base64)
                .map_err(|_| PdfErrorCode::Resource)?;
            (embedded.media_type.as_str(), bytes)
        } else {
            let resource = sources
                .document
                .resources
                .iter()
                .find(|resource| resource.sha256.as_str() == hash)
                .ok_or(PdfErrorCode::ResourceMissing)?;
            let bytes = resource_bytes(resource, sources.store).map_err(missing_or_unread)?;
            (resource.media_type.as_str(), bytes.into_owned())
        };
    let image = match media_type {
        "image/jpeg" => PdfImage::from_jpeg(Data::from(bytes), false),
        "image/png" => PdfImage::from_png(Data::from(bytes), false),
        _ => return Err(PdfErrorCode::Resource),
    };
    image.map_err(|_| PdfErrorCode::Resource)
}

#[cfg(all(test, feature = "text-layout", mb_studio_forks))]
mod tests {
    use super::{cut_inside_a_character, utf16_as_krilla_reads_it};

    /// UTF-16BE `units`.
    fn bytes(units: &[u16]) -> Vec<u8> {
        units.iter().flat_map(|unit| unit.to_be_bytes()).collect()
    }

    #[test]
    fn a_name_decodes_as_krilla_decodes_it() {
        assert_eq!(
            utf16_as_krilla_reads_it(&bytes(&[0x41, 0x666F])),
            "A\u{666F}"
        );
        assert_eq!(
            utf16_as_krilla_reads_it(&bytes(&[0xD83D, 0xDE00])),
            "\u{1F600}"
        );
        // A high surrogate takes the unit after it, whatever it is.
        assert_eq!(
            utf16_as_krilla_reads_it(&bytes(&[0xD800, 0x41])),
            "\u{10041}"
        );
        assert_eq!(
            utf16_as_krilla_reads_it(&bytes(&[0x41, 0xD800])),
            "A\u{FFFD}"
        );
        assert_eq!(
            utf16_as_krilla_reads_it(&bytes(&[0xDC00, 0x41])),
            "\u{FFFD}A"
        );
        // A last odd byte is left out.
        assert_eq!(utf16_as_krilla_reads_it(&[0, 0x41, 0]), "A");
    }

    #[test]
    fn krilla_cuts_a_long_name_between_characters_or_not_at_all() {
        let name = |ascii: usize| format!("{}\u{666F}", "A".repeat(ascii));
        assert!(!cut_inside_a_character(&name(100)));
        assert!(cut_inside_a_character(&name(107)));
        assert!(cut_inside_a_character(&name(108)));
        assert!(!cut_inside_a_character(&name(109)));
        assert!(!cut_inside_a_character(&name(112)));
        assert!(cut_inside_a_character(&name(113)));
        assert!(cut_inside_a_character(&name(114)));
        assert!(!cut_inside_a_character(&name(115)));
        assert!(!cut_inside_a_character(&"A".repeat(200)));
    }
}
