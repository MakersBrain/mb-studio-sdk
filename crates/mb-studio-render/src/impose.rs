// SPDX-License-Identifier: AGPL-3.0-or-later
//! Imposition of labels onto paper sheets, for any document version (story
//! E3-05, E2 question 2): the sheet layouts, their checks and the plan of
//! where each label lands.
//!
//! The planning came from `v5/sheet.rs` unchanged, but for its error's
//! hand-written `Display` (the same texts) and its limits, which are this
//! module's [`Limits`], so that it builds with the `model` feature alone;
//! `v5::sheet` re-exports the types and wraps [`plan`],
//! [`normalize_layout`] and [`validate_layout`] under the names and errors
//! the v5 code and `mb-studio-wasm` use, and keeps the drawing of a sheet,
//! which renders v5 documents.
//!
//! With the `model` feature, [`sheet_definition`] reads the imposition of a
//! v6 `label-sheet` output profile, whose lengths are micrometres as the v5
//! layouts' are, as one of these layouts.
use serde::{Deserialize, Serialize};
use std::fmt;
use std::num::NonZeroU16;

#[cfg(feature = "model")]
use crate::model::generated::{OutputProfileImposition, OutputProfileImpositionFillOrder, Sheet};

const MAX_LAYOUT_ID_BYTES: usize = 128;

/// The limits of a sheet plan: the v5 processing limits it reads
/// (`v5::limits::ProcessingLimits`, whose defaults these are).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Slots of one layout.
    pub max_sheet_slots: usize,
    /// Labels of one job.
    pub max_sheet_items: u32,
    /// Sheets of one job.
    pub max_pages: u32,
    /// Dots of one sheet.
    pub max_canvas_pixels: u64,
    /// Dots of all the sheets of a job.
    pub max_total_pixels: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_sheet_slots: 1_000,
            max_sheet_items: 10_000,
            max_pages: 100,
            max_canvas_pixels: 100_000_000,
            max_total_pixels: 400_000_000,
        }
    }
}

/// The order in which a grid's slots fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FillOrder {
    /// Left to right, then top to bottom.
    RowMajor,
    /// Top to bottom, then left to right.
    ColumnMajor,
}

/// One label's place on the paper, in micrometres from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SheetSlot {
    /// Left edge.
    pub x_um: i64,
    /// Top edge.
    pub y_um: i64,
    /// Width, positive.
    pub width_um: i64,
    /// Height, positive.
    pub height_um: i64,
}

/// A grid of equal slots, in micrometres.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SheetGrid {
    /// The layout's name, 1 to 128 bytes, which the plan repeats.
    pub id: String,
    /// The paper's width.
    pub paper_width_um: i64,
    /// The paper's height.
    pub paper_height_um: i64,
    /// Rows of slots, at least one.
    pub rows: u16,
    /// Columns of slots, at least one.
    pub columns: u16,
    /// Each slot's width.
    pub label_width_um: i64,
    /// Each slot's height.
    pub label_height_um: i64,
    /// From the paper's left edge to the first column.
    pub margin_left_um: i64,
    /// From the paper's top edge to the first row.
    pub margin_top_um: i64,
    /// Between two columns.
    pub gap_x_um: i64,
    /// Between two rows.
    pub gap_y_um: i64,
    /// The order the slots fill in.
    pub fill_order: FillOrder,
}

/// A layout as slots, in the order they fill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SheetLayout {
    /// The layout's name, 1 to 128 bytes.
    pub id: String,
    /// The paper's width.
    pub paper_width_um: i64,
    /// The paper's height.
    pub paper_height_um: i64,
    /// The slots, in the order labels fill them.
    pub slots: Vec<SheetSlot>,
}

/// A sheet layout as a grid or as explicit slots, tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum SheetDefinition {
    /// `"kind": "grid"`.
    Grid {
        /// The grid.
        #[serde(flatten)]
        grid: SheetGrid,
    },
    /// `"kind": "explicit"`.
    Explicit {
        /// The slots.
        #[serde(flatten)]
        layout: SheetLayout,
    },
}

/// Where the first label goes, and the resolution the sheets are drawn at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SheetOptions {
    /// The first free slot of the first sheet, from 0.
    pub first_slot: usize,
    /// Dots per inch of the drawn sheets.
    pub dpi: NonZeroU16,
}

