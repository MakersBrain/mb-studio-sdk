// SPDX-License-Identifier: AGPL-3.0-or-later
//! Zone batches of v6 documents (story E3-04): records placed in the zones of
//! one page, one batch page after another, as
//! [`v5::materialize`](crate::v5::materialize) places them in the zones of a
//! v5 label and mb-studio's `layoutBatch` and `materializeZonePages`
//! (`core/geometry/zones.ts`) in those of the v4 model.
//!
//! [`plan_zone_batch`] gives the plan of `v5::materialize::plan_zone_batch`
//! for the same record count and zones: record `r` goes on batch page
//! `r / n`, in zone `r % n` of the `n` zones selected, in their order. The
//! zones are those of one page, the page of the first zone selected, since a
//! zone batch fills one design (mb-studio's story E3-37 offers it for
//! one-page designs only); a zone of another page is
//! [`ZoneBatchError::UnknownZone`], as a zone of none is.
//!
//! [`materialize_zone_batch`] gives one document per batch page: the
//! document with that page alone, no `data`, and in its page each record's
//! copy of the page's elements, filled by [`materialize`] with the record,
//! for each zone in turn. As the v5 code does, each copy's ids end in
//! `:record:<r>:zone:<zone>`, its groups' `children` and the `element` of a
//! text set along a path follow, and every element of the copy is placed in
//! the zone: its `constraints.zone` is the zone, whatever it was, so its
//! transform is read from the zone's origin. A text frame's story is copied
//! with the frame, under the same new id, so that each story is shown by one
//! frame (rule 5); the stories of the other pages are left out. An output
//! profile that outputs every page, or lists the zone page, keeps it alone;
//! one that lists only other pages outputs nothing of the batch page and is
//! left out, as is `defaultOutput` when it names one of those. When no
//! profile outputs the zone page, the default profile (`defaultOutput`, or
//! the first) stays, listing the batch page, since a document has one
//! profile at least. The title gets ` page <n>`, from 1, where the title can
//! hold it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use serde::Serialize;

use super::document::{MAX_OUTPUT_BYTES, MaterializeError, Options, materialize};
use crate::model::generated::{Constraints, Element, Id, OutputProfile, StudioDocument};

/// The records one batch takes at most: 10,000, the `max_sheet_items` of the
/// v5 limits (`v5::limits::ProcessingLimits`).
pub const MAX_BATCH_RECORDS: u32 = 10_000;
/// The batch pages one batch makes at most: 100, the `max_pages` of the v5
/// limits.
pub const MAX_BATCH_PAGES: u32 = 100;
/// The elements one batch page holds at most: 10,000, the `max_elements` of
/// the v5 limits.
pub const MAX_BATCH_ELEMENTS: usize = 10_000;

/// Where one record goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchPlacement {
    /// The record's index.
    pub record: u32,
    /// The batch page, from 0.
    pub page: u32,
    /// The zone's id.
    pub zone: String,
}

/// Where every record of a zone batch goes. It serialises as
/// `v5::materialize::ZoneBatchPlan` does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneBatchPlan {
    /// The batch pages.
    pub page_count: u32,
    /// One placement per record, in record order.
    pub placements: Vec<BatchPlacement>,
}

/// Why a zone batch cannot be planned or filled.
#[derive(Debug, PartialEq)]
pub enum ZoneBatchError {
    /// No zone is selected.
    NoZones,
    /// The zone at `index` of the selection is selected before it.
    DuplicateZone {
        /// Its index in the selection.
        index: usize,
    },
    /// The zone at `index` of the selection is not on the page of the first
    /// zone selected, or on no page.
    UnknownZone {
        /// Its index in the selection.
        index: usize,
    },
    /// More records, batch pages, elements or bytes than a batch takes, or a
    /// copy's id over the 128 characters of an id.
    LimitExceeded,
    /// The record at `record` does not fill the design.
    Record {
        /// The record's index.
        record: usize,
        /// Why it does not fill: the derived column, or the element of the
        /// zone page (`page` is the page's index in the document).
        source: MaterializeError,
    },
}

