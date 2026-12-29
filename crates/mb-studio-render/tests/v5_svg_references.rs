// SPDX-License-Identifier: AGPL-3.0-or-later
//! A placed SVG reads no file. An `<image>` or `<feImage>` whose reference is
//! a path, however it is written, draws nothing: the v5 page is the page of
//! the SVG without it. A data URL is still read. usvg's default options would
//! read the path from the file system of a native build.
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use image::ImageEncoder;
use mb_studio_render::store::sha256_hex;
use mb_studio_render::v5::{
    document::{Document, Resource},
    limits::ProcessingLimits,
    raster::GrayRaster,
    render::{self, RenderOptions},
    resources,
};

/// The largest allocation the allocator of these tests grants. Drawing an SVG
/// of a few pixels needs far less; reading a device that never ends asks for
/// more and more.
const MAX_ALLOCATION: usize = 16 << 20;

/// Whether an allocation over [`MAX_ALLOCATION`] was asked for, and refused.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// The system's allocator, which refuses an allocation over
/// [`MAX_ALLOCATION`]. Where a file is read, `std::fs::read` returns the
/// refusal as an error rather than aborting the tests.
struct Capped;

// SAFETY: every call goes to the system's allocator unchanged, or returns null,
// which `GlobalAlloc` allows for a refused allocation.
unsafe impl GlobalAlloc for Capped {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refuse(layout.size()) {
            return std::ptr::null_mut();
        }
        // SAFETY: the caller's guarantees for `layout` are passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refuse(layout.size()) {
            return std::ptr::null_mut();
        }
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from the system's allocator with `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if refuse(new_size) {
            return std::ptr::null_mut();
        }
        // SAFETY: `ptr` came from the system's allocator with `layout`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

fn refuse(size: usize) -> bool {
    let refused = size > MAX_ALLOCATION;
    if refused {
        REFUSED.store(true, Ordering::SeqCst);
    }
    refused
}

#[global_allocator]
static ALLOCATOR: Capped = Capped;

/// A folder of the system's temporary folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("mb-studio-render-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A black PNG of 8 by 8 pixels.
fn black_png() -> Vec<u8> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[0; 64], 8, 8, image::ExtendedColorType::L8)
        .unwrap();
    png
}

/// An SVG of 8 by 4 pixels: a black mark on its left quarter, then `content`.
fn svg(content: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="8" height="4"><rect width="2" height="4"/>{content}</svg>"#
    )
}

/// The SVG drawn as v5 draws a resource, at its own size.
fn raster(svg: &str) -> GrayRaster {
    let resource = Resource {
        id: "svg".into(),
        media_type: "image/svg+xml".into(),
        sha256: sha256_hex(svg.as_bytes()),
        data_base64: STANDARD.encode(svg),
        stored: None,
    };
    resources::normalize(&resource, 1_000_000).unwrap()
}

/// A v5 page of 100 by 100 dots, before its dithering, with the SVG placed in
/// a box of 80 by 40 dots: ten dots to each of its pixels.
fn page(svg: &str) -> GrayRaster {
    let document = serde_json::json!({
        "version": 4,
        "name": "svg references",
        "media": {
            "width": 10000,
            "height": 10000,
            "unit": "micrometre",
            "dpi": 254,
            "orientation": "portrait",
            "printableBounds": {"x": 0, "y": 0, "width": 10000, "height": 10000},
            "shape": "rectangle"
        },
        "coordinateSystem": {
            "unit": "micrometre",
            "origin": "top-left",
            "rounding": "half-away-from-zero"
        },
        "elements": [{
            "type": "svg",
            "id": "drawing",
            "transform": {"x": 1000, "y": 1000, "width": 8000, "height": 4000},
            "zOrder": 0,
            "resource": "svg"
        }],
        "resources": [{
            "id": "svg",
            "mediaType": "image/svg+xml",
            "sha256": sha256_hex(svg.as_bytes()),
            "dataBase64": STANDARD.encode(svg)
        }],
        "fields": [],
        "extensions": {}
    });
    let document = Document::from_json(&document.to_string()).unwrap();
    render::render_gray_with_limits(
        &document,
        RenderOptions::default(),
        &ProcessingLimits::default(),
    )
    .unwrap()
}

/// `path` relative to the working folder, written `./../../<path>`: up to the
/// root, then down to it.
#[cfg(unix)]
fn relative(path: &std::path::Path) -> String {
    let ups = std::env::current_dir().unwrap().components().count() - 1;
    let below_root = path.strip_prefix("/").unwrap();
    format!("./{}{}", "../".repeat(ups), below_root.display())
}

#[test]
fn an_image_path_draws_nothing() {
    let folder = Folder::new("svg-image-paths");
    let png = folder.write("black.png", &black_png());
    let absolute = png.display().to_string();
    let dotted = folder.0.join(".").join("black.png");
    let dotted = dotted.display();
    let nested = STANDARD.encode(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><image href="{absolute}" width="4" height="4"/></svg>"#
    ));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut references = vec![
        format!(r#"<image href="{absolute}" x="4" width="4" height="4"/>"#),
        format!(r#"<image href="{dotted}" x="4" width="4" height="4"/>"#),
        format!(r#"<image xlink:href="{absolute}" x="4" width="4" height="4"/>"#),
        format!(
            r#"<filter id="f"><feImage href="{absolute}"/></filter><rect x="4" width="4" height="4" filter="url(#f)"/>"#
        ),
        format!(r#"<image href="data:image/svg+xml;base64,{nested}" x="4" width="4" height="4"/>"#),
    ];
    #[cfg(unix)]
    references.push(format!(
        r#"<image href="{}" x="4" width="4" height="4"/>"#,
        relative(&png)
    ));
    let without = (raster(&svg("")), page(&svg("")));
    assert!(without.1.pixels.contains(&0), "the mark is drawn");
    let drawn: Vec<&String> = references
        .iter()
        .filter(|reference| {
            let with = svg(reference);
            (raster(&with), page(&with)) != without
        })
        .collect();
    assert!(drawn.is_empty(), "drawn: {drawn:#?}");
}

/// A device that never ends is not read: the SVG is drawn at once, as it is
/// without the image, and no large allocation is asked for.
#[cfg(unix)]
#[test]
fn an_endless_device_is_not_read() {
    let with = svg(r#"<image href="/dev/zero" x="4" width="4" height="4"/>"#);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(raster(&with));
    });
    let drawn = receiver
        .recv_timeout(Duration::from_secs(30))
        .expect("the SVG is drawn within 30 seconds");
    assert!(
        !REFUSED.load(Ordering::SeqCst),
        "an allocation of more than {MAX_ALLOCATION} bytes was asked for"
    );
    assert_eq!(drawn, raster(&svg("")));
}

/// A data URL is still read, beside a path that is not.
#[test]
fn a_data_url_image_still_draws() {
    let folder = Folder::new("svg-data-url");
    let png = folder.write("black.png", &black_png());
    let data = STANDARD.encode(black_png());
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><image href="data:image/png;base64,{data}" width="4" height="4"/><image href="{}" x="4" width="4" height="4"/></svg>"#,
        png.display()
    );
    let drawn = raster(&svg);
    assert_eq!((drawn.width, drawn.height), (8, 4));
    for (index, &pixel) in drawn.pixels.iter().enumerate() {
        let (x, y) = (index % 8, index / 8);
        let expected = if x < 4 { 0 } else { 255 };
        assert_eq!(pixel, expected, "pixel {x}, {y}");
    }
}
