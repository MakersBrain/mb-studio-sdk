// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-05: the version-neutral imports, `import::pdf` and
//! `import::laposte`, on PDFs this test writes, so that the crate's archive
//! runs it without the workspace's fixtures.
//!
//! - `v5::pdf_import` and `v5::laposte` give what the neutral functions give;
//!   their own tests (`v5_pdf_import`, `v5_laposte`) hold them to what they
//!   gave before the lift.
//! - `pdf::import` and `laposte::import` return v6 content whose PNGs decode
//!   to the grey pixels of `pdf::normalize` and `laposte::extract`.
//! - Each limit refuses a PDF with its typed error, and a page the options
//!   list that is 0, listed twice or past the last page names its index.
//! - Only the pages asked for are rendered.
use mb_studio_render::import::{
    GrayRaster, ImportError, ImportedResource, grey_png,
    laposte::{self, ExtractError},
    pdf::{self, Limits, PdfImportError},
};
use mb_studio_render::store::sha256_hex;
use mb_studio_render::v5::{laposte as v5_laposte, limits::ProcessingLimits, pdf_import};
use serde_json::json;

/// A PDF of a page a `(width, height, content)` triple, in points, with the
/// content stream as given.
fn pdf(pages: &[(f64, f64, &str)]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        String::new(),
    ];
    let mut kids = Vec::new();
    for (width, height, content) in pages {
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
        let stream = objects.len();
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents {stream} 0 R >>"
        ));
        kids.push(format!("{} 0 R", objects.len()));
    }
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        kids.len()
    );
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer << /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

const A4: (f64, f64) = (595.28, 841.89);

/// An A4 page with a black box in the first and the last slot of the L24A
/// sheet, and a grey one in the fifth.
fn l24a_page() -> (f64, f64, &'static str) {
    // L24A: three columns of 66 mm from 7.2 mm, eight rows of 33.9 mm from
    // 13.1 mm; PDF y runs up from the bottom.
    (
        A4.0,
        A4.1,
        "0 g 30 780 60 20 re f 0.5 g 230 690 60 20 re f 0 g 430 60 60 20 re f",
    )
}

/// The grey pixels of a PNG `grey_png` writes, with its width and height.
fn decoded(png: &[u8]) -> GrayRaster {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let (width, height) = (reader.info().width, reader.info().height);
    assert_eq!(
        (reader.info().color_type, reader.info().bit_depth),
        (png::ColorType::Grayscale, png::BitDepth::Eight)
    );
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    pixels.truncate(frame.buffer_size());
    GrayRaster {
        width,
        height,
        pixels,
    }
}

fn check_resource(image: &ImportedResource) {
    assert_eq!(
        serde_json::to_value(&image.resource).unwrap(),
        json!({
            "byteLength": image.bytes.len(),
            "mediaType": "image/png",
            "sha256": sha256_hex(&image.bytes),
        })
    );
}