impl fmt::Display for ZoneBatchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The texts of `v5::materialize::MaterializeError` where it has the
        // error.
        match self {
            Self::NoZones => formatter.write_str("zone batch requires at least one zone"),
            Self::DuplicateZone { index } => {
                write!(formatter, "zone selection {index} is duplicated")
            }
            Self::UnknownZone { index } => {
                write!(
                    formatter,
                    "zone selection {index} does not exist in the document"
                )
            }
            Self::LimitExceeded => formatter.write_str("materialization exceeds configured limits"),
            Self::Record { record, source } => write!(formatter, "record {record}: {source}"),
        }
    }
}

impl std::error::Error for ZoneBatchError {}

/// The index of the page that holds the selected zones.
fn zone_page(document: &StudioDocument, zones: &[String]) -> Result<usize, ZoneBatchError> {
    let page_of = |id: &str| {
        document
            .pages
            .iter()
            .position(|page| page.zones.iter().any(|zone| zone.id.as_str() == id))
    };
    let mut seen = BTreeSet::new();
    let mut first = None;
    for (index, id) in zones.iter().enumerate() {
        if !seen.insert(id.as_str()) {
            return Err(ZoneBatchError::DuplicateZone { index });
        }
        let page = page_of(id).ok_or(ZoneBatchError::UnknownZone { index })?;
        if *first.get_or_insert(page) != page {
            return Err(ZoneBatchError::UnknownZone { index });
        }
    }
    first.ok_or(ZoneBatchError::NoZones)
}

/// Where each of `record_count` records goes in `zones`, ids of zones of one
/// page of `document` (see the module documentation).
///
/// # Errors
///
/// [`ZoneBatchError::NoZones`] without a zone, then
/// [`LimitExceeded`](ZoneBatchError::LimitExceeded) for more than 10,000
/// records, then [`DuplicateZone`](ZoneBatchError::DuplicateZone) or
/// [`UnknownZone`](ZoneBatchError::UnknownZone) for the first zone at fault,
/// then `LimitExceeded` for more than 100 batch pages: the order of
/// `v5::materialize::plan_zone_batch`.
pub fn plan_zone_batch(
    document: &StudioDocument,
    record_count: u32,
    zones: &[String],
) -> Result<ZoneBatchPlan, ZoneBatchError> {
    if zones.is_empty() {
        return Err(ZoneBatchError::NoZones);
    }
    if record_count > MAX_BATCH_RECORDS {
        return Err(ZoneBatchError::LimitExceeded);
    }
    zone_page(document, zones)?;
    let slots = u32::try_from(zones.len()).map_err(|_| ZoneBatchError::LimitExceeded)?;
    let page_count = record_count.div_ceil(slots);
    if page_count > MAX_BATCH_PAGES {
        return Err(ZoneBatchError::LimitExceeded);
    }
    let placements = (0..record_count)
        .map(|record| BatchPlacement {
            record,
            page: record / slots,
            zone: zones[(record % slots) as usize].clone(),
        })
        .collect();
    Ok(ZoneBatchPlan {
        page_count,
        placements,
    })
}

/// The bytes of a record's copy that its values wrote: its stories' texts
/// and runs and its barcodes' and QR codes' data.
fn filled_bytes(document: &StudioDocument) -> usize {
    let stories = document.stories.iter().fold(0usize, |total, story| {
        story
            .runs
            .iter()
            .fold(total.saturating_add(story.text.len()), |total, run| {
                total.saturating_add(run.text.len())
            })
    });
    document
        .pages
        .iter()
        .flat_map(|page| &page.elements)
        .fold(stories, |total, element| match element {
            Element::Barcode { data, .. } | Element::QrCode { data, .. } => {
                total.saturating_add(data.len())
            }
            _ => total,
        })
}