/// How many labels of which size a plan places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SheetPlanInput {
    /// Labels, at least one.
    pub item_count: u32,
    /// Each label's width.
    pub label_width_um: i64,
    /// Each label's height.
    pub label_height_um: i64,
}

/// Where one label lands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SheetPlacement {
    /// The label, from 0.
    pub item: usize,
    /// The sheet, from 0.
    pub page: usize,
    /// The slot of the layout, from 0.
    pub slot: usize,
}

/// A plan: how many sheets, the layout's slots and where each label lands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SheetPlan {
    /// Sheets, at least one.
    pub page_count: usize,
    /// The layout, a grid expanded to its slots.
    pub layout: SheetLayout,
    /// One placement per label, in label order.
    pub placements: Vec<SheetPlacement>,
}

/// Why a sheet layout or plan is refused. The texts are those of the v5
/// `SheetError`'s variants of the same names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// No label.
    EmptyJob,
    /// A layout without a slot.
    EmptyLayout,
    /// A layout name that is empty or over 128 bytes.
    InvalidLayoutId,
    /// A paper size that is not positive.
    InvalidPaper {
        /// The paper's width.
        width_um: i64,
        /// The paper's height.
        height_um: i64,
    },
    /// A grid without rows or columns, or with a length out of range.
    InvalidGrid,
    /// A slot outside the paper.
    SlotOutsidePaper {
        /// The slot.
        index: usize,
    },
    /// Two slots that overlap.
    OverlappingSlots {
        /// The first slot.
        left: usize,
        /// The second slot.
        right: usize,
    },
    /// A first slot past the layout's last.
    InvalidFirstSlot {
        /// The first slot asked for.
        first_slot: usize,
    },
    /// A label that is not the size of its slot.
    LabelSizeMismatch {
        /// The label.
        item: usize,
        /// The label's width.
        actual_width_um: i64,
        /// The label's height.
        actual_height_um: i64,
        /// The slot's width.
        expected_width_um: i64,
        /// The slot's height.
        expected_height_um: i64,
    },
    /// Sheets over the dots of one sheet or of a job.
    RasterTooLarge,
    /// More slots, labels or sheets than the limits.
    LimitExceeded,
    /// A length that overflows.
    GeometryOverflow,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyJob => f.write_str("sheet jobs require at least one item"),
            Self::EmptyLayout => f.write_str("sheet layout contains no slots"),
            Self::InvalidLayoutId => f.write_str("sheet layout identifier is empty or too long"),
            Self::InvalidPaper {
                width_um,
                height_um,
            } => write!(
                f,
                "invalid paper dimensions: {width_um} x {height_um} micrometres"
            ),
            Self::InvalidGrid => f.write_str("invalid sheet grid"),
            Self::SlotOutsidePaper { index } => write!(f, "slot {index} is outside the paper"),
            Self::OverlappingSlots { left, right } => {
                write!(f, "slots {left} and {right} overlap")
            }
            Self::InvalidFirstSlot { first_slot } => {
                write!(f, "first slot {first_slot} is outside the layout")
            }
            Self::LabelSizeMismatch {
                item,
                actual_width_um,
                actual_height_um,
                expected_width_um,
                expected_height_um,
            } => write!(
                f,
                "label {item} has dimensions {actual_width_um} x {actual_height_um}; slot expects \
                 {expected_width_um} x {expected_height_um} micrometres"
            ),
            Self::RasterTooLarge => {
                f.write_str("sheet raster exceeds the configured allocation limit")
            }
            Self::LimitExceeded => f.write_str("sheet job exceeds configured limits"),
            Self::GeometryOverflow => f.write_str("sheet geometry overflowed"),
        }
    }
}

impl std::error::Error for PlanError {}

