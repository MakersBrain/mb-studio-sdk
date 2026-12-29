// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::bitmap;
use crate::codes::barcode as barcode_codes;
use crate::v5::document::{
    BarcodeSymbology, Bounds, Common, Document, Element, FontStyle, HorizontalAlign, TextOverflow,
    VerticalAlign,
};
use crate::v5::limits::ProcessingLimits;
use crate::v5::raster::{Dither, GrayRaster, MonoRaster};
use qrcode::{EcLevel, QrCode};
use serde::Serialize;
use thiserror::Error;

mod runs;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("document validation failed: {0}")]
    Validation(String),
    #[error("canvas is too large")]
    TooLarge,
    #[error("unsupported resource element: {0}")]
    Resource(String),
    #[error("invalid barcode data: {0}")]
    Barcode(String),
    #[error("QR data is invalid or too large")]
    Qr,
    #[error("embedded font is invalid: {0}")]
    Font(String),
}
#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    pub dither: Dither,
    pub max_pixels: u64,
}
impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            dither: Dither::Threshold(128),
            max_pixels: 100_000_000,
        }
    }
}

pub const LAYOUT_VERSION: &str = "mb-printer-layout-v1";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasuredElementBounds {
    pub instance_id: String,
    pub source_element_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<String>,
    pub bounds: Bounds,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentMeasurement {
    pub elements: Vec<MeasuredElementBounds>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_bounds: Option<Bounds>,
    pub layout_version: &'static str,
}

/// Resolve the canonical document dither extension for every host target.
pub fn options_for_document(document: &Document) -> RenderOptions {
    let setting = document.extensions.get("makersbrain.render:dither");
    let algorithm = setting
        .and_then(|value| value.get("algorithm"))
        .and_then(serde_json::Value::as_str);
    let threshold = setting
        .and_then(|value| value.get("threshold"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u8::try_from(value).ok())
        .unwrap_or(128);
    let dither = match algorithm {
        Some("auto") => Dither::Auto,
        Some("threshold") => Dither::Threshold(threshold),
        Some("bayer") => Dither::Bayer4,
        Some("floyd-steinberg") => Dither::FloydSteinberg,
        Some("atkinson") => Dither::Atkinson,
        Some(_) | None => RenderOptions::default().dither,
    };
    RenderOptions {
        dither,
        ..Default::default()
    }
}
pub fn micrometres_to_dots(value: i64, dpi: u16) -> i64 {
    round_ratio(value as i128 * dpi as i128, 25_400)
}
fn round_ratio(n: i128, d: i128) -> i64 {
    let sign = if n < 0 { -1 } else { 1 };
    let n = n.abs();
    (sign * ((n + d / 2) / d)) as i64
}
pub fn render(doc: &Document, options: RenderOptions) -> Result<MonoRaster, RenderError> {
    render_with_limits(doc, options, &ProcessingLimits::default())
}

/// Render with an explicit decoded resource pixel limit.
pub fn render_with_resource_limit(
    doc: &Document,
    options: RenderOptions,
    max_resource_pixels: u64,
) -> Result<MonoRaster, RenderError> {
    let limits = ProcessingLimits {
        max_resource_pixels,
        ..ProcessingLimits::default()
    };
    render_with_limits(doc, options, &limits)
}

pub fn render_with_limits(
    doc: &Document,
    options: RenderOptions,
    limits: &ProcessingLimits,
) -> Result<MonoRaster, RenderError> {
    render_gray_with_limits(doc, options, limits)?
        .dither(options.dither)
        .map_err(|_| RenderError::TooLarge)
}

/// The render before its dithering: the grey canvas that
/// [`render_with_limits`] dithers with `options.dither`, with the same
/// checks and errors. The tests hold the two copies of `raster.rs` to the
/// same dithering of it (story E2-12).
pub fn render_gray_with_limits(
    doc: &Document,
    mut options: RenderOptions,
    limits: &ProcessingLimits,
) -> Result<GrayRaster, RenderError> {
    doc.validate_with_limits(limits).map_err(|e| {
        RenderError::Validation(
            e.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    let w = micrometres_to_dots(doc.media.width, doc.media.dpi);
    let h = micrometres_to_dots(doc.media.height, doc.media.dpi);
    let (Ok(width), Ok(height)) = (u32::try_from(w), u32::try_from(h)) else {
        return Err(RenderError::TooLarge);
    };
    options.max_pixels = options.max_pixels.min(limits.max_canvas_pixels);
    let canvas_pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(RenderError::TooLarge)?;
    let mut budget = RenderBudget::new(limits.max_total_pixels);
    budget.add(canvas_pixels)?;
    budget.add(canvas_pixels)?;
    let paper = doc
        .media
        .background
        .as_deref()
        .and_then(crate::v5::document::parse_hex_colour)
        .map_or(255, crate::v5::resources::rec709_luma);
    let mut canvas = GrayRaster::try_new(width, height, paper, options.max_pixels)
        .map_err(|_| RenderError::TooLarge)?;
    let mut elements: Vec<_> = doc.elements.iter().collect();
    elements.sort_by_key(|e| common(e).z_order);
    for e in elements {
        if effectively_visible(e, doc) {
            let source = effective_zone(e, doc);
            draw(
                &mut canvas,
                e,
                doc.media.dpi,
                doc,
                source,
                limits,
                &mut budget,
            )?;
            if let Some(source) = source {
                for zone in &doc.media.zones {
                    if zone.id != source && zone_clones(&doc.media.zones, &zone.id, source) {
                        draw(
                            &mut canvas,
                            e,
                            doc.media.dpi,
                            doc,
                            Some(&zone.id),
                            limits,
                            &mut budget,
                        )?
                    }
                }
            }
        }
    }
    Ok(canvas)
}

/// Measure physical ink bounds with the same placement and drawing code used by rendering.
/// The temporary canvas grows past the authored cut line so unrotated auto-height text is not
/// clipped by the current finite media height.
pub fn measure_with_limits(
    doc: &Document,
    limits: &ProcessingLimits,
) -> Result<DocumentMeasurement, RenderError> {
    doc.validate_with_limits(limits).map_err(|errors| {
        RenderError::Validation(
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    let width = u32::try_from(micrometres_to_dots(doc.media.width, doc.media.dpi))
        .map_err(|_| RenderError::TooLarge)?;
    let height = measurement_height_dots(doc, limits)?;
    let canvas_pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(RenderError::TooLarge)?;
    if canvas_pixels > limits.max_canvas_pixels {
        return Err(RenderError::TooLarge);
    }

    let mut elements = Vec::new();
    let mut ordered: Vec<_> = doc.elements.iter().collect();
    ordered.sort_by_key(|element| common(element).z_order);
    for element in ordered {
        if matches!(element, Element::Group { .. }) || !effectively_visible(element, doc) {
            continue;
        }
        let source = effective_zone(element, doc);
        let mut placements = vec![source.map(str::to_owned)];
        if let Some(source_id) = source {
            placements.extend(
                doc.media
                    .zones
                    .iter()
                    .filter(|zone| {
                        zone.id != source_id && zone_clones(&doc.media.zones, &zone.id, source_id)
                    })
                    .map(|zone| Some(zone.id.clone())),
            );
        }
        for zone_id in placements {
            let mut layer = GrayRaster::try_new(width, height, 255, limits.max_canvas_pixels)
                .map_err(|_| RenderError::TooLarge)?;
            let mut budget = RenderBudget::new(limits.max_total_pixels);
            draw_with(
                &mut layer,
                element,
                doc.media.dpi,
                doc,
                zone_id.as_deref(),
                limits,
                &mut budget,
                Mode::Mask,
            )?;
            if let Some(bounds) = gray_ink_bounds(&layer, doc.media.dpi) {
                let source_id = common(element).id.clone();
                let instance_id = zone_id
                    .as_ref()
                    .map_or_else(|| source_id.clone(), |zone| format!("{source_id}@{zone}"));
                elements.push(MeasuredElementBounds {
                    instance_id,
                    source_element_id: source_id,
                    zone_id,
                    bounds,
                });
            }
        }
    }
    let content_bounds = elements
        .iter()
        .map(|element| element.bounds)
        .reduce(union_physical_bounds);
    Ok(DocumentMeasurement {
        elements,
        content_bounds,
        layout_version: LAYOUT_VERSION,
    })
}

fn measurement_height_dots(doc: &Document, limits: &ProcessingLimits) -> Result<u32, RenderError> {
    let mut bottom = micrometres_to_dots(doc.media.height, doc.media.dpi).max(1);
    for element in &doc.elements {
        if matches!(element, Element::Group { .. }) || !effectively_visible(element, doc) {
            continue;
        }
        let source = effective_zone(element, doc);
        let mut zones = vec![source];
        if let Some(source_id) = source {
            zones.extend(
                doc.media
                    .zones
                    .iter()
                    .filter(|zone| {
                        zone.id != source_id && zone_clones(&doc.media.zones, &zone.id, source_id)
                    })
                    .map(|zone| Some(zone.id.as_str())),
            );
        }
        for zone in zones {
            let placement = placement_px(common(element), doc.media.dpi, doc, zone);
            let candidate = if placement.rotation_millidegrees == 0 {
                i64::from(placement.y)
                    + i64::from(
                        auto_height_dots(element, placement, doc, limits)?.unwrap_or(placement.h),
                    )
                    + i64::from(stroke_extension_dots(element, doc.media.dpi))
                    + 2
            } else {
                // The lowest row a turned part can reach: the bottom of the square `rotate_layer`
                // reads, which holds the reach of the part's stroke (story E3-21b).
                let reach = parts(element)
                    .into_iter()
                    .map(|(part, _)| ink_extent(element, part, placement, doc.media.dpi).reach)
                    .max()
                    .unwrap_or(0);
                i64::from(placement.y)
                    + i64::from(placement.h) / 2
                    + turn_radius(placement, reach)
                    + 1
            };
            bottom = bottom.max(candidate);
        }
    }
    u32::try_from(bottom.max(1)).map_err(|_| RenderError::TooLarge)
}

fn auto_height_dots(
    element: &Element,
    placement: Placement,
    doc: &Document,
    limits: &ProcessingLimits,
) -> Result<Option<i32>, RenderError> {
    if let Element::Text {
        runs: Some(runs),
        overflow: TextOverflow::AutoHeight,
        horizontal_align,
        vertical_align,
        line_height_permille,
        ..
    } = element
    {
        let layout = TextLayout {
            x: placement.x,
            y: placement.y,
            w: placement.w,
            h: placement.h,
            size: 1,
            horizontal: *horizontal_align,
            vertical: *vertical_align,
            overflow: TextOverflow::AutoHeight,
            spacing: 0,
            line_height_permille: line_height_permille.map(|permille| permille as i32),
            ink: Ink::BLACK,
            italic: false,
            underline: false,
            // Laid out only: no glyph is drawn.
            page_pixels: u64::MAX,
        };
        let height = runs::height(layout, &text_defaults(element), runs, doc, limits)?;
        return Ok(Some(height.max(placement.h)));
    }
    let Element::Text {
        text,
        font_resource,
        font_size,
        overflow: TextOverflow::AutoHeight,
        letter_spacing,
        line_height_permille,
        ..
    } = element
    else {
        return Ok(None);
    };
    let size = bitmap::text_size(*font_size, doc.media.dpi) as i32;
    let spacing = micrometres_to_dots(letter_spacing.unwrap_or(0), doc.media.dpi) as i32;
    // Same line boxes as drawing: CSS boxes of `pitch` with a line height, stacked em boxes without.
    let height = |count: i32, line_size: i32| match line_height_permille {
        Some(permille) => count * (line_size * *permille as i32 / 1000).max(1),
        None => count * line_size,
    };
    let lines = if let Some(id) = font_resource {
        let resource = doc
            .resources
            .iter()
            .find(|resource| resource.id == *id)
            .ok_or_else(|| RenderError::Resource(id.clone()))?;
        let bytes = sfnt_bytes(
            resource
                .decoded_bytes_with_limits(limits)
                .map_err(|_| RenderError::Font(id.clone()))?,
            limits,
        )?;
        let face = rustybuzz::Face::from_slice(&bytes, 0)
            .ok_or_else(|| RenderError::Font("cannot parse OpenType face".into()))?;
        height(
            embedded_wrap(&face, text, size, placement.w, spacing).len() as i32,
            size,
        )
    } else {
        // The bitmap face's lines, which the shared rules wrap (story E4-11).
        let plain = bitmap::plain(
            text,
            i64::from(size),
            i64::from(spacing),
            bitmap::Settings {
                width: i64::from(placement.w),
                height: i64::from(placement.h),
                overflow: bitmap::Overflow::AutoHeight,
                line_height: line_height_permille.map(i64::from),
            },
        );
        within_i32(count(plain.lines.len()).saturating_mul(plain.pitch))
    };
    Ok(Some(lines.max(placement.h)))
}

fn stroke_extension_dots(element: &Element, dpi: u16) -> i32 {
    match element {
        Element::Line { stroke_width, .. }
        | Element::Rectangle { stroke_width, .. }
        | Element::Ellipse { stroke_width, .. }
        | Element::Triangle { stroke_width, .. } => {
            (micrometres_to_dots(*stroke_width, dpi).max(1) as i32 + 1) / 2
        }
        _ => 0,
    }
}

fn gray_ink_bounds(raster: &GrayRaster, dpi: u16) -> Option<Bounds> {
    let mut left = raster.width;
    let mut top = raster.height;
    let mut right = 0;
    let mut bottom = 0;
    let mut found = false;
    for y in 0..raster.height {
        for x in 0..raster.width {
            if raster.pixels[(y * raster.width + x) as usize] < 255 {
                found = true;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
    }
    found.then(|| {
        let x = dots_to_micrometres_floor(left, dpi);
        let y = dots_to_micrometres_floor(top, dpi);
        let right_um = dots_to_micrometres_ceil(right, dpi);
        let bottom_um = dots_to_micrometres_ceil(bottom, dpi);
        Bounds {
            x,
            y,
            width: right_um - x,
            height: bottom_um - y,
        }
    })
}

fn dots_to_micrometres_floor(value: u32, dpi: u16) -> i64 {
    i64::try_from(u128::from(value) * 25_400 / u128::from(dpi)).unwrap_or(i64::MAX)
}
fn dots_to_micrometres_ceil(value: u32, dpi: u16) -> i64 {
    i64::try_from((u128::from(value) * 25_400).div_ceil(u128::from(dpi))).unwrap_or(i64::MAX)
}
fn union_physical_bounds(left: Bounds, right: Bounds) -> Bounds {
    let x = left.x.min(right.x);
    let y = left.y.min(right.y);
    let right_edge = (left.x + left.width).max(right.x + right.width);
    let bottom_edge = (left.y + left.height).max(right.y + right.height);
    Bounds {
        x,
        y,
        width: right_edge - x,
        height: bottom_edge - y,
    }
}

fn effectively_visible(element: &Element, doc: &Document) -> bool {
    if !common(element).visible {
        return false;
    }
    let mut group = common(element).group_id.as_deref();
    for _ in 0..doc.elements.len() {
        let Some(parent) =
            group.and_then(|id| doc.elements.iter().find(|item| common(item).id == id))
        else {
            return group.is_none();
        };
        if !common(parent).visible {
            return false;
        }
        group = common(parent).group_id.as_deref();
    }
    group.is_none()
}
fn image_is_inverted(doc: &Document, element_id: &str) -> bool {
    doc.extensions
        .get("makersbrain.render:images")
        .and_then(|value| value.get(element_id))
        .and_then(|value| value.get("invert"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}
fn effective_zone<'a>(element: &'a Element, doc: &'a Document) -> Option<&'a str> {
    let mut current = Some(element);
    for _ in 0..=doc.elements.len() {
        let item = current?;
        if let Some(zone) = common(item)
            .constraints
            .as_ref()
            .and_then(|constraints| constraints.zone.as_deref())
        {
            return Some(zone);
        }
        current = common(item).group_id.as_deref().and_then(|id| {
            doc.elements
                .iter()
                .find(|candidate| common(candidate).id == id)
        });
    }
    None
}
fn common(e: &Element) -> &Common {
    match e {
        Element::Text { common, .. }
        | Element::Image { common, .. }
        | Element::Svg { common, .. }
        | Element::Line { common, .. }
        | Element::Rectangle { common, .. }
        | Element::Ellipse { common, .. }
        | Element::Triangle { common, .. }
        | Element::Barcode { common, .. }
        | Element::QrCode { common, .. }
        | Element::Group { common, .. } => common,
    }
}
#[derive(Debug, Clone, Copy)]
struct Placement {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rotation_millidegrees: i32,
}
struct RenderBudget {
    pixels: u64,
    limit: u64,
}
impl RenderBudget {
    fn new(limit: u64) -> Self {
        Self { pixels: 0, limit }
    }
    fn add(&mut self, pixels: u64) -> Result<(), RenderError> {
        self.pixels = self
            .pixels
            .checked_add(pixels)
            .ok_or(RenderError::TooLarge)?;
        if self.pixels > self.limit {
            Err(RenderError::TooLarge)
        } else {
            Ok(())
        }
    }
}
const TRIG_SCALE: i64 = 1_000_000_000;
fn fixed_trig(millidegrees: i32) -> (i64, i64) {
    const ATAN_MDEG: [i32; 17] = [
        45_000, 26_565, 14_036, 7_125, 3_576, 1_790, 895, 448, 224, 112, 56, 28, 14, 7, 3, 2, 1,
    ];
    match millidegrees.rem_euclid(360_000) {
        0 => return (TRIG_SCALE, 0),
        90_000 => return (0, TRIG_SCALE),
        180_000 => return (-TRIG_SCALE, 0),
        270_000 => return (0, -TRIG_SCALE),
        _ => {}
    }
    let mut angle = millidegrees.rem_euclid(360_000);
    if angle > 180_000 {
        angle -= 360_000;
    }
    let sign = if angle > 90_000 {
        angle -= 180_000;
        -1
    } else if angle < -90_000 {
        angle += 180_000;
        -1
    } else {
        1
    };
    // CORDIC gain compensation, rounded to the shared 1e9 fixed-point scale.
    let mut x = 607_252_935i64;
    let mut y = 0i64;
    let mut remaining = angle;
    for (shift, step) in ATAN_MDEG.into_iter().enumerate() {
        let divisor = 1i64 << shift;
        let (next_x, next_y) = if remaining >= 0 {
            (x - y / divisor, y + x / divisor)
        } else {
            (x + y / divisor, y - x / divisor)
        };
        x = next_x;
        y = next_y;
        remaining += if remaining >= 0 { -step } else { step };
    }
    (x * sign, y * sign)
}
fn rotate_fixed(x: i64, y: i64, angle: i32) -> (i64, i64) {
    let (cos, sin) = fixed_trig(angle);
    (
        round_ratio(
            i128::from(cos) * i128::from(x) - i128::from(sin) * i128::from(y),
            i128::from(TRIG_SCALE),
        ),
        round_ratio(
            i128::from(sin) * i128::from(x) + i128::from(cos) * i128::from(y),
            i128::from(TRIG_SCALE),
        ),
    )
}
fn placement_px(c: &Common, dpi: u16, doc: &Document, zone_override: Option<&str>) -> Placement {
    let t = &c.transform;
    // Centres use doubled micrometres so half-unit geometry stays exact.
    let mut cx2 = 2 * t.x + t.width;
    let mut cy2 = 2 * t.y + t.height;
    let mut rotation = t.rotation_millidegrees;
    let mut group = c.group_id.as_deref();
    let mut depth = 0;
    while let Some(id) = group {
        if depth >= 32 {
            break;
        }
        let Some(g) = doc.elements.iter().find(|e| common(e).id == id) else {
            break;
        };
        let gt = &common(g).transform;
        let (dx, dy) = rotate_fixed(cx2 - gt.width, cy2 - gt.height, gt.rotation_millidegrees);
        cx2 = 2 * gt.x + gt.width + dx;
        cy2 = 2 * gt.y + gt.height + dy;
        rotation = rotation.wrapping_add(gt.rotation_millidegrees);
        group = common(g).group_id.as_deref();
        depth += 1
    }
    if let Some(zone) = zone_override
        .or_else(|| c.constraints.as_ref().and_then(|x| x.zone.as_deref()))
        .and_then(|id| doc.media.zones.iter().find(|z| z.id == id))
    {
        cx2 += 2 * zone.bounds.x;
        cy2 += 2 * zone.bounds.y;
    }
    let w = micrometres_to_dots(t.width, dpi).max(1) as i32;
    let h = micrometres_to_dots(t.height, dpi).max(1) as i32;
    let center_x = round_ratio(i128::from(cx2) * i128::from(dpi), 50_800) as i32;
    let center_y = round_ratio(i128::from(cy2) * i128::from(dpi), 50_800) as i32;
    Placement {
        x: center_x - w / 2,
        y: center_y - h / 2,
        w,
        h,
        rotation_millidegrees: rotation.rem_euclid(360_000),
    }
}
fn draw(
    c: &mut GrayRaster,
    e: &Element,
    dpi: u16,
    doc: &Document,
    zone_override: Option<&str>,
    limits: &ProcessingLimits,
    budget: &mut RenderBudget,
) -> Result<(), RenderError> {
    draw_with(c, e, dpi, doc, zone_override, limits, budget, Mode::Print)
}
/// `Print` draws each part in its colour and opacity. `Mask` draws everything solid black and
/// opaque, so measurement sees where ink lands even for white or translucent elements.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Print,
    Mask,
}
#[allow(clippy::too_many_arguments)]
fn draw_with(
    c: &mut GrayRaster,
    e: &Element,
    dpi: u16,
    doc: &Document,
    zone_override: Option<&str>,
    limits: &ProcessingLimits,
    budget: &mut RenderBudget,
    mode: Mode,
) -> Result<(), RenderError> {
    if matches!(e, Element::Group { .. }) {
        return Ok(());
    }
    let placement = placement_px(common(e), dpi, doc, zone_override);
    let opacity = match mode {
        Mode::Print => effective_opacity(e, doc),
        Mode::Mask => 1000,
    };
    if opacity == 0 {
        return Ok(());
    }
    // A translucent element is drawn opaque, then blended with what was underneath, so
    // overlapping strokes and glyphs do not darken where they cross.
    let before = if opacity < 1000 {
        budget.add(u64::from(c.width) * u64::from(c.height))?;
        Some(c.clone())
    } else {
        None
    };
    // A glyph may have as many pixels as the canvas, also on a smaller layer to be turned.
    let page_pixels = u64::from(c.width) * u64::from(c.height);
    for (part, ink) in parts(e) {
        let ink = match mode {
            Mode::Print => ink,
            Mode::Mask => ink.map(|_| Ink::BLACK),
        };
        if placement.rotation_millidegrees == 0 {
            draw_at(
                c,
                e,
                dpi,
                doc,
                placement,
                limits,
                budget,
                part,
                ink,
                page_pixels,
            )?;
            continue;
        }
        let turn = Turn::new(
            placement,
            ink_extent(e, part, placement, dpi),
            c.width,
            c.height,
        )?;
        budget.add(u64::from(turn.width) * u64::from(turn.height))?;
        let mut layer = GrayRaster::try_new(turn.width, turn.height, 255, limits.max_canvas_pixels)
            .map_err(|_| RenderError::TooLarge)?;
        // Inked parts go onto the layer as a black coverage mask and take their colour when
        // the layer is turned onto the canvas, so white ink survives the trip.
        draw_at(
            &mut layer,
            e,
            dpi,
            doc,
            turn.on_layer(placement)?,
            limits,
            budget,
            part,
            ink.map(|_| Ink::BLACK),
            page_pixels,
        )?;
        rotate_layer(c, &layer, &turn, ink);
    }
    if let Some(before) = before {
        blend_back(c, &before, opacity);
    }
    Ok(())
}
/// What a text element's runs fall back to. Only called for text.
fn text_defaults(e: &Element) -> runs::Defaults<'_> {
    let Element::Text {
        font_resource,
        font_size,
        color,
        font_style,
        underline,
        letter_spacing,
        ..
    } = e
    else {
        unreachable!("text_defaults is only called for text elements")
    };
    runs::Defaults {
        font_resource: font_resource.as_ref(),
        font_size: *font_size,
        color: color.as_ref(),
        italic: *font_style == Some(FontStyle::Italic),
        underline: *underline == Some(true),
        letter_spacing: letter_spacing.unwrap_or(0),
    }
}
/// The grey an inked part prints at. Pictures carry their own greys and have no ink.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Ink {
    level: u8,
}
impl Ink {
    const BLACK: Self = Self { level: 0 };
    fn from_colour(colour: Option<&String>) -> Self {
        colour
            .and_then(|value| crate::v5::document::parse_hex_colour(value))
            .map_or(Self::BLACK, |rgb| Self {
                level: crate::v5::resources::rec709_luma(rgb),
            })
    }
    /// Barcodes and QR codes must not be dithered: a speckled bar or module may not scan. A dark
    /// colour prints solid black and a light one (from mid-grey up) not at all.
    fn machine_readable(colour: Option<&String>) -> Self {
        Self {
            level: if Self::from_colour(colour).level < 128 {
                0
            } else {
                255
            },
        }
    }
}
/// Which piece of an element a drawing pass paints; shapes paint their fill and outline separately
/// so each can have its own colour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Whole,
    Fill,
    Outline,
    /// The runs of a text element that print in this ink.
    Text(Ink),
}
fn parts(e: &Element) -> Vec<(Part, Option<Ink>)> {
    match e {
        Element::Rectangle {
            fill,
            fill_color,
            stroke_color,
            stroke_width,
            ..
        }
        | Element::Ellipse {
            fill,
            fill_color,
            stroke_color,
            stroke_width,
            ..
        }
        | Element::Triangle {
            fill,
            fill_color,
            stroke_color,
            stroke_width,
            ..
        } => {
            let mut parts = Vec::new();
            if *fill {
                parts.push((Part::Fill, Some(Ink::from_colour(fill_color.as_ref()))));
            }
            // v4 drew a filled shape without its outline; v5 adds one when it names a colour.
            if (!*fill || stroke_color.is_some()) && *stroke_width > 0 {
                parts.push((Part::Outline, Some(Ink::from_colour(stroke_color.as_ref()))));
            }
            parts
        }
        Element::Line { stroke_color, .. } => {
            vec![(Part::Whole, Some(Ink::from_colour(stroke_color.as_ref())))]
        }
        Element::Text {
            runs: Some(runs), ..
        } => runs::inks(&text_defaults(e), runs)
            .into_iter()
            .map(|ink| (Part::Text(ink), Some(ink)))
            .collect(),
        Element::Text { color, .. } => {
            vec![(Part::Whole, Some(Ink::from_colour(color.as_ref())))]
        }
        Element::Barcode { color, .. } | Element::QrCode { color, .. } => {
            vec![(Part::Whole, Some(Ink::machine_readable(color.as_ref())))]
        }
        Element::Image { .. } | Element::Svg { .. } => vec![(Part::Whole, None)],
        Element::Group { .. } => vec![],
    }
}
/// An element's opacity times its enclosing groups', in thousandths.
fn effective_opacity(e: &Element, doc: &Document) -> u32 {
    let mut opacity = u32::from(common(e).opacity_permille.unwrap_or(1000).min(1000));
    let mut group = common(e).group_id.as_deref();
    let mut depth = 0;
    while let (Some(id), true) = (group, depth < 32) {
        let Some(parent) = doc.elements.iter().find(|item| common(item).id == id) else {
            break;
        };
        opacity =
            opacity * u32::from(common(parent).opacity_permille.unwrap_or(1000).min(1000)) / 1000;
        group = common(parent).group_id.as_deref();
        depth += 1;
    }
    opacity
}
/// Mixes the freshly drawn canvas with its earlier state: `before + (after - before) * opacity`.
fn blend_back(canvas: &mut GrayRaster, before: &GrayRaster, opacity: u32) {
    for (after, &under) in canvas.pixels.iter_mut().zip(&before.pixels) {
        if *after != under {
            let delta = i32::from(*after) - i32::from(under);
            *after =
                (i32::from(under) + (delta * opacity as i32 + delta.signum() * 500) / 1000) as u8;
        }
    }
}
/// Lays an inked pixel over the canvas: full coverage replaces it with the ink's grey,
/// partial coverage (glyph edges) mixes towards it.
fn paint(c: &mut GrayRaster, x: i32, y: i32, ink: Ink, coverage: u8) {
    if x >= 0 && y >= 0 && (x as u32) < c.width && (y as u32) < c.height {
        let pixel = &mut c.pixels[(y as u32 * c.width + x as u32) as usize];
        *pixel = mix(*pixel, ink.level, coverage);
    }
}
fn mix(under: u8, level: u8, coverage: u8) -> u8 {
    if coverage == 255 {
        return level;
    }
    let under = u32::from(under);
    let level = u32::from(level);
    let coverage = u32::from(coverage);
    ((under * (255 - coverage) + level * coverage + 127) / 255) as u8
}
#[allow(clippy::too_many_arguments)]
fn draw_at(
    c: &mut GrayRaster,
    e: &Element,
    dpi: u16,
    doc: &Document,
    placement: Placement,
    limits: &ProcessingLimits,
    budget: &mut RenderBudget,
    part: Part,
    ink: Option<Ink>,
    page_pixels: u64,
) -> Result<(), RenderError> {
    let Placement { x, y, w, h, .. } = placement;
    let ink = ink.unwrap_or(Ink::BLACK);
    let filled = part == Part::Fill;
    match e {
        Element::Line { stroke_width, .. } => line(
            c,
            x,
            y,
            x + w - 1,
            y + h - 1,
            micrometres_to_dots(*stroke_width, dpi).max(1) as i32,
            ink,
        ),
        Element::Rectangle { stroke_width, .. } => rect(
            c,
            x,
            y,
            w,
            h,
            filled,
            micrometres_to_dots(*stroke_width, dpi).max(1) as i32,
            ink,
        ),
        Element::Ellipse { stroke_width, .. } => ellipse(
            c,
            x,
            y,
            w,
            h,
            filled,
            micrometres_to_dots(*stroke_width, dpi).max(1) as i32,
            ink,
        ),
        Element::Triangle { stroke_width, .. } => triangle(
            c,
            x,
            y,
            w,
            h,
            filled,
            micrometres_to_dots(*stroke_width, dpi).max(1) as i32,
            ink,
        ),
        Element::Text {
            text: value,
            font_resource,
            font_size,
            horizontal_align,
            vertical_align,
            overflow,
            letter_spacing,
            line_height_permille,
            font_style,
            underline,
            runs,
            ..
        } => {
            let layout = TextLayout {
                x,
                y,
                w,
                h,
                size: bitmap::text_size(*font_size, dpi) as i32,
                horizontal: *horizontal_align,
                vertical: *vertical_align,
                overflow: *overflow,
                spacing: micrometres_to_dots(letter_spacing.unwrap_or(0), dpi) as i32,
                line_height_permille: line_height_permille.map(|permille| permille as i32),
                ink,
                italic: *font_style == Some(FontStyle::Italic),
                underline: *underline == Some(true),
                page_pixels,
            };
            if let Some(runs) = runs {
                let only = match part {
                    Part::Text(only) => Some(only),
                    _ => None,
                };
                runs::draw(c, layout, &text_defaults(e), runs, doc, limits, only, ink)?
            } else if let Some(id) = font_resource {
                let resource = doc
                    .resources
                    .iter()
                    .find(|r| r.id == *id)
                    .ok_or_else(|| RenderError::Resource(id.clone()))?;
                let bytes = sfnt_bytes(
                    resource
                        .decoded_bytes_with_limits(limits)
                        .map_err(|_| RenderError::Font(id.clone()))?,
                    limits,
                )?;
                text_embedded(c, layout, value, &bytes)?
            } else {
                text(c, layout, value)?
            }
        }
        Element::Barcode {
            data,
            symbology,
            human_readable,
            ..
        } => barcode(
            c,
            BarcodeLayout {
                x,
                y,
                w,
                h,
                symbology: *symbology,
                human_readable: *human_readable,
                ink,
                page_pixels,
            },
            data,
        )?,
        Element::QrCode {
            data,
            error_correction,
            quiet_zone,
            ..
        } => qr(c, x, y, w, h, data, *error_correction, *quiet_zone, ink)?,
        Element::Image { resource, crop, .. } => {
            let item = doc
                .resources
                .iter()
                .find(|r| r.id == *resource)
                .ok_or_else(|| RenderError::Resource(resource.clone()))?;
            let image = crate::v5::resources::normalize_with_limits(item, limits)
                .map_err(|e| RenderError::Resource(e.to_string()))?;
            budget.add(u64::from(image.width) * u64::from(image.height))?;
            let mut cropped = if let Some(bounds) = crop {
                let cropped = crop_source(&image, *bounds, limits.max_resource_pixels)?;
                budget.add(u64::from(cropped.width) * u64::from(cropped.height))?;
                cropped
            } else {
                image
            };
            if image_is_inverted(doc, &common(e).id) {
                for pixel in &mut cropped.pixels {
                    *pixel = 255 - *pixel;
                }
            }
            paste_fit(
                c,
                &cropped,
                x,
                y,
                w,
                h,
                common(e)
                    .constraints
                    .as_ref()
                    .is_some_and(|c| c.preserve_aspect),
            );
        }
        Element::Svg { resource, .. } => {
            let item = doc
                .resources
                .iter()
                .find(|r| r.id == *resource)
                .ok_or_else(|| RenderError::Resource(resource.clone()))?;
            let image = crate::v5::resources::normalize_with_limits(item, limits)
                .map_err(|e| RenderError::Resource(e.to_string()))?;
            budget.add(u64::from(image.width) * u64::from(image.height))?;
            paste_fit(
                c,
                &image,
                x,
                y,
                w,
                h,
                common(e)
                    .constraints
                    .as_ref()
                    .is_some_and(|c| c.preserve_aspect),
            );
        }
        Element::Group { .. } => {}
    }
    Ok(())
}
/// Where a part can put ink when drawn unrotated at its placement: its box, grown on every
/// side by `reach` dots, the reach of its stroke past the box. An axis is open (`false`) where
/// the part can ink past its box by an amount not computed here: auto-height text runs on below
/// its box, and a barcode or QR code larger than its box overflows it.
#[derive(Clone, Copy)]
struct InkExtent {
    reach: i64,
    bounded_x: bool,
    bounded_y: bool,
}
/// The [`InkExtent`] of `part` of `e` at `placement`, read from the drawing code: `line`'s
/// square brush reaches half its width, rounded down, past each end of a line and each corner of
/// a triangle's outline, and the rings of a rectangle's outline wider than the box (`rect`) reach
/// past it by the difference. Every other part stays inside its box: fills, ellipses, pictures
/// (`paste_fit`) and text, which is clipped to its box.
fn ink_extent(e: &Element, part: Part, placement: Placement, dpi: u16) -> InkExtent {
    // The brush width `draw_at` passes to the drawing functions.
    let stroke = |width: i64| i64::from(micrometres_to_dots(width, dpi).max(1) as i32);
    let reach = match (e, part) {
        (Element::Line { stroke_width, .. }, _)
        | (Element::Triangle { stroke_width, .. }, Part::Outline) => stroke(*stroke_width) / 2,
        (Element::Rectangle { stroke_width, .. }, Part::Outline) => {
            stroke(*stroke_width) - i64::from(placement.w.min(placement.h))
        }
        _ => 0,
    };
    let (bounded_x, bounded_y) = match e {
        Element::Text {
            overflow: TextOverflow::AutoHeight,
            ..
        } => (true, false),
        Element::Barcode { .. } => (false, true),
        Element::QrCode { .. } => (false, false),
        _ => (true, true),
    };
    InkExtent {
        reach: reach.max(0),
        bounded_x,
        bounded_y,
    }
}
/// Half the side of the square of canvas dots, about the centre of `placement`'s box, that
/// [`rotate_layer`] turns a part onto: half the diagonal of the box grown by the `reach` of the
/// part's stroke, plus 2. The square holds the circle that diagonal draws, so a stroke's ends
/// and corners are turned whole at every angle (story E3-21b); without a stroke it is the
/// square of the box's own diagonal, as before.
fn turn_radius(placement: Placement, reach: i64) -> i64 {
    let side = |length: i32| i128::from(length) + 2 * i128::from(reach);
    let squared = side(placement.w).pow(2) + side(placement.h).pow(2);
    let diagonal = integer_sqrt_ceil(u64::try_from(squared).unwrap_or(u64::MAX));
    i64::try_from(diagonal.div_ceil(2)).unwrap_or(i64::MAX / 4) + 2
}
/// How a rotated part is turned onto a canvas (story E3-21b). v5 used to draw it on a layer the
/// size of the canvas, which lost whatever its unrotated placement held beyond the canvas before
/// it was turned: a diagonal line held flat lost the end nearest the canvas's left or right edge.
/// The layer is now a window of the unrotated canvas, which may reach beyond the canvas, holding
/// every dot of the part's ink ([`InkExtent`]) that [`rotate_layer`] can turn onto the canvas
/// and no other: the canvas dots it reads (the square of [`turn_radius`], within the canvas),
/// turned back. So it never holds more than the part's own box, grown by its reach, or the box
/// of the turned image of the canvas, however large the part: for a W by H canvas, up to
/// (W + H)² / 2 dots, twice the canvas for a square one and more for a long one. Like the
/// canvas, it is refused as too large past the limits' canvas pixels and counted in their
/// total.
struct Turn {
    rotation: Rotation,
    /// The canvas dots read from the layer, inclusive; none when either range is empty.
    min_x: i64,
    max_x: i64,
    min_y: i64,
    max_y: i64,
    /// The layer's top-left corner on the unrotated canvas, and its size.
    left: i64,
    top: i64,
    width: u32,
    height: u32,
}
impl Turn {
    fn new(
        placement: Placement,
        extent: InkExtent,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<Self, RenderError> {
        let radius = turn_radius(placement, extent.reach);
        let (x, y) = (i64::from(placement.x), i64::from(placement.y));
        let (w, h) = (i64::from(placement.w), i64::from(placement.h));
        let (cx, cy) = (x + w / 2, y + h / 2);
        let min_x = cx.saturating_sub(radius).max(0);
        let max_x = cx.saturating_add(radius).min(i64::from(canvas_width) - 1);
        let min_y = cy.saturating_sub(radius).max(0);
        let max_y = cy.saturating_add(radius).min(i64::from(canvas_height) - 1);
        let rotation = Rotation::of(placement);
        let mut turn = Self {
            rotation,
            min_x,
            max_x,
            min_y,
            max_y,
            // Nothing is read: a one-dot layer at the box's corner, so that the part is still
            // drawn and refused as before when it cannot be.
            left: x,
            top: y,
            width: 1,
            height: 1,
        };
        if min_x > max_x || min_y > max_y {
            return Ok(turn);
        }
        // The dots read, turned back: each coordinate of `Rotation::back` is monotonic in a
        // linear function of the canvas dot, so its least and greatest values over the square
        // are at its corners.
        let corners = [
            (min_x, min_y),
            (max_x, min_y),
            (min_x, max_y),
            (max_x, max_y),
        ]
        .map(|(dx, dy)| rotation.back(dx, dy));
        let bounds = |values: [i64; 4]| {
            let least = values.into_iter().min().unwrap_or(0);
            (least, values.into_iter().max().unwrap_or(least))
        };
        let (read_left, read_right) = bounds(corners.map(|corner| corner.0));
        let (read_top, read_bottom) = bounds(corners.map(|corner| corner.1));
        // The ink's extent, its box ordered in case its size wrapped, grown by its reach.
        let span = |start: i64, size: i64| {
            let end = start + size - 1;
            (start.min(end) - extent.reach, start.max(end) + extent.reach)
        };
        let (ink_left, ink_right) = if extent.bounded_x {
            span(x, w)
        } else {
            (i64::MIN, i64::MAX)
        };
        let (ink_top, ink_bottom) = if extent.bounded_y {
            span(y, h)
        } else {
            (i64::MIN, i64::MAX)
        };
        let (left, right) = (read_left.max(ink_left), read_right.min(ink_right));
        let (top, bottom) = (read_top.max(ink_top), read_bottom.min(ink_bottom));
        if left > right || top > bottom {
            // No ink can be read. The box's corner, which every extent holds, is not read either.
            return Ok(turn);
        }
        let size = |first: i64, last: i64| u32::try_from(last - first + 1);
        let (Ok(width), Ok(height)) = (size(left, right), size(top, bottom)) else {
            return Err(RenderError::TooLarge);
        };
        turn.left = left;
        turn.top = top;
        turn.width = width;
        turn.height = height;
        Ok(turn)
    }
    /// `placement` moved onto the layer, whose top-left corner is the canvas dot (`left`,
    /// `top`).
    fn on_layer(&self, placement: Placement) -> Result<Placement, RenderError> {
        let moved =
            |at: i32, by: i64| i32::try_from(i64::from(at) - by).map_err(|_| RenderError::TooLarge);
        Ok(Placement {
            x: moved(placement.x, self.left)?,
            y: moved(placement.y, self.top)?,
            ..placement
        })
    }
}
/// A part's rotation about the centre of its box, which lies on a dot or half a dot, so it is
/// held in half dots.
#[derive(Clone, Copy)]
struct Rotation {
    cos: i64,
    sin: i64,
    cx2: i64,
    cy2: i64,
}
impl Rotation {
    fn of(placement: Placement) -> Self {
        let (cos, sin) = fixed_trig(placement.rotation_millidegrees);
        Self {
            cos,
            sin,
            cx2: 2 * i64::from(placement.x) + i64::from(placement.w) - 1,
            cy2: 2 * i64::from(placement.y) + i64::from(placement.h) - 1,
        }
    }
    /// The dot of the unrotated canvas that canvas dot (`dx`, `dy`) shows once the part is
    /// turned: that dot turned back about the centre. A point halfway between two dots goes to
    /// the one on the right or below (story E3-21b). v5 rounded it half away from zero, the same
    /// right of and below the middle of the canvas's first dot and one dot lower left of and
    /// above it: the left edge of the first column went to the column before it, which the
    /// canvas did not have, so a part whose unrotated ink starts in the canvas's first column or
    /// row lost the dots the turn reads there (a filled 20 by 2.1 mm rectangle at the left
    /// edge, turned 90 degrees at 203 dpi, printed 2,703 of its 2,720 dots). Now that the layer
    /// reaches past the canvas, that rounding would also skip a column or row of a part turned
    /// across the canvas's left or top edge.
    fn back(self, dx: i64, dy: i64) -> (i64, i64) {
        let Self { cos, sin, cx2, cy2 } = self;
        let vx2 = 2 * dx - cx2;
        let vy2 = 2 * dy - cy2;
        let sx2 = cx2
            + round_ratio(
                i128::from(cos) * i128::from(vx2) + i128::from(sin) * i128::from(vy2),
                i128::from(TRIG_SCALE),
            );
        let sy2 = cy2
            + round_ratio(
                -i128::from(sin) * i128::from(vx2) + i128::from(cos) * i128::from(vy2),
                i128::from(TRIG_SCALE),
            );
        ((sx2 + 1).div_euclid(2), (sy2 + 1).div_euclid(2))
    }
}
/// Turns a layer drawn at the element's unrotated placement, moved onto the layer by `turn`
/// ([`Turn::on_layer`]), onto the canvas. With an ink the layer is a black coverage mask that
/// takes the ink's grey; without one (pictures) it holds the picture's own greys. Black ink and
/// pictures keep the v4 darken-only merge, so v4 output is unchanged.
fn rotate_layer(canvas: &mut GrayRaster, layer: &GrayRaster, turn: &Turn, ink: Option<Ink>) {
    let (width, height) = (i64::from(layer.width), i64::from(layer.height));
    for dy in turn.min_y..=turn.max_y {
        for dx in turn.min_x..=turn.max_x {
            let (sx, sy) = turn.rotation.back(dx, dy);
            let (lx, ly) = (sx - turn.left, sy - turn.top);
            if lx >= 0 && ly >= 0 && lx < width && ly < height {
                let source = layer.pixels[(ly * width + lx) as usize];
                if source < 255 {
                    let target = dy as usize * canvas.width as usize + dx as usize;
                    canvas.pixels[target] = match ink {
                        Some(ink) if ink != Ink::BLACK => {
                            mix(canvas.pixels[target], ink.level, 255 - source)
                        }
                        _ => canvas.pixels[target].min(source),
                    };
                }
            }
        }
    }
}
fn integer_sqrt_ceil(value: u64) -> u64 {
    if value <= 1 {
        return value;
    }
    let mut low = 1u64;
    let mut high = value.min(u64::from(u32::MAX) + 1);
    while low < high {
        let middle = low + (high - low) / 2;
        if middle.saturating_mul(middle) >= value {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}
fn zone_clones(zones: &[crate::v5::document::Zone], candidate: &str, source: &str) -> bool {
    let mut next = zones
        .iter()
        .find(|z| z.id == candidate)
        .and_then(|z| z.clone_of.as_deref());
    for _ in 0..zones.len() {
        match next {
            Some(id) if id == source => return true,
            Some(id) => {
                next = zones
                    .iter()
                    .find(|z| z.id == id)
                    .and_then(|z| z.clone_of.as_deref())
            }
            None => return false,
        }
    }
    false
}
fn crop_source(
    source: &GrayRaster,
    b: crate::v5::document::Bounds,
    max_pixels: u64,
) -> Result<GrayRaster, RenderError> {
    let x = b.x.max(0).min(source.width as i64) as u32;
    let y = b.y.max(0).min(source.height as i64) as u32;
    let w = b.width.max(1).min(source.width.saturating_sub(x) as i64) as u32;
    let h = b.height.max(1).min(source.height.saturating_sub(y) as i64) as u32;
    let mut out = GrayRaster::try_new(w, h, 255, max_pixels).map_err(|_| RenderError::TooLarge)?;
    for yy in 0..h {
        let from = ((y + yy) * source.width + x) as usize;
        let to = (yy * w) as usize;
        out.pixels[to..to + w as usize].copy_from_slice(&source.pixels[from..from + w as usize])
    }
    Ok(out)
}
fn paste_fit(
    c: &mut GrayRaster,
    source: &GrayRaster,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    preserve: bool,
) {
    if !preserve {
        paste_scaled(c, source, x, y, w, h);
        return;
    }
    let scale_num = (w as i64 * source.height as i64).min(h as i64 * source.width as i64);
    let out_w = (source.width as i64 * scale_num / (source.width as i64 * source.height as i64))
        .max(1) as i32;
    let out_h = (source.height as i64 * scale_num / (source.width as i64 * source.height as i64))
        .max(1) as i32;
    paste_scaled(
        c,
        source,
        x + (w - out_w) / 2,
        y + (h - out_h) / 2,
        out_w,
        out_h,
    )
}
fn paste_scaled(c: &mut GrayRaster, source: &GrayRaster, x: i32, y: i32, w: i32, h: i32) {
    for yy in 0..h {
        for xx in 0..w {
            let sx = (xx as u64 * source.width as u64 / w as u64)
                .min(source.width.saturating_sub(1) as u64) as u32;
            let sy = (yy as u64 * source.height as u64 / h as u64)
                .min(source.height.saturating_sub(1) as u64) as u32;
            set(
                c,
                x + xx,
                y + yy,
                source.pixels[(sy * source.width + sx) as usize],
            )
        }
    }
}
fn set(c: &mut GrayRaster, x: i32, y: i32, v: u8) {
    if x >= 0 && y >= 0 && (x as u32) < c.width && (y as u32) < c.height {
        c.pixels[(y as u32 * c.width + x as u32) as usize] = v
    }
}
fn line(c: &mut GrayRaster, mut x0: i32, mut y0: i32, x1: i32, y1: i32, t: i32, ink: Ink) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        for yy in -(t / 2)..=(t / 2) {
            for xx in -(t / 2)..=(t / 2) {
                paint(c, x0 + xx, y0 + yy, ink, 255)
            }
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e = 2 * err;
        if e >= dy {
            err += dy;
            x0 += sx
        }
        if e <= dx {
            err += dx;
            y0 += sy
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn rect(c: &mut GrayRaster, x: i32, y: i32, w: i32, h: i32, fill: bool, t: i32, ink: Ink) {
    if fill {
        for yy in y..y + h {
            for xx in x..x + w {
                paint(c, xx, yy, ink, 255)
            }
        }
    } else {
        for i in 0..t {
            line(c, x, y + i, x + w - 1, y + i, 1, ink);
            line(c, x, y + h - 1 - i, x + w - 1, y + h - 1 - i, 1, ink);
            line(c, x + i, y, x + i, y + h - 1, 1, ink);
            line(c, x + w - 1 - i, y, x + w - 1 - i, y + h - 1, 1, ink)
        }
    }
}
/// The ellipse inscribed in the w by h box, read at dot centres in half dots from the box's
/// centre. Its outline is the band `t` dots wide about the (w - t) by (h - t) ellipse, which
/// runs half the outline's width inside the box: the dots whose centre is within t / 2 of it,
/// as an SVG stroke of that ellipse covers them and mb-studio's canvas draws it
/// (`insetOutline`). An outline that meets itself (2t >= min(w, h)) leaves no hole: every
/// point inside the centre line is within t / 2 of it, so the band covers the box's whole
/// ellipse and reaches past it where the stroke does. An outline as wide as the box's shorter
/// side or wider (t >= min(w, h)), which has no centre line, fills the shape.
#[allow(clippy::too_many_arguments)]
fn ellipse(c: &mut GrayRaster, x: i32, y: i32, w: i32, h: i32, fill: bool, t: i32, ink: Ink) {
    let rx = w as i64;
    let ry = h as i64;
    let cx = 2 * x as i64 + w as i64 - 1;
    let cy = 2 * y as i64 + h as i64 - 1;
    let t = i64::from(t.max(1));
    let band = (!fill && t < rx.min(ry)).then(|| OutlineBand::new(rx - t, ry - t, t));
    let meets = 2 * t >= rx.min(ry);
    let inner_x = rx - 2 * t;
    let inner_y = ry - 2 * t;
    for yy in y..y + h {
        for xx in x..x + w {
            let dx = 2 * xx as i64 - cx;
            let dy = 2 * yy as i64 - cy;
            let outer = dx * dx * ry * ry + dy * dy * rx * rx <= rx * rx * ry * ry;
            let inside = match &band {
                // The ring between the box's ellipse and the one inset by t is all in the band:
                // each of its points lies on the ellipse whose semi-axes are both s longer than
                // the centre line's, for some s of at most t / 2 dots either way, and so within
                // |s| of the centre line's point at the same parameter. When the outline meets
                // itself the ring is the box's whole ellipse. Only the dots outside the ring
                // are measured.
                Some(band) => {
                    (outer
                        && (meets
                            || dx * dx * inner_y * inner_y + dy * dy * inner_x * inner_x
                                >= inner_x * inner_x * inner_y * inner_y))
                        || band.contains(dx.abs(), dy.abs())
                }
                None => outer,
            };
            if inside {
                paint(c, xx, yy, ink, 255)
            }
        }
    }
}
/// The dots within a distance of an ellipse centred on the origin, all in whole half dots: an
/// outline's band about its centre line, beyond the ring `ellipse` paints. On the major axis it
/// decides in integers; elsewhere it reads only IEEE basic operations and square roots of
/// `f64`, in a fixed order, so every target paints the same dots.
struct OutlineBand {
    /// The semi-axes, the larger first, and the band's half width.
    major: i64,
    minor: i64,
    radius: i64,
    /// Whether the major axis is the box's vertical one.
    swapped: bool,
    /// The squared semi-axes of the ellipses outside and inside which no point is within
    /// `radius` of this one, so that only the points between them are measured.
    beyond: (f64, f64),
    within: Option<(f64, f64)>,
}
impl OutlineBand {
    /// The band `radius` wide either side of the ellipse with semi-axes `a` (across) and `b`
    /// (down), each above zero.
    fn new(a: i64, b: i64, radius: i64) -> Self {
        let (major, minor) = (a.max(b), a.min(b));
        let (long, short, half) = (major as f64, minor as f64, radius as f64);
        // The ellipse with both semi-axes s longer stands off this one by at least k s in
        // every direction (its support function, against this one's), where k, the least over
        // directions u of (a ux^2 + b uy^2) / sqrt(a^2 ux^2 + b^2 uy^2), is
        // 2 sqrt(a b) / (a + b); the one s shorter by at least k s - s^2 / (2 minor). A point
        // outside the first or inside the second, for an s that makes that more than
        // `radius`, is farther than `radius` from this ellipse. The margins cover rounding.
        let k = 2.0 * (long * short).sqrt() / (long + short);
        let longer = half / k * (1.0 + 1e-9) + 1e-6;
        let discriminant = k * k - 2.0 * half / short;
        let shorter = (discriminant > 0.0)
            .then(|| 2.0 * half / (k + discriminant.sqrt()) * (1.0 + 1e-9) + 1e-6)
            .filter(|&shorter| shorter < short);
        let squared = |s: f64| ((long + s) * (long + s), (short + s) * (short + s));
        Self {
            major,
            minor,
            radius,
            swapped: b > a,
            beyond: squared(longer),
            within: shorter.map(|shorter| squared(-shorter)),
        }
    }
    /// Whether the point (x, y), with x and y at least 0, is within the band, for a point
    /// outside the ring `ellipse` paints, between the box's ellipse and the one inset by
    /// `radius` (the box's whole ellipse when the outline meets itself). For a point inside
    /// that ring the answer does not matter.
    fn contains(&self, x: i64, y: i64) -> bool {
        let (y0, y1) = if self.swapped { (y, x) } else { (x, y) };
        let (e0, e1, r) = (self.major, self.minor, self.radius);
        let (f0, f1) = (y0 as f64, y1 as f64);
        // Against 1, the point's (y0 / p)^2 + (y1 / q)^2 for squared semi-axes p and q.
        let level = |(p, q): (f64, f64)| f0 * f0 * q + f1 * f1 * p - p * q;
        if level(self.beyond) > 0.0 || self.within.is_some_and(|within| level(within) < 0.0) {
            return false;
        }
        // On a circle the nearest point of the ellipse lies along the radius, and on the minor
        // axis it is that axis's end, so the band there is the ring, which holds every point
        // within `radius` of the ellipse, both edges included: nothing more prints.
        if e0 == e1 || y0 == 0 {
            return false;
        }
        if y1 == 0 {
            // Short of the centre of curvature of the major axis's end the nearest points are
            // off the axis, e1^2 (1 - y0^2 / (e0^2 - e1^2)) away squared, decided exactly so
            // that a dot exactly `radius` away prints; past it the nearest point is the end,
            // and the ring holds the band there.
            let squares = e0 * e0 - e1 * e1;
            return e0 * y0 < squares && e1 * e1 * (squares - y0 * y0) <= r * r * squares;
        }
        self.distance_squared(f0, f1) <= (r * r) as f64
    }
    /// The squared distance from (y0, y1), both above 0 with y0 along the major axis, to the
    /// ellipse: the robust method of D. Eberly, "Distance from a Point to an Ellipse, an
    /// Ellipsoid, or a Hyperellipsoid", with its root found by bisection.
    fn distance_squared(&self, y0: f64, y1: f64) -> f64 {
        let (e0, e1) = (self.major as f64, self.minor as f64);
        let (z0, z1) = (y0 / e0, y1 / e1);
        let g = z0 * z0 + z1 * z1 - 1.0;
        if g == 0.0 {
            return 0.0;
        }
        let r0 = (e0 / e1) * (e0 / e1);
        let s = Self::root(r0, z0, z1, g);
        let x0 = r0 * y0 / (s + r0);
        let x1 = y1 / (s + 1.0);
        (x0 - y0) * (x0 - y0) + (x1 - y1) * (x1 - y1)
    }
    /// The root of (r0 z0 / (s + r0))^2 + (z1 / (s + 1))^2 = 1 by bisection, which stops when
    /// the interval no longer narrows or after a fixed number of steps.
    fn root(r0: f64, z0: f64, z1: f64, g: f64) -> f64 {
        let n0 = r0 * z0;
        let mut s0 = z1 - 1.0;
        let mut s1 = if g < 0.0 {
            0.0
        } else {
            (n0 * n0 + z1 * z1).sqrt() - 1.0
        };
        let mut s = 0.0;
        for _ in 0..160 {
            s = (s0 + s1) / 2.0;
            if s == s0 || s == s1 {
                break;
            }
            let ratio0 = n0 / (s + r0);
            let ratio1 = z1 / (s + 1.0);
            let value = ratio0 * ratio0 + ratio1 * ratio1 - 1.0;
            if value > 0.0 {
                s0 = s;
            } else if value < 0.0 {
                s1 = s;
            } else {
                break;
            }
        }
        s
    }
}
#[allow(clippy::too_many_arguments)]
fn triangle(c: &mut GrayRaster, x: i32, y: i32, w: i32, h: i32, fill: bool, t: i32, ink: Ink) {
    let a = (x + w / 2, y);
    let b = (x, y + h - 1);
    let d = (x + w - 1, y + h - 1);
    if fill {
        for yy in y..y + h {
            let rel = yy - y;
            let half = (rel * w / 2) / h.max(1);
            for xx in a.0 - half..=a.0 + half {
                paint(c, xx, yy, ink, 255)
            }
        }
    } else {
        line(c, a.0, a.1, b.0, b.1, t, ink);
        line(c, b.0, b.1, d.0, d.1, t, ink);
        line(c, d.0, d.1, a.0, a.1, t, ink)
    }
}
#[derive(Clone, Copy)]
struct TextLayout {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    size: i32,
    horizontal: HorizontalAlign,
    vertical: VerticalAlign,
    overflow: TextOverflow,
    /// Extra advance after every glyph, in dots.
    spacing: i32,
    /// Baseline-to-baseline distance as thousandths of `size`. With one, lines are CSS line
    /// boxes, the glyphs centred on the font's ascent and descent; without (every v4 document),
    /// lines are stacked em boxes with the baseline at their bottom, as v4 always printed.
    line_height_permille: Option<i32>,
    ink: Ink,
    /// Slant the glyphs (a face that is already italic is never slanted again).
    italic: bool,
    underline: bool,
    /// The pixels of the canvas the text prints on, which no glyph may exceed
    /// ([`glyph_within_canvas`]): the canvas's also when a rotated text is drawn on a smaller
    /// layer before it is turned (story E3-21b).
    page_pixels: u64,
}
/// Synthetic italic shears glyphs by 12 degrees, as browsers do
/// ([`bitmap::SLANT_PERMILLE`]).
fn slant(italic: bool, baseline: i32, y: i32) -> i32 {
    if italic {
        (baseline - y) * bitmap::SLANT_PERMILLE / 1000
    } else {
        0
    }
}
impl TextLayout {
    /// Baseline-to-baseline distance in dots for the current size.
    fn pitch(&self) -> i32 {
        match self.line_height_permille {
            Some(permille) => (self.size * permille / 1000).max(1),
            None => self.size.max(1),
        }
    }
    /// The box as the shared text rules read it (story E4-11).
    fn settings(&self) -> bitmap::Settings {
        bitmap::Settings {
            width: i64::from(self.w),
            height: i64::from(self.h),
            overflow: match self.overflow {
                TextOverflow::NoWrap => bitmap::Overflow::NoWrap,
                TextOverflow::WordWrap => bitmap::Overflow::WordWrap,
                TextOverflow::Clip => bitmap::Overflow::Clip,
                TextOverflow::ShrinkToFit => bitmap::Overflow::ShrinkToFit,
                TextOverflow::AutoHeight => bitmap::Overflow::AutoHeight,
            },
            line_height: self.line_height_permille.map(i64::from),
        }
    }
}
fn horizontal(align: HorizontalAlign) -> bitmap::Align {
    match align {
        HorizontalAlign::Left => bitmap::Align::Start,
        HorizontalAlign::Center => bitmap::Align::Middle,
        HorizontalAlign::Right => bitmap::Align::End,
    }
}
fn vertical(align: VerticalAlign) -> bitmap::Align {
    match align {
        VerticalAlign::Top => bitmap::Align::Start,
        VerticalAlign::Middle => bitmap::Align::Middle,
        VerticalAlign::Bottom => bitmap::Align::End,
    }
}
/// A count of lines or characters as a length.
fn count(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}
/// A length of the shared text rules, which count in `i64`, as the renderer's `i32`: the same
/// within an `i32`, and the nearest `i32` past it.
fn within_i32(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}
/// Paints the dot at `x`, `y` of the shared text rules, whose lengths are `i64`.
fn paint_dot(c: &mut GrayRaster, x: i64, y: i64, ink: Ink) {
    if let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) {
        paint(c, x, y, ink, 255)
    }
}
/// WOFF and WOFF2 are containers around an sfnt font; shaping and rasterising read the sfnt itself,
/// so a web face is unwrapped here rather than rejected as unparseable.
fn sfnt_bytes(bytes: Vec<u8>, limits: &ProcessingLimits) -> Result<Vec<u8>, RenderError> {
    let cannot_decode = match bytes.first_chunk::<4>() {
        Some(b"wOFF") => "cannot decode WOFF face",
        Some(b"wOF2") => "cannot decode WOFF2 face",
        _ => return Ok(bytes),
    };
    let unreadable = || RenderError::Font(cannot_decode.into());
    let too_large = || RenderError::Font("decoded face is too large".into());
    // wuff sizes its buffers by the file's own headers, so a small file that claims gigabytes is
    // refused by those headers before it is decompressed.
    let declared = crate::woff::declared_sfnt_size(&bytes).ok_or_else(unreadable)?;
    if declared > limits.max_decoded_resource_bytes as u64 {
        return Err(too_large());
    }
    let unwrapped = if bytes.starts_with(b"wOFF") {
        wuff::decompress_woff1(&bytes)
    } else {
        wuff::decompress_woff2(&bytes)
    }
    .map_err(|_| unreadable())?;
    // A compressed face must not expand past the budget a decoded resource is allowed.
    if unwrapped.len() > limits.max_decoded_resource_bytes {
        return Err(too_large());
    }
    Ok(unwrapped)
}

fn text_embedded(
    c: &mut GrayRaster,
    mut layout: TextLayout,
    s: &str,
    bytes: &[u8],
) -> Result<(), RenderError> {
    let face = rustybuzz::Face::from_slice(bytes, 0)
        .ok_or_else(|| RenderError::Font("cannot parse OpenType face".into()))?;
    let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
        .map_err(|e| RenderError::Font(e.to_string()))?;
    layout.italic = layout.italic && !face.is_italic();
    if matches!(layout.overflow, TextOverflow::ShrinkToFit) {
        // The loop below steps every size above the box's height down one dot at a time, so start
        // it at that height: the same size, without shaping the text once per dot of a text far
        // larger than its box.
        layout.size = layout.size.min(layout.h.max(1));
        while layout.size > 1
            && (embedded_advance(&face, s, layout.size, layout.spacing) > layout.w
                || layout.size > layout.h)
        {
            layout.size -= 1;
        }
    }
    let mut lines = if matches!(
        layout.overflow,
        TextOverflow::WordWrap | TextOverflow::AutoHeight
    ) {
        embedded_wrap(&face, s, layout.size, layout.w, layout.spacing)
    } else {
        vec![s.to_owned()]
    };
    let pitch = layout.pitch();
    // Where the first baseline sits below the top of its line.
    let baseline = match layout.line_height_permille {
        None => layout.size,
        Some(_) => {
            // CSS centres the font's ascent plus descent in the line box (half-leading).
            let units = i64::from(face.units_per_em().max(1));
            let size = i64::from(layout.size);
            let ascent = (i64::from(face.ascender()) * size / units) as i32;
            let descent = (-i64::from(face.descender()) * size / units) as i32;
            (pitch - ascent - descent) / 2 + ascent
        }
    };
    if !matches!(layout.overflow, TextOverflow::AutoHeight) {
        lines.truncate(bitmap::lines_with_baseline_inside(
            i64::from(layout.h),
            i64::from(baseline),
            i64::from(pitch),
        ));
    }
    let total_height = lines.len() as i32 * pitch;
    let top = match layout.vertical {
        VerticalAlign::Top => layout.y,
        VerticalAlign::Middle => layout.y + (layout.h - total_height) / 2,
        VerticalAlign::Bottom => layout.y + layout.h - total_height,
    };
    for (line_index, line) in lines.iter().enumerate() {
        draw_embedded_line(
            c,
            layout,
            &face,
            &font,
            line,
            top + line_index as i32 * pitch + baseline,
        )?;
    }
    Ok(())
}
/// [`RenderError::TooLarge`] for a glyph of `width` by `height` dots, more pixels than the
/// canvas holds. A glyph is drawn dot by dot, and an embedded face's glyph is first rasterised
/// whole by fontdue, so a glyph many times the size of the page, which a text size within the v6
/// schema can ask for, would take many times the memory or the time the page is bounded by and
/// stop the engine (story E3-04 review). A glyph within the page's pixels is drawn as before,
/// clipped to its box.
/// `page_pixels` counts the canvas's pixels ([`TextLayout::page_pixels`]).
fn glyph_within_canvas(page_pixels: u64, width: u64, height: u64) -> Result<(), RenderError> {
    if width.saturating_mul(height) > page_pixels {
        return Err(RenderError::TooLarge);
    }
    Ok(())
}
/// The metrics and coverage of glyph `glyph` of an embedded face at `size` dots, after
/// [`glyph_within_canvas`].
fn glyph_coverage(
    page_pixels: u64,
    font: &fontdue::Font,
    glyph: u16,
    size: i32,
) -> Result<(fontdue::Metrics, Vec<u8>), RenderError> {
    let metrics = font.metrics_indexed(glyph, size as f32);
    glyph_within_canvas(page_pixels, metrics.width as u64, metrics.height as u64)?;
    Ok(font.rasterize_indexed(glyph, size as f32))
}
/// The advance of `text` in an embedded face at `size` dots, with `spacing` dots after each glyph.
/// The text layout's tests compare shrink-to-fit with v5's through it (story E4-10).
pub(crate) fn embedded_advance(
    face: &rustybuzz::Face<'_>,
    text: &str,
    size: i32,
    spacing: i32,
) -> i32 {
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    let shaped = rustybuzz::shape(face, &[], buffer);
    let advance: i64 = shaped
        .glyph_positions()
        .iter()
        .map(|position| i64::from(position.x_advance))
        .sum();
    // Letter spacing follows every glyph, the last included, as CSS lays it out.
    round_ratio(
        i128::from(advance) * i128::from(size),
        i128::from(face.units_per_em()),
    ) as i32
        + spacing * shaped.len() as i32
}
fn embedded_wrap(
    face: &rustybuzz::Face<'_>,
    text: &str,
    size: i32,
    width: i32,
    spacing: i32,
) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if embedded_advance(face, &candidate, size, spacing) <= width {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for character in word.chars() {
                let candidate = format!("{line}{character}");
                if !line.is_empty() && embedded_advance(face, &candidate, size, spacing) > width {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(character);
            }
        }
        lines.push(std::mem::take(&mut line));
    }
    if lines.is_empty() {
        vec![String::new()]
    } else {
        lines
    }
}
fn draw_embedded_line(
    canvas: &mut GrayRaster,
    layout: TextLayout,
    face: &rustybuzz::Face<'_>,
    font: &fontdue::Font,
    text: &str,
    baseline: i32,
) -> Result<(), RenderError> {
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    let shaped = rustybuzz::shape(face, &[], buffer);
    let advance = embedded_advance(face, text, layout.size, layout.spacing);
    let mut pen_units = 0i64;
    let mut pen_spacing = 0i32;
    let origin = match layout.horizontal {
        HorizontalAlign::Left => layout.x,
        HorizontalAlign::Center => layout.x + (layout.w - advance) / 2,
        HorizontalAlign::Right => layout.x + layout.w - advance,
    };
    for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let scale = |units: i64| {
            round_ratio(
                i128::from(units) * i128::from(layout.size),
                i128::from(face.units_per_em()),
            ) as i32
        };
        let (metrics, bitmap) =
            glyph_coverage(layout.page_pixels, font, info.glyph_id as u16, layout.size)?;
        let gx =
            origin + pen_spacing + scale(pen_units + i64::from(position.x_offset)) + metrics.xmin;
        let gy =
            baseline - scale(i64::from(position.y_offset)) - metrics.height as i32 - metrics.ymin;
        for yy in 0..metrics.height {
            for xx in 0..metrics.width {
                let py = gy + yy as i32;
                let px = gx + xx as i32 + slant(layout.italic, baseline, py);
                if px >= layout.x
                    && px < layout.x + layout.w
                    && py >= layout.y
                    && (matches!(layout.overflow, TextOverflow::AutoHeight)
                        || py < layout.y + layout.h)
                {
                    let alpha = bitmap[yy * metrics.width + xx];
                    if alpha > 0 {
                        paint(canvas, px, py, layout.ink, alpha)
                    }
                }
            }
        }
        pen_units += i64::from(position.x_advance);
        pen_spacing += layout.spacing;
    }
    if layout.underline {
        // The font's own underline (`post` table): top edge below the baseline, and thickness.
        let units = i64::from(face.units_per_em().max(1));
        let (position, thickness) = face
            .underline_metrics()
            .map_or((-units / 10, units / 20), |m| {
                (i64::from(m.position), i64::from(m.thickness))
            });
        let scale = |value: i64| {
            round_ratio(
                i128::from(value) * i128::from(layout.size),
                i128::from(units),
            ) as i32
        };
        let top = baseline - scale(position);
        underline_rule(
            canvas,
            layout,
            origin,
            advance,
            top,
            scale(thickness).max(1),
        );
    }
    Ok(())
}
/// Paints an underline of `thickness` rows from `top`, clipped to the text box like the glyphs.
/// Only the rows and columns inside the box and the canvas are visited, so a rule many times the
/// page's size costs no more than the page.
fn underline_rule(
    c: &mut GrayRaster,
    layout: TextLayout,
    x: i32,
    width: i32,
    top: i32,
    thickness: i32,
) {
    let left = i64::from(x).max(i64::from(layout.x)).max(0);
    let right = (i64::from(x) + i64::from(width))
        .min(i64::from(layout.x) + i64::from(layout.w))
        .min(i64::from(c.width));
    let first = i64::from(top).max(i64::from(layout.y)).max(0);
    let mut end = (i64::from(top) + i64::from(thickness)).min(i64::from(c.height));
    if !matches!(layout.overflow, TextOverflow::AutoHeight) {
        end = end.min(i64::from(layout.y) + i64::from(layout.h));
    }
    for py in first..end {
        for px in left..right {
            paint(c, px as i32, py as i32, layout.ink, 255)
        }
    }
}
/// Text without runs in the bitmap face, laid out by the rules the text layout shares
/// (story E4-11, [`bitmap::plain`]).
fn text(c: &mut GrayRaster, layout: TextLayout, s: &str) -> Result<(), RenderError> {
    let TextLayout {
        size,
        spacing,
        ink,
        italic,
        underline,
        page_pixels,
        ..
    } = layout;
    let laid = bitmap::plain(s, i64::from(size), i64::from(spacing), layout.settings());
    let (x, y, w, h) = (
        i64::from(layout.x),
        i64::from(layout.y),
        i64::from(layout.w),
        i64::from(layout.h),
    );
    let bottom = layout.settings().overflow.clips().then_some(y + h);
    let total = count(laid.kept).saturating_mul(laid.pitch);
    // The glyph cell sits in the middle of its line box.
    let mut top =
        y + bitmap::offset(vertical(layout.vertical), h - total) + (laid.pitch - laid.glyph) / 2;
    let slant = if italic {
        i64::from(bitmap::SLANT_PERMILLE)
    } else {
        0
    };
    for line in &laid.lines[..laid.kept] {
        let line_width = count(line.len()).saturating_mul(laid.cell);
        let line_start = x + bitmap::offset(horizontal(layout.horizontal), w - line_width);
        let mut left = line_start;
        for &(_, character) in line {
            if let Some(rows) = bitmap::glyph(character) {
                if rows.iter().any(|bits| *bits != 0) {
                    let side = u64::try_from(laid.glyph).unwrap_or(0);
                    glyph_within_canvas(page_pixels, side, side)?;
                }
                bitmap::glyph_dots(&rows, left, top, laid.scale, slant, |px, py| {
                    if px >= x && px < x + w && py >= y && bottom.is_none_or(|bottom| py < bottom) {
                        paint_dot(c, px, py, ink)
                    }
                });
            }
            left += laid.cell;
        }
        if underline {
            // The 8x8 cell has no descender: its bottom is the baseline.
            underline_rule(
                c,
                layout,
                within_i32(line_start),
                within_i32(line_width),
                within_i32(top + laid.glyph),
                within_i32(laid.scale),
            );
        }
        top += laid.pitch;
    }
    Ok(())
}
struct BarcodeLayout {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    symbology: BarcodeSymbology,
    human_readable: bool,
    ink: Ink,
    /// [`TextLayout::page_pixels`], for the human-readable text.
    page_pixels: u64,
}
fn barcode(c: &mut GrayRaster, layout: BarcodeLayout, data: &str) -> Result<(), RenderError> {
    let BarcodeLayout {
        x,
        y,
        w,
        h,
        symbology: s,
        human_readable,
        ink,
        page_pixels,
    } = layout;
    // The encoders the scene shares (story E4-08).
    let symbology = match s {
        BarcodeSymbology::Code39 => barcode_codes::Symbology::Code39,
        BarcodeSymbology::Ean13 => barcode_codes::Symbology::Ean13,
        BarcodeSymbology::UpcA => barcode_codes::Symbology::UpcA,
        BarcodeSymbology::Code128 => barcode_codes::Symbology::Code128,
    };
    let bits =
        barcode_codes::modules(symbology, data).map_err(|error| RenderError::Barcode(error.0))?;
    let module = (w / bits.len() as i32).max(1);
    let total = module * bits.len() as i32;
    let start = x + (w - total) / 2;
    let bar_height = if human_readable { (h - 10).max(1) } else { h };
    for (i, b) in bits.into_iter().enumerate() {
        if b {
            rect(
                c,
                start + i as i32 * module,
                y,
                module,
                bar_height,
                true,
                1,
                ink,
            )
        }
    }
    if human_readable {
        text(
            c,
            TextLayout {
                x,
                y: y + bar_height,
                w,
                h: h - bar_height,
                size: 8,
                horizontal: HorizontalAlign::Center,
                vertical: VerticalAlign::Bottom,
                overflow: TextOverflow::ShrinkToFit,
                spacing: 0,
                line_height_permille: None,
                ink,
                italic: false,
                underline: false,
                page_pixels,
            },
            data,
        )?
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn qr(
    c: &mut GrayRaster,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    data: &str,
    level: crate::v5::document::QrCorrection,
    quiet_zone: u8,
    ink: Ink,
) -> Result<(), RenderError> {
    let ec = match level {
        crate::v5::document::QrCorrection::L => EcLevel::L,
        crate::v5::document::QrCorrection::M => EcLevel::M,
        crate::v5::document::QrCorrection::Q => EcLevel::Q,
        crate::v5::document::QrCorrection::H => EcLevel::H,
    };
    let q =
        QrCode::with_error_correction_level(data.as_bytes(), ec).map_err(|_| RenderError::Qr)?;
    let n = q.width() as i32;
    let margin = i32::from(quiet_zone.min(16));
    let total = n + 2 * margin;
    let scale = (w.min(h) / total).max(1);
    let ox = x + (w - total * scale) / 2 + margin * scale;
    let oy = y + (h - total * scale) / 2 + margin * scale;
    for yy in 0..n {
        for xx in 0..n {
            if q[(xx as usize, yy as usize)] == qrcode::Color::Dark {
                rect(
                    c,
                    ox + xx * scale,
                    oy + yy * scale,
                    scale,
                    scale,
                    true,
                    1,
                    ink,
                )
            }
        }
    }
    Ok(())
}