#[test]
fn the_v5_functions_give_what_the_neutral_ones_give() {
    let bytes = pdf(&[l24a_page(), (120.0, 80.0, "0 g 10 10 50 30 re f")]);
    let limits = ProcessingLimits::default();
    assert_eq!(pdf_import::import_limits(&limits), Limits::default());
    let fields = |pages: Vec<laposte::NormalizedPage>| {
        pages
            .into_iter()
            .map(|page| (page.page, page.width_um, page.height_um, page.raster))
            .collect::<Vec<_>>()
    };
    for first_page_only in [false, true] {
        let neutral = pdf::normalize(bytes.clone(), 100, first_page_only, &Limits::default());
        let v5 = pdf_import::normalize_with_limits(bytes.clone(), 100, first_page_only, &limits);
        let neutral = fields(neutral.unwrap());
        assert_eq!(neutral, fields(v5.unwrap()));
        assert_eq!(neutral.len(), if first_page_only { 1 } else { 2 });
    }
    let pages = pdf::normalize(bytes, 100, true, &Limits::default()).unwrap();
    assert_eq!(
        laposte::extract(&pages, "L24A"),
        v5_laposte::extract(&pages, "L24A")
    );
    // The errors keep their texts.
    for (error, text) in [
        (
            PdfImportError::Encrypted,
            "encrypted/password-protected PDFs are unsupported",
        ),
        (PdfImportError::Invalid, "PDF is malformed or unsupported"),
        (PdfImportError::Empty, "PDF contains no pages"),
        (PdfImportError::TooLarge, "PDF exceeds normalization limits"),
    ] {
        assert_eq!(error.to_string(), text);
    }
    for (error, text) in [
        (
            ExtractError::Format("X".into()),
            "unknown La Poste format: X",
        ),
        (
            ExtractError::NotA4 {
                page: 2,
                width_um: 1,
                height_um: 3,
            },
            "page 2 is not A4: 1x3 um",
        ),
        (
            ExtractError::PageNumber,
            "source page provenance must be one-based",
        ),
        (ExtractError::Raster, "normalized page raster is invalid"),
        (ExtractError::Empty, "no occupied stamps found"),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_grey_png_decodes_to_its_pixels_at_its_dpi() {
    let raster = GrayRaster {
        width: 3,
        height: 2,
        pixels: vec![0, 128, 255, 7, 77, 250],
    };
    let png = grey_png(&raster, 203).unwrap();
    assert_eq!(decoded(&png), raster);
    let reader = png::Decoder::new(std::io::Cursor::new(&png))
        .read_info()
        .unwrap();
    let density = reader.info().pixel_dims.unwrap();
    assert_eq!((density.xppu, density.yppu), (7992, 7992));
    assert!(matches!(density.unit, png::Unit::Meter));
    assert_eq!(
        png,
        grey_png(&raster, 203).unwrap(),
        "the same bytes each time"
    );
}

#[test]
fn the_pdf_import_gives_its_pages_as_images_of_their_pixels() {
    let bytes = pdf(&[
        (120.0, 80.0, "0 g 10 10 50 30 re f"),
        (72.0, 144.0, "0.5 g 0 0 36 72 re f"),
        (120.0, 80.0, "0 g 10 10 50 30 re f"),
    ]);
    let pages = pdf::normalize(bytes.clone(), 150, false, &Limits::default()).unwrap();
    let content = pdf::import(bytes.clone(), 150, None, &Limits::default()).unwrap();
    assert_eq!(content.pages.len(), 3);
    // The first and the third page are the same pixels: one resource.
    assert_eq!(content.resources.len(), 2);
    for (page, normalized) in content.pages.iter().zip(&pages) {
        assert_eq!(page.source_page, normalized.page);
        let element = serde_json::to_value(&page.elements).unwrap();
        let resource = element[0]["resource"].as_str().unwrap().to_owned();
        assert_eq!(
            element,
            json!([{
                "type": "image",
                "id": format!("pdf-page-{}", normalized.page),
                "resource": resource,
                "fit": "stretch",
                "locked": false,
                "opacity": 1000,
                "visible": true,
                "transform": {
                    "x": 0,
                    "y": 0,
                    "width": normalized.width_um,
                    "height": normalized.height_um,
                    "rotation": 0,
                },
            }])
        );
        assert_eq!(
            serde_json::to_value(page.size).unwrap(),
            json!({ "width": normalized.width_um, "height": normalized.height_um })
        );
        let image = content
            .resources
            .iter()
            .find(|image| image.resource.sha256.as_str() == resource)
            .unwrap();
        check_resource(image);
        assert_eq!(decoded(&image.bytes), normalized.raster);
    }
    // The pages asked for, in their order.
    let picked = pdf::import(bytes, 150, Some(&[2, 1]), &Limits::default()).unwrap();
    assert_eq!(
        picked
            .pages
            .iter()
            .map(|page| page.source_page)
            .collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(picked.pages[0], content.pages[1]);
}

#[test]
fn the_laposte_import_gives_the_stamps_extract_cuts_as_pngs() {
    let bytes = pdf(&[l24a_page(), (A4.0, A4.1, ""), l24a_page()]);
    let pages = pdf::normalize(bytes.clone(), 120, false, &Limits::default()).unwrap();
    let cut = laposte::extract(&pages, "L24A").unwrap();
    let stamps = laposte::import(bytes.clone(), "l24a", 120, None, &Limits::default()).unwrap();
    assert_eq!(
        stamps
            .iter()
            .map(|stamp| (stamp.source_page, stamp.slot))
            .collect::<Vec<_>>(),
        [(1, 1), (1, 5), (1, 24), (3, 1), (3, 5), (3, 24)]
    );
    assert_eq!(stamps.len(), cut.len());
    for (stamp, cut) in stamps.iter().zip(&cut) {
        assert_eq!((stamp.source_page, stamp.slot), (cut.page, cut.slot));
        assert_eq!(
            serde_json::to_value(stamp.size).unwrap(),
            json!({ "width": 63_500, "height": 33_900 })
        );
        check_resource(&stamp.image);
        assert_eq!(decoded(&stamp.image.bytes), cut.raster);
    }
    // The pages asked for, in their order; the format first.
    let picked =
        laposte::import(bytes.clone(), "L24A", 120, Some(&[3]), &Limits::default()).unwrap();
    assert_eq!(picked, stamps[3..]);
    assert_eq!(
        laposte::import(bytes.clone(), "L24A", 120, Some(&[2]), &Limits::default()),
        Err(ImportError::LaPoste(ExtractError::Empty))
    );
    assert_eq!(
        laposte::import(b"not a PDF".to_vec(), "L99", 120, None, &Limits::default()),
        Err(ImportError::LaPoste(ExtractError::Format("L99".into())))
    );
    let small = pdf(&[(100.0, 100.0, "")]);
    assert_eq!(
        laposte::import(small, "L24A", 120, None, &Limits::default()),
        Err(ImportError::LaPoste(ExtractError::NotA4 {
            page: 1,
            width_um: 35_278,
            height_um: 35_278,
        }))
    );
}

/// Only the pages asked for are rendered: a page outside them that is not
/// A4 does not refuse a La Poste import, nor a page over the pixel limits a
/// PDF import, which they would if every page were rendered and the stamps
/// or pages then filtered.
#[test]
fn a_page_outside_the_selection_is_not_rendered() {
    let bytes = pdf(&[l24a_page(), (100.0, 100.0, "")]);
    let stamps = laposte::import(bytes.clone(), "L24A", 120, Some(&[1]), &Limits::default());
    assert_eq!(
        stamps
            .unwrap()
            .iter()
            .map(|stamp| (stamp.source_page, stamp.slot))
            .collect::<Vec<_>>(),
        [(1, 1), (1, 5), (1, 24)]
    );
    assert_eq!(
        laposte::import(bytes, "L24A", 120, None, &Limits::default()),
        Err(ImportError::LaPoste(ExtractError::NotA4 {
            page: 2,
            width_um: 35_278,
            height_um: 35_278,
        }))
    );
    // A second page of 2,000 by 2,000 points is 4 million pixels at 72 dpi.
    let bytes = pdf(&[(100.0, 100.0, ""), (2_000.0, 2_000.0, "")]);
    let limits = Limits {
        max_page_pixels: 1_000_000,
        ..Limits::default()
    };
    let content = pdf::import(bytes.clone(), 72, Some(&[1]), &limits).unwrap();
    assert_eq!(content.pages.len(), 1);
    assert_eq!(
        pdf::import(bytes, 72, None, &limits).map(drop),
        Err(ImportError::Pdf(PdfImportError::TooLarge))
    );
}

#[test]
fn a_listed_page_that_is_not_one_of_the_pdf_names_its_index() {
    let bytes = pdf(&[(100.0, 100.0, ""), (100.0, 100.0, "")]);
    for (pages, item) in [
        (&[0][..], 0),
        (&[1, 2, 1][..], 2),
        (&[3][..], 0),
        (&[2, u32::MAX][..], 1),
    ] {
        assert_eq!(
            pdf::import(bytes.clone(), 72, Some(pages), &Limits::default()),
            Err(ImportError::Page { item }),
            "{pages:?}"
        );
        assert_eq!(
            laposte::import(bytes.clone(), "L24A", 72, Some(pages), &Limits::default()),
            Err(ImportError::Page { item }),
            "{pages:?}"
        );
    }
}

#[test]
fn each_limit_refuses_with_a_typed_error() {
    let two = pdf(&[(100.0, 100.0, ""), (100.0, 100.0, "")]);
    let too_large = Err(ImportError::Pdf(PdfImportError::TooLarge));
    let import = |bytes: &[u8], dpi: u16, limits: Limits| {
        pdf::import(bytes.to_vec(), dpi, None, &limits).map(drop)
    };
    // 100 points at 72 dpi: 100 x 100 pixels a page.
    assert_eq!(import(&two, 72, Limits::default()), Ok(()));
    for limits in [
        Limits {
            max_bytes: 0,
            ..Limits::default()
        },
        Limits {
            max_pages: 0,
            ..Limits::default()
        },
        Limits {
            max_page_pixels: 0,
            ..Limits::default()
        },
        Limits {
            max_total_pixels: 0,
            ..Limits::default()
        },
        Limits {
            max_grey_bytes: 0,
            ..Limits::default()
        },
        Limits {
            max_bytes: two.len() - 1,
            ..Limits::default()
        },
        Limits {
            max_pages: 1,
            ..Limits::default()
        },
        Limits {
            max_page_pixels: 9_999,
            ..Limits::default()
        },
        Limits {
            max_total_pixels: 19_999,
            ..Limits::default()
        },
        Limits {
            max_grey_bytes: 19_999,
            ..Limits::default()
        },
    ] {
        assert_eq!(import(&two, 72, limits), too_large, "{limits:?}");
    }
    assert_eq!(import(&two, 0, Limits::default()), too_large);
    // A page under a pixel (10 points at 1 dpi), and one over 65,535 pixels
    // a side.
    assert_eq!(
        import(&pdf(&[(10.0, 10.0, "")]), 1, Limits::default()),
        too_large
    );
    assert_eq!(
        import(&pdf(&[(70_000.0, 1.0, "")]), 72, Limits::default()),
        too_large
    );
    // A page over 100 m: 300,000 points at 1 dpi is 4,167 pixels wide.
    assert_eq!(
        import(
            &pdf(&[(100.0, 100.0, ""), (300_000.0, 72.0, "")]),
            1,
            Limits::default()
        ),
        Err(ImportError::PageSize {
            page: 2,
            too_large: true
        })
    );
    // The PDF's own faults.
    assert_eq!(
        import(b"%PDF-1.7 /Encrypt", 72, Limits::default()),
        Err(ImportError::Pdf(PdfImportError::Encrypted))
    );
    assert_eq!(
        import(b"not a PDF", 72, Limits::default()),
        Err(ImportError::Pdf(PdfImportError::Invalid))
    );
}