/// The slots of a layout, a grid expanded in its fill order, checked as
/// [`validate_layout`] checks them.
pub fn normalize_layout(
    definition: &SheetDefinition,
    limits: &Limits,
) -> Result<SheetLayout, PlanError> {
    match definition {
        SheetDefinition::Explicit { layout } => {
            validate_layout(layout, limits)?;
            Ok(layout.clone())
        }
        SheetDefinition::Grid { grid } => {
            if grid.rows == 0
                || grid.columns == 0
                || grid.label_width_um <= 0
                || grid.label_height_um <= 0
                || grid.margin_left_um < 0
                || grid.margin_top_um < 0
                || grid.gap_x_um < 0
                || grid.gap_y_um < 0
            {
                return Err(PlanError::InvalidGrid);
            }
            let count = usize::from(grid.rows)
                .checked_mul(usize::from(grid.columns))
                .ok_or(PlanError::GeometryOverflow)?;
            if count > limits.max_sheet_slots {
                return Err(PlanError::LimitExceeded);
            }
            let mut slots = Vec::with_capacity(count);
            let mut push = |row: u16, column: u16| -> Result<(), PlanError> {
                let pitch_x = grid
                    .label_width_um
                    .checked_add(grid.gap_x_um)
                    .ok_or(PlanError::GeometryOverflow)?;
                let pitch_y = grid
                    .label_height_um
                    .checked_add(grid.gap_y_um)
                    .ok_or(PlanError::GeometryOverflow)?;
                let x_um = i64::from(column)
                    .checked_mul(pitch_x)
                    .and_then(|value| grid.margin_left_um.checked_add(value))
                    .ok_or(PlanError::GeometryOverflow)?;
                let y_um = i64::from(row)
                    .checked_mul(pitch_y)
                    .and_then(|value| grid.margin_top_um.checked_add(value))
                    .ok_or(PlanError::GeometryOverflow)?;
                slots.push(SheetSlot {
                    x_um,
                    y_um,
                    width_um: grid.label_width_um,
                    height_um: grid.label_height_um,
                });
                Ok(())
            };
            match grid.fill_order {
                FillOrder::RowMajor => {
                    for row in 0..grid.rows {
                        for column in 0..grid.columns {
                            push(row, column)?;
                        }
                    }
                }
                FillOrder::ColumnMajor => {
                    for column in 0..grid.columns {
                        for row in 0..grid.rows {
                            push(row, column)?;
                        }
                    }
                }
            }
            let layout = SheetLayout {
                id: grid.id.clone(),
                paper_width_um: grid.paper_width_um,
                paper_height_um: grid.paper_height_um,
                slots,
            };
            validate_layout(&layout, limits)?;
            Ok(layout)
        }
    }
}

/// Checks a layout: an id of 1 to 128 bytes, a positive paper size, at least
/// one and at most `max_sheet_slots` slots, each inside the paper, and no
/// two overlapping.
pub fn validate_layout(layout: &SheetLayout, limits: &Limits) -> Result<(), PlanError> {
    if layout.id.is_empty() || layout.id.len() > MAX_LAYOUT_ID_BYTES {
        return Err(PlanError::InvalidLayoutId);
    }
    if layout.paper_width_um <= 0 || layout.paper_height_um <= 0 {
        return Err(PlanError::InvalidPaper {
            width_um: layout.paper_width_um,
            height_um: layout.paper_height_um,
        });
    }
    if layout.slots.is_empty() {
        return Err(PlanError::EmptyLayout);
    }
    if layout.slots.len() > limits.max_sheet_slots {
        return Err(PlanError::LimitExceeded);
    }
    for (index, slot) in layout.slots.iter().enumerate() {
        let right = slot
            .x_um
            .checked_add(slot.width_um)
            .ok_or(PlanError::GeometryOverflow)?;
        let bottom = slot
            .y_um
            .checked_add(slot.height_um)
            .ok_or(PlanError::GeometryOverflow)?;
        if slot.x_um < 0
            || slot.y_um < 0
            || slot.width_um <= 0
            || slot.height_um <= 0
            || right > layout.paper_width_um
            || bottom > layout.paper_height_um
        {
            return Err(PlanError::SlotOutsidePaper { index });
        }
    }
    for left in 0..layout.slots.len() {
        for right in left + 1..layout.slots.len() {
            if overlaps(layout.slots[left], layout.slots[right])? {
                return Err(PlanError::OverlappingSlots { left, right });
            }
        }
    }
    Ok(())
}

fn overlaps(left: SheetSlot, right: SheetSlot) -> Result<bool, PlanError> {
    let left_right = left
        .x_um
        .checked_add(left.width_um)
        .ok_or(PlanError::GeometryOverflow)?;
    let right_right = right
        .x_um
        .checked_add(right.width_um)
        .ok_or(PlanError::GeometryOverflow)?;
    let left_bottom = left
        .y_um
        .checked_add(left.height_um)
        .ok_or(PlanError::GeometryOverflow)?;
    let right_bottom = right
        .y_um
        .checked_add(right.height_um)
        .ok_or(PlanError::GeometryOverflow)?;
    Ok(left.x_um < right_right
        && right.x_um < left_right
        && left.y_um < right_bottom
        && right.y_um < left_bottom)
}