/// An element's id and constraints.
fn parts(element: &mut Element) -> (&mut Id, &mut Option<Constraints>) {
    match element {
        Element::Text {
            id, constraints, ..
        }
        | Element::Image {
            id, constraints, ..
        }
        | Element::Svg {
            id, constraints, ..
        }
        | Element::Line {
            id, constraints, ..
        }
        | Element::Rectangle {
            id, constraints, ..
        }
        | Element::Ellipse {
            id, constraints, ..
        }
        | Element::Triangle {
            id, constraints, ..
        }
        | Element::Polygon {
            id, constraints, ..
        }
        | Element::Star {
            id, constraints, ..
        }
        | Element::Path {
            id, constraints, ..
        }
        | Element::Barcode {
            id, constraints, ..
        }
        | Element::QrCode {
            id, constraints, ..
        }
        | Element::Group {
            id, constraints, ..
        } => (id, constraints),
    }
}

/// Leaves in `shell` the output profiles of its page `page` alone, as
/// [`materialize_zone_batch`] describes.
fn keep_profiles_of(shell: &mut StudioDocument, page: &Id) {
    let outputs_page =
        |profile: &OutputProfile| profile.pages.is_empty() || profile.pages.contains(page);
    if shell.outputs.iter().any(outputs_page) {
        shell.outputs.retain(outputs_page);
        for profile in &mut shell.outputs {
            profile.pages.retain(|id| id == page);
        }
    } else if !shell.outputs.is_empty() {
        let default = shell
            .default_output
            .as_ref()
            .and_then(|id| shell.outputs.iter().position(|profile| profile.id == *id))
            .unwrap_or(0);
        let mut profile = shell.outputs.swap_remove(default);
        profile.pages = vec![page.clone()];
        shell.outputs = vec![profile];
    }
    let default_kept = |id: &Id| shell.outputs.iter().any(|profile| profile.id == *id);
    if !shell.default_output.as_ref().is_none_or(default_kept) {
        shell.default_output = None;
    }
}

/// `id` with `suffix`, or [`ZoneBatchError::LimitExceeded`] when that is no
/// id, being over 128 characters.
fn renamed(id: &str, suffix: &str) -> Result<Id, ZoneBatchError> {
    format!("{id}{suffix}")
        .try_into()
        .map_err(|_| ZoneBatchError::LimitExceeded)
}