/// Where each of `input.item_count` labels lands: the slot from
/// `options.first_slot` on the first sheet, then every slot of each next
/// sheet. Every label must be the size of its slot, and the sheets, drawn at
/// `options.dpi`, within the limits.
pub fn plan(
    input: SheetPlanInput,
    definition: &SheetDefinition,
    options: SheetOptions,
    limits: &Limits,
) -> Result<SheetPlan, PlanError> {
    if input.item_count == 0 {
        return Err(PlanError::EmptyJob);
    }
    if input.item_count > limits.max_sheet_items {
        return Err(PlanError::LimitExceeded);
    }
    let layout = normalize_layout(definition, limits)?;
    if options.first_slot >= layout.slots.len() {
        return Err(PlanError::InvalidFirstSlot {
            first_slot: options.first_slot,
        });
    }
    let (paper_width, paper_height) = paper_dots(&layout, options.dpi, limits)?;
    let pixels_per_page = u64::from(paper_width)
        .checked_mul(u64::from(paper_height))
        .ok_or(PlanError::GeometryOverflow)?;
    let first_capacity = layout.slots.len() - options.first_slot;
    let item_count = usize::try_from(input.item_count).map_err(|_| PlanError::LimitExceeded)?;
    let remaining = item_count.saturating_sub(first_capacity);
    let additional_pages = if remaining == 0 {
        0
    } else {
        remaining.div_ceil(layout.slots.len())
    };
    let page_count = 1usize
        .checked_add(additional_pages)
        .ok_or(PlanError::GeometryOverflow)?;
    if page_count > usize::try_from(limits.max_pages).map_err(|_| PlanError::LimitExceeded)? {
        return Err(PlanError::LimitExceeded);
    }
    let total_pixels = pixels_per_page
        .checked_mul(u64::try_from(page_count).map_err(|_| PlanError::GeometryOverflow)?)
        .ok_or(PlanError::GeometryOverflow)?;
    if total_pixels > limits.max_total_pixels {
        return Err(PlanError::RasterTooLarge);
    }
    let mut placements = Vec::with_capacity(item_count);
    for item in 0..item_count {
        let (page, slot) = if item < first_capacity {
            (0, options.first_slot + item)
        } else {
            let offset = item - first_capacity;
            (1 + offset / layout.slots.len(), offset % layout.slots.len())
        };
        let target = layout.slots[slot];
        ensure_size(item, input.label_width_um, input.label_height_um, target)?;
        placements.push(SheetPlacement { item, page, slot });
    }
    Ok(SheetPlan {
        page_count,
        layout,
        placements,
    })
}

/// Checks that label `item` is the size of the slot it lands in.
pub fn ensure_size(
    item: usize,
    actual_width_um: i64,
    actual_height_um: i64,
    target: SheetSlot,
) -> Result<(), PlanError> {
    if actual_width_um == target.width_um && actual_height_um == target.height_um {
        Ok(())
    } else {
        Err(PlanError::LabelSizeMismatch {
            item,
            actual_width_um,
            actual_height_um,
            expected_width_um: target.width_um,
            expected_height_um: target.height_um,
        })
    }
}

/// The size of a sheet of `layout` in dots at `dpi`, within the dots of one
/// sheet.
pub fn paper_dots(
    layout: &SheetLayout,
    dpi: NonZeroU16,
    limits: &Limits,
) -> Result<(u32, u32), PlanError> {
    let width = dots(layout.paper_width_um, dpi)?;
    let height = dots(layout.paper_height_um, dpi)?;
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(PlanError::GeometryOverflow)?;
    if pixels > limits.max_canvas_pixels {
        return Err(PlanError::RasterTooLarge);
    }
    Ok((width, height))
}

/// A length in micrometres as dots at `dpi`, halves away from zero, as the
/// v5 renderer rounds it (`v5::render::micrometres_to_dots`).
pub fn dots(value_um: i64, dpi: NonZeroU16) -> Result<u32, PlanError> {
    let product = i128::from(value_um) * i128::from(dpi.get());
    let magnitude = (product.abs() + 12_700) / 25_400;
    let value = if product < 0 { -magnitude } else { magnitude };
    u32::try_from(value).map_err(|_| PlanError::GeometryOverflow)
}