/// One document per batch page of `records` in `zones`, each record filled
/// in with `options` (see the module documentation).
///
/// # Errors
///
/// The errors of [`plan_zone_batch`]; then
/// [`ZoneBatchError::LimitExceeded`] when a batch page would hold more than
/// 10,000 elements, when the documents would be over 128 MiB of JSON (the
/// page without its elements times the batch pages, then the values the
/// records write), or when a copy's id is over 128 characters; and
/// [`ZoneBatchError::Record`] for the first record that does not fill the
/// design, with [`materialize`]'s error.
pub fn materialize_zone_batch(
    document: &StudioDocument,
    records: &[BTreeMap<String, String>],
    zones: &[String],
    options: Options<'_>,
) -> Result<Vec<StudioDocument>, ZoneBatchError> {
    let record_count = u32::try_from(records.len()).map_err(|_| ZoneBatchError::LimitExceeded)?;
    let plan = plan_zone_batch(document, record_count, zones)?;
    if plan.page_count == 0 {
        return Ok(Vec::new());
    }
    let page_index = zone_page(document, zones)?;
    let page = &document.pages[page_index];
    if page
        .elements
        .len()
        .checked_mul(zones.len())
        .is_none_or(|count| count > MAX_BATCH_ELEMENTS)
    {
        return Err(ZoneBatchError::LimitExceeded);
    }

    // The shell of each batch page: the document with the zone page alone,
    // empty, no stories and no data.
    let mut shell = document.clone();
    let data = shell.data.take();
    let stories = std::mem::take(&mut shell.stories);
    let mut empty_page = std::mem::take(&mut shell.pages).swap_remove(page_index);
    let elements = std::mem::take(&mut empty_page.elements);
    keep_profiles_of(&mut shell, &empty_page.id);
    shell.pages = vec![empty_page];
    // The design each record fills: the shell with the page's elements, the
    // stories its frames show, the data, and no resources, which
    // `materialize` does not read.
    let resources = std::mem::take(&mut shell.resources);
    let mut design = shell.clone();
    shell.resources = resources;
    design.data = data;
    design.pages[0].elements = elements;
    let shown: BTreeSet<&str> = design.pages[0]
        .elements
        .iter()
        .filter_map(|element| match element {
            Element::Text { story, .. } => Some(story.as_str()),
            _ => None,
        })
        .collect();
    design.stories = stories
        .into_iter()
        .filter(|story| shown.contains(story.id.as_str()))
        .collect();

    let shell_bytes = serde_json::to_vec(&shell)
        .map_err(|_| ZoneBatchError::LimitExceeded)?
        .len();
    let page_capacity = plan.page_count as usize;
    if shell_bytes
        .checked_mul(page_capacity)
        .is_none_or(|bytes| bytes > MAX_OUTPUT_BYTES)
    {
        return Err(ZoneBatchError::LimitExceeded);
    }
    let mut pages: Vec<StudioDocument> = (1..=page_capacity)
        .map(|number| {
            let mut page = shell.clone();
            if let Ok(title) = format!("{} page {number}", shell.title.as_str()).try_into() {
                page.title = title;
            }
            page
        })
        .collect();
    let zone_ids: HashMap<&str, &Id> = shell.pages[0]
        .zones
        .iter()
        .map(|zone| (zone.id.as_str(), &zone.id))
        .collect();

    let mut written = 0usize;
    for placement in &plan.placements {
        let record = placement.record as usize;
        let filled = materialize(&design, &records[record], options).map_err(|source| {
            let source = match source {
                MaterializeError::Element {
                    element, source, ..
                } => MaterializeError::Element {
                    page: page_index,
                    element,
                    source,
                },
                derived => derived,
            };
            ZoneBatchError::Record { record, source }
        })?;
        written = written.saturating_add(filled_bytes(&filled.document));
        if written > MAX_OUTPUT_BYTES {
            return Err(ZoneBatchError::LimitExceeded);
        }
        let mut copy = filled.document;
        let suffix = format!(":record:{}:zone:{}", placement.record, placement.zone);
        let zone = *zone_ids
            .get(placement.zone.as_str())
            .ok_or(ZoneBatchError::LimitExceeded)?;
        let mut elements = std::mem::take(&mut copy.pages[0].elements);
        let ids = elements
            .iter_mut()
            .map(|element| {
                let id = parts(element).0.as_str().to_owned();
                let new = renamed(&id, &suffix)?;
                Ok((id, new))
            })
            .collect::<Result<HashMap<String, Id>, ZoneBatchError>>()?;
        let story_ids = copy
            .stories
            .iter()
            .map(|story| Ok((story.id.as_str().to_owned(), renamed(&story.id, &suffix)?)))
            .collect::<Result<HashMap<String, Id>, ZoneBatchError>>()?;
        let output = &mut pages[placement.page as usize];
        for mut element in elements {
            let (id, constraints) = parts(&mut element);
            if let Some(new) = ids.get(id.as_str()) {
                *id = new.clone();
            }
            constraints.get_or_insert_with(Constraints::default).zone = Some(zone.clone());
            match &mut element {
                Element::Group { children, .. } => {
                    for child in children {
                        if let Some(new) = ids.get(child.as_str()) {
                            *child = new.clone();
                        }
                    }
                }
                Element::Text { story, path, .. } => {
                    if let Some(new) = story_ids.get(story.as_str()) {
                        *story = new.clone();
                    }
                    if let Some(path) = path
                        && let Some(new) = ids.get(path.element.as_str())
                    {
                        path.element = new.clone();
                    }
                }
                _ => {}
            }
            output.pages[0].elements.push(element);
        }
        for mut story in copy.stories {
            if let Some(new) = story_ids.get(story.id.as_str()) {
                story.id = new.clone();
            }
            output.stories.push(story);
        }
    }
    Ok(pages)
}