/// The sheet layout of a v6 output profile's imposition, named `id`: a grid
/// in the imposition's fill order, or the explicit slots in the order the
/// profile lists them, which no fill order changes, as v5 explicit layouts
/// have none. The first slot is the imposition's `firstSlot`, which
/// [`SheetOptions`] carries. A grid of more rows or columns than a v5 grid
/// holds, which the schema's 200 keeps out, is held at 65,535, which the
/// slot limit then refuses.
///
/// `None` for a preset sheet (`{"preset": "..."}`): this crate has no sheet
/// catalogue (`schema/studio-output-profile.md`, `imposition.sheet.preset`),
/// so the caller reads the preset as a grid or explicit sheet first.
#[cfg(feature = "model")]
#[must_use]
pub fn sheet_definition(imposition: &OutputProfileImposition, id: &str) -> Option<SheetDefinition> {
    let length = |value: std::num::NonZeroU64| i64::try_from(value.get()).unwrap_or(i64::MAX);
    match &imposition.sheet {
        Sheet::Preset { .. } => None,
        Sheet::Grid(grid) => Some(SheetDefinition::Grid {
            grid: SheetGrid {
                id: id.to_owned(),
                paper_width_um: length(grid.paper_width.0),
                paper_height_um: length(grid.paper_height.0),
                rows: u16::try_from(grid.rows.get()).unwrap_or(u16::MAX),
                columns: u16::try_from(grid.columns.get()).unwrap_or(u16::MAX),
                label_width_um: length(grid.label_width.0),
                label_height_um: length(grid.label_height.0),
                margin_left_um: grid.margin_left.0,
                margin_top_um: grid.margin_top.0,
                gap_x_um: grid.gap_x.0,
                gap_y_um: grid.gap_y.0,
                fill_order: match imposition.fill_order {
                    OutputProfileImpositionFillOrder::RowMajor => FillOrder::RowMajor,
                    OutputProfileImpositionFillOrder::ColumnMajor => FillOrder::ColumnMajor,
                },
            },
        }),
        Sheet::Explicit(sheet) => Some(SheetDefinition::Explicit {
            layout: SheetLayout {
                id: id.to_owned(),
                paper_width_um: length(sheet.paper_width.0),
                paper_height_um: length(sheet.paper_height.0),
                slots: sheet
                    .slots
                    .iter()
                    .map(|slot| SheetSlot {
                        x_um: slot.x.0,
                        y_um: slot.y.0,
                        width_um: length(slot.width.0),
                        height_um: length(slot.height.0),
                    })
                    .collect(),
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(order: FillOrder) -> SheetDefinition {
        SheetDefinition::Grid {
            grid: SheetGrid {
                id: "test".into(),
                paper_width_um: 100_000,
                paper_height_um: 100_000,
                rows: 2,
                columns: 2,
                label_width_um: 20_000,
                label_height_um: 10_000,
                margin_left_um: 5_000,
                margin_top_um: 7_000,
                gap_x_um: 2_000,
                gap_y_um: 3_000,
                fill_order: order,
            },
        }
    }

    /// The dots of a length round halves away from zero, as the v5 renderer's.
    #[test]
    fn dots_round_halves_away_from_zero() {
        let dpi = NonZeroU16::new(254).unwrap();
        assert_eq!(dots(50, dpi), Ok(1));
        assert_eq!(dots(49, dpi), Ok(0));
        assert_eq!(dots(210_000, NonZeroU16::new(300).unwrap()), Ok(2480));
        assert_eq!(dots(-100, dpi), Err(PlanError::GeometryOverflow));
    }

    #[test]
    fn the_first_slot_applies_to_the_first_sheet_only() {
        let result = plan(
            SheetPlanInput {
                item_count: 5,
                label_width_um: 20_000,
                label_height_um: 10_000,
            },
            &grid(FillOrder::ColumnMajor),
            SheetOptions {
                first_slot: 3,
                dpi: NonZeroU16::new(100).unwrap(),
            },
            &Limits::default(),
        )
        .unwrap();
        assert_eq!(result.page_count, 2);
        assert_eq!(
            result
                .placements
                .iter()
                .map(|placement| (placement.page, placement.slot))
                .collect::<Vec<_>>(),
            [(0, 3), (1, 0), (1, 1), (1, 2), (1, 3)]
        );
        assert_eq!(
            (result.layout.slots[1].x_um, result.layout.slots[1].y_um),
            (5_000, 20_000)
        );
    }
}
