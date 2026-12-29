// SPDX-License-Identifier: AGPL-3.0-or-later
//! The page scene (story E4-04 of mb-studio's
//! `docs/stories/e4-scene-backends.md`; plan 3.2): one drawing of one page,
//! through one output profile, that every backend draws, so that the raster,
//! the dots, the PDF and the SVG show the same page, and tests compare
//! scenes instead of pixels.
//!
//! [`build_page`] builds the [`PageScene`] of the page whose id it is given,
//! through the output profile it is given, which need not be one of the
//! document's (story E4-19 draws through a profile the export changed), from
//! a document that [`validate`](crate::model::validate) accepted, after
//! [`template::materialize`](crate::template::materialize) has filled it
//! with a record when there is one (a document printed without a record
//! prints its expressions as written, rule 8 of `schema/studio-v6.md`). On
//! another document it still returns a scene or an error and never panics.
//!
//! # How a page becomes a scene
//!
//! - **Paint order.** The page's `elements` in array order, bottom first
//!   (W2). Each element the page draws becomes one [`Group`] whose
//!   [`element`](Group::element) is its index, holding its items: the unit
//!   every backend composites (see "Opacity", below). A v6 group
//!   draws nothing itself and moves none of its children, which are placed
//!   on the page in their own place in paint order (the projection writes a
//!   group at 0, 0, unrotated, as the editor does): it gives them its
//!   visibility, its locking, its opacity and its zone.
//! - **Visibility and locking**, through the groups, as the projection reads
//!   them (`project.rs`, `effective`): a hidden group hides its children,
//!   which the scene leaves out, and a locked one locks them
//!   ([`Group::locked`]). What each group passes on, its visibility, its
//!   locking and its zone, is worked out once per page, so that the work
//!   grows with the page's elements however deep its groups nest.
//! - **Opacity.** Each element's group at the top of the scene is the
//!   compositing unit: its items are drawn as one, opaque, and composited
//!   once over what is below at the alpha they share, as v5 blends each
//!   element back (`v5/render.rs`, `blend_back`) and the canvas draws each
//!   element at its opacity, so a translucent shape's outline does not
//!   darken its fill where they cross. That alpha, carried by each item
//!   ([`Shape::alpha`] and the other items' `alpha`), is the element's
//!   opacity multiplied down the chain of its v6 groups, as the schema says
//!   (`schema/studio-v6.md`: "Opacities multiply down the chain of groups")
//!   and v5 does (`v5/render.rs`, `effective_opacity`): its own opacity
//!   times each group's, innermost first, each product truncated to a whole
//!   permille as v5 truncates it, through its 32 nearest groups. v5 reads no
//!   group's opacity past the 32nd, nor does the canvas (mb-studio's
//!   `effectiveOpacity`), so neither does the scene, which keeps the dots
//!   backend to v5's dots; visibility, locking and zones still come through
//!   every group. A v6 group is never composited: it has no opacity and no
//!   item in the scene (decision 9).
//! - **Zones.** An element with a zone, its own or its nearest group's, is
//!   placed from the zone's origin, and drawn again from the origin of every
//!   zone whose `cloneOf` leads to that zone, each one more group, as v5
//!   draws it (`v5/render.rs`, `zone_clones`). A page holds at most
//!   [`MAX_PLACEMENTS`] such groups ([`SceneErrorCode::Limit`]).
//! - **Rotation**, in millidegrees, clockwise, about the centre of the
//!   element's box: its group's [`Transform::Rotate`]; not for a text frame
//!   set along a path, whose glyphs turn with the path (see "Text along a
//!   path", below).
//! - **Clips.** Every text frame but an `auto-height` one and one set along
//!   a path clips its group to its box ([`Clip::Rect`]), as v5 clips text
//!   and the canvas clips it (see "Text", below); a frame all in the bitmap
//!   face carries its clip in dots instead ([`BitmapText::clip`]), whatever
//!   its overflow (see "Text in the bitmap face", below), along a path or
//!   not. Everything is clipped to the page's
//!   [`bleed_box`](PageScene::bleed_box); the dots backend draws the page
//!   alone, as v5 does.
//! - **The background**, any paint (the projection takes only a solid one),
//!   drawn over the bleed box.
//! - **Printable bounds.** A profile's `media.printableBounds` must lie
//!   inside the page ([`SceneErrorCode::PrintableBounds`]), for every page
//!   the scene draws, so for a page of a zone batch too, whose document
//!   [`materialize_zone_batch`](crate::template::materialize_zone_batch)
//!   makes without validating it again.
//! - **Paints** are resolved as the projection resolves them (`project.rs`,
//!   `colour`): a swatch reference becomes its swatch's colour, and a spot
//!   swatch's colour keeps the swatch's id, its spot name and role
//!   ([`Spot`]), its colour being the fallback. A colour keeps its alpha,
//!   which the projection drops. Gradients and patterns are laid out on
//!   the page as the canvas lays them out, in "Gradients, patterns and
//!   dashes", below.
//!
//! # What the scene draws, and what it does not draw yet
//!
//! Each kind is an item of its own ([`Item`]): every shape kind is a
//! [`Shape`] that keeps its kind as its [`Geometry`], so that the dots
//! backend draws the kinds v5 draws with v5's integer rules (story E4-17),
//! and images are [`Image`]s. Story E4-05 gives every shape kind the
//! geometry mb-studio's canvas draws (`ui/canvas/element-style.ts` and
//! `ElementLayer.svelte`), and [`Shape::outline`] the path every backend
//! fills and strokes, with each outline's [`Stroke::miter_limit`]:
//!
//! - **A rectangle** keeps its box, and the document's corner radius at most
//!   half the shorter side of the box. Its outline lies inside the box,
//!   inset by half its width, its corners keeping the radius. An outline as
//!   wide as the box, or wider, leaves nothing to draw, as on the canvas.
//! - **An ellipse** is inscribed in its box, its outline inside the box as a
//!   rectangle's.
//! - **A triangle** has its apex at the top centre of its box and its base
//!   along the bottom, its outline centred on its edges.
//! - **A polygon or a star** has the corners the canvas computes, the first
//!   at the top centre, on the ellipse inscribed in its box, each radius
//!   varied by the editor's generator from its seed, 3 to 24 of them as the
//!   canvas draws them: a [`Geometry::Polygon`], or, with rounded corners, a
//!   [`Geometry::Path`] of quadratic corners. Its outline is centred on its
//!   edges.
//! - **A line** is the segment through the middle of its box, from the
//!   middle of its left edge to the middle of its right, whatever its cap,
//!   dash or height, as the projection (`project/drawing.rs`, `line_box`)
//!   and the canvas draw it. Writers write a line in a box of no height (1
//!   or 2 µm); a box with a height draws the same segment (decision 4 of the
//!   E4 stories).
//! - **A path**'s coordinates, fractions of its box (W5), become
//!   micrometres, its outline centred on its edges. A 3D box with face
//!   fills is drawn as the canvas draws it (`ElementLayer.svelte`): each face
//!   that has a fill is a shape with that fill and no outline, and then the
//!   whole path is one shape with the outline and no fill.
//!
//! Fills and outlines are drawn with their colour's alpha, the fill and the
//! outline sharing the path, as the canvas draws them. An outline 0 wide
//! draws nothing and is left out, and a shape with neither a fill nor an
//! outline draws nothing: it leaves its element's group empty.
//!
//! ## Gradients, patterns and dashes
//!
//! Story E4-06 lays each gradient and pattern out on the page, in the
//! element's own coordinates, as the canvas lays it out, so that no backend
//! needs the element's box or the canvas's rules to draw it. A fill and an
//! outline are laid out alike, in the same box; the canvas draws a gradient
//! or pattern outline in one colour (E3-11's limit) and the scene draws it
//! as the paint it is.
//!
//! - **A linear gradient** of a rectangle, an ellipse, a triangle, a polygon
//!   or a star is the canvas's CSS `linear-gradient` of the element's box: at
//!   0 it points up and it turns clockwise, its ends where the lines square to
//!   it through two opposite corners of the box cross it. A path's is the
//!   canvas's SVG gradient in the unit square of the box its geometry spans,
//!   from its left edge to its right turned about its centre by the angle, so
//!   that in a box that is not square the gradient is turned and sheared with
//!   it. Each is a [`Paint::Axial`], padded past its ends.
//! - **A radial gradient** of the same kinds is CSS's
//!   `radial-gradient(circle)` of the box, from its centre to its farthest
//!   corner. A path's is the ellipse inscribed in the box its geometry spans,
//!   as SVG draws one (the canvas draws it as a linear gradient, a defect of
//!   the canvas). Each is a [`Paint::Elliptical`].
//! - **A pattern** is a [`Tile`], repeated over the area: its side the scale
//!   within 0.5 and 20 mm, its marks the foreground the canvas's CSS
//!   background draws in one tile, over the background. Dots start from the
//!   top-left corner of the box, a dot at least a CSS pixel in radius;
//!   diagonal stripes and the grid start from its bottom-left corner. A
//!   path's pattern is laid out in the box its geometry spans (the canvas
//!   fills the path with the foreground, a defect of the canvas).
//! - **The page's background** is laid out in the bleed box as a
//!   rectangle's is in its box.
//!
//! Stops keep their offsets and their colours' alpha, and colours are mixed
//! with straight alpha, as SVG and PDF mix them; the canvas's CSS mixes
//! premultiplied colours, which differs where both the colour and the alpha
//! change between two stops. An outline's dashes are the canvas's, in
//! micrometres, whatever its width: 3 mm on and 2 mm off, or 0.6 mm on and
//! 1.4 mm off ([`Stroke::dash`]), from the start of each subpath of
//! [`Shape::outline`], which starts where the canvas's SVG starts it.
//!
//! Barcodes and QR codes are drawn as story E4-08 says, in "Codes", below.
//!
//! Text frames are drawn as story E4-12 says, in "Text", below, a frame all
//! in the bitmap face as story E4-11 says, in "Text in the bitmap face", and
//! text along a path as story E4-13 says, in "Text along a path".
//!
//! What it does not draw refuses the page with a code of its own, never the
//! projection's `project.unsupported`: in a build without the `text-layout`
//! feature, the crate archive's while the parley fork is patched in, every
//! text frame but one all in the bitmap face
//! ([`TextPending`](SceneErrorCode::TextPending)). [`build_page_partial`]
//! builds the scene anyway, with each such element's group in its place
//! and empty, a text frame's clip kept, and lists them: the scene fixtures
//! are built that way, and with `text-layout` list none since story E4-51
//! drew the frames that mix the bitmap face with an outline face.
//!
//! # Text
//!
//! With the `text-layout` feature (story E4-12), a text frame is its story
//! laid out in the frame by [`layout_frame`](crate::layout::layout_frame)
//! (story E4-10), from the document's fonts, whose bytes come from the
//! resource store ([`SceneOptions::store`]) or the document's `dataBase64`,
//! with the engine the scene is given ([`SceneOptions::text`]) or one of its
//! own. Each line the frame keeps becomes, in the frame's group, one
//! [`GlyphRun`] for each of the line's glyph runs: the SHA-256 of its face's
//! resource, its size and its glyphs' ids and origins in micrometres, each
//! rounded to whole nanometres from the layout's own lengths, and the text
//! its glyphs' clusters index, the line's text shared out among its runs, so
//! that a PDF can write it as `ToUnicode`. A control character, such as a
//! tab, keeps its text and draws no glyph, where its face would draw its
//! `.notdef` and the canvas draws none. A frame all in the built-in bitmap
//! face is drawn in whole dots instead, in every build, as "Text in the
//! bitmap face", below, says, and a frame that mixes the face with an
//! outline face draws its runs in that face as cells there too (story
//! E4-51).
//!
//! - **Colour.** A run's colour, else the story's default colour, resolved
//!   from its swatch with the swatch's spot, else black; every item carries
//!   the element's alpha.
//! - **Italic.** A run set italic in a face whose document font's `style` is
//!   `normal` is slanted by 213 permille ([`GlyphRun::slant`]), as v5 slants
//!   it (`v5/render.rs`, `slant`); a run in a document font whose `style` is
//!   `italic` is drawn as its face is, as the canvas draws a registered
//!   italic face.
//! - **Underline.** An underlined run is preceded by its rule, a
//!   [`Shape`] rectangle in its colour, as CSS paints an underline under its
//!   text: across its clusters on the line up to the line's width, so not
//!   under the spaces a line ends with where it wraps, but under those that
//!   end a paragraph; its top the face's `post` `underlinePosition` below the
//!   baseline and its height the `underlineThickness`, as v5 draws it, a
//!   twentieth of the em where that is 0 or less, or a tenth and a twentieth
//!   of the em in a face without a `post` table; in a scene with a dpi, at
//!   least one dot thick.
//! - **Clip.** Every frame but an `auto-height` one is clipped to its box,
//!   as v5 clips text (`v5/render.rs`, `draw_embedded_line`) and the canvas
//!   does: a line it keeps that is wider than the box, and the descenders of
//!   a one-line shrink-to-fit frame bound by its height, which keeps the
//!   size v5 prints (decision 16 of the E4 stories), are cut at the box.
//! - **Auto-height.** An `auto-height` frame is not clipped and draws every
//!   line, its story as tall as it needs, below its box when the document's
//!   height is shorter ([`FrameLayout::frame_height`](crate::layout::FrameLayout::frame_height)).
//!   It turns, as every element does, about the centre of its box as the
//!   document gives it, as v5 turns it (`v5/render.rs`, `rotate_layer`) and
//!   the canvas does (its `transform-origin` is the centre of the element's
//!   box).
//!
//! A story that names no story of the document is
//! [`SceneErrorCode::Reference`]; one the layout refuses, its error
//! ([`SceneErrorCode::Layout`]), such as `resource.missing` for a face whose
//! bytes neither the store nor the document holds. A backend draws a glyph
//! run's glyphs from their outlines in the face the layout read
//! ([`GlyphOutlines`], from
//! [`TextEngine::face_data`](crate::layout::TextEngine::face_data)), so that
//! every backend draws the same curves.
//!
//! # Text along a path
//!
//! With the `text-layout` feature (story E4-13), a text frame with a `path`
//! is set along the path element it names, as mb-studio's canvas sets it,
//! an SVG `textPath` whose `startOffset` is the frame's offset
//! (`ui/canvas/ElementLayer.svelte`), and as SVG places the characters of a
//! `textPath`: its story laid out on one line by
//! [`layout_on_path`](crate::layout::layout_on_path), its line feeds,
//! carriage returns, tabs and line and paragraph separators as spaces, as
//! the glyph runs' [`text`](GlyphRun::text) holds them, and its alignment
//! ignored, and each character, a cluster or a ligature's, placed from the
//! offset, in permille of the path's length, so that the middle of its
//! advance lies on the path and its baseline runs along the path's tangent
//! there. Each glyph keeps its place in its character, along that baseline
//! and square to it, and turns with it ([`Glyph::rotation`], whole
//! millidegrees), so a run's glyphs each have an angle of their own. A
//! character whose middle lies past the path's end is not drawn, nor is its
//! text or the text after it in its run's [`text`](GlyphRun::text); the
//! layout [`overflows`](crate::layout::PathLayout::overflows). One that a
//! negative letter spacing moves before the path's start is not drawn
//! either, but its text stays, and the characters after it are drawn.
//!
//! - **The path** is measured along its curves, every subpath one after the
//!   other, a move adding nothing and a close the line back to its start,
//!   as SVG measures it; text does not wrap round a closed path, as
//!   Chromium does not wrap it. Its box is placed as the element's own, and
//!   turned about its centre by its rotation, as the canvas turns it; it is
//!   drawn from the frame's own origin when both lie in the same zone, so
//!   that a zone's clone of the frame follows the clone of the path, else
//!   from the path's own zone. The path is not drawn for being carried
//!   along, and a hidden path, a guide, still carries the text, as on the
//!   canvas.
//! - **The frame's box** plays no part, nor do its inset, overflow and
//!   vertical alignment, as on the canvas: its group is neither turned by
//!   its rotation nor clipped to its box, and its story is never shrunk.
//! - **Underline.** An underlined run is preceded by one [`Shape`] path of
//!   quadrilaterals, one along each of its characters' advances, its top the
//!   face's underline position below the baseline and as thick as the
//!   face's underline, as Chromium draws a `textPath`'s underline,
//!   one turned segment per character.
//! - **Spaces** are kept as the story holds them, and a run's colour, size,
//!   font, letter spacing, italic and underline are its own, as mb-studio's
//!   SVG export draws them; the canvas draws the story's defaults only and
//!   collapses its spaces, which the canvas's story E4-37 is to change.
//! - **The bitmap face.** A story with a run in the bitmap face is set
//!   straight in its frame, as v5 prints it (E1 decision T8): one all in the
//!   bitmap face in whole dots, its clip in dots (see "Text in the bitmap
//!   face", below), and one that mixes it with an outline face laid out in
//!   its box, its outline runs as glyph runs and its cells on whole dots
//!   (story E4-51).
//!
//! A path that names nothing, or an element that is not a path, is
//! [`SceneErrorCode::Reference`]; a path without length draws nothing.
//! Right-to-left text is set in the visual order of its line, as Chromium
//! sets it in a left-to-right `<text>`, and is not tested (decision 11 of
//! the E4 stories).
//!
//! # Images and placed SVGs
//!
//! Story E4-07 places them, reading each resource's bytes from the resource
//! store ([`SceneOptions::store`]) or the document's `dataBase64`, as the
//! projection reads them.
//!
//! - **An image** is an [`Image`] of its resource, a PNG or a JPEG of at
//!   most [`MAX_IMAGE_PIXELS`] pixels as its header gives them, which the
//!   scene reads once per hash and does not decode. Its
//!   [`source`](Image::source) is the document's crop in the image's pixels,
//!   exactly: each edge at its permille of the image, a whole number of
//!   thousandths of a pixel, where the projection rounds it to a whole pixel
//!   (`project.rs`, `crop_axis`). Its [`target`](Image::target) is where the
//!   fit as written places the source in the element's box, as the canvas's
//!   `object-fit` places it: `contain`, `cover` (which the projection draws
//!   as a stretch) or `stretch`. Its alpha and its raster hint (dither,
//!   threshold, invert) travel with it, for the dots backend (story E4-17).
//!   A backend decodes its pixels, straight alpha kept, once per hash with
//!   an [`ImageCache`].
//! - **A placed SVG** becomes the items of its usvg tree, never a raster:
//!   its paths as [`Shape`]s, its gradients as [`Paint::Axial`] and
//!   [`Paint::Elliptical`], its clip paths as [`Clip`]s, its opacities as
//!   nested [`Group`]s and its embedded PNG and JPEG images as [`Image`]s
//!   whose bytes the scene holds ([`PageScene::embedded`]). It is contained
//!   in its element's box and clipped to where it lands there. What the
//!   scene does not draw as vectors in every backend, text, filters, masks,
//!   blend modes, patterns and embedded GIF and WebP images, it leaves out
//!   and reports ([`PageScene::left_out`]). An SVG that refers to anything
//!   outside itself is refused, as v5 refuses it; a page's placed SVGs draw
//!   at most [`MAX_SVG_COMMANDS`] path commands and images, and nest at
//!   most [`MAX_SVG_NESTING`] deep.
//!
//! # Codes
//!
//! A barcode's or a QR code's element group holds one more [`Group`], with
//! no element, transform or clip, whose [`code`](Group::code) is the code's
//! kind and data ([`Code`]), as the document the scene was built from holds
//! them, so with a record's values in place of its template expressions.
//! It holds the code's modules, one [`Shape`] whose geometry is a grid
//! ([`Geometry::Modules`]) and whose fill is the code's colour, black where
//! the element has none, and a barcode's human-readable line, a
//! [`BitmapText`] in the built-in bitmap face. The dots backend draws them
//! solid (see [`Code`]).
//!
//! The bars are those of v5's encoders, which the projection and v5 share
//! (`codes/barcode.rs`). Every QR code has the matrix of the npm `qrcode`
//! package the editor encodes with (`codes/qr.rs`, which
//! `fixtures/qr/npm-qrcode.json` holds to it), fitted or not; v5 drew an
//! unfitted code with the `qrcode` crate's matrix, which differs for some
//! data (decision 3).
//!
//! In a scene with a [`dpi`](PageScene::dpi), every edge lies on a whole
//! dot, where v5 draws it (`v5/render.rs`, `barcode` and `qr`), from the
//! element's box placed on dots as v5 places it: its width and height
//! rounded to dots, its centre to the nearest dot.
//!
//! - **A barcode** of `n` modules in a box `w` dots wide and `h` high has
//!   modules of `w / n` dots, at least one, centred, rounded towards zero,
//!   so that they may run past a narrow box. With its line, its bars stand
//!   `h - 10` dots high, at least one, and the line takes the dots below
//!   them: v5's 8 by 8 glyphs, one dot to a pixel, at most as many
//!   characters as whole cells fit across the box but one at least,
//!   centred, standing on the box's bottom edge, clipped to the line's box
//!   ([`BitmapText::dot`] is one dot).
//! - **An unfitted QR code** has square modules of whole dots, as many as
//!   let its modules and its quiet zone fit in the box's shorter side, one
//!   at least, centred.
//! - **A fitted QR code** fills the dots of the box's shorter side, rounded
//!   halves up, each edge on the dot nearest its share of them, as the
//!   editor's drawing does (`engine/thermal-qr.ts`) and the projection's
//!   (`project/qr.rs`), so that modules differ by a dot at most; with fewer
//!   dots than its modules and quiet zone it is refused
//!   ([`SceneErrorCode::QrTooSmall`]). v5 decodes that drawing on white and
//!   pastes it in a square of those dots, centred in the box: so upright, a
//!   white [`Shape`] of that square comes under its modules; turned, v5
//!   merges the drawing so that it only darkens, so there is no square, and
//!   no modules either when they print white.
//!
//! In a scene without a dpi, a code is drawn at its box's size, as the SVG
//! backend writes it (mb-studio's `formats/svg-export.ts`): a barcode's
//! modules share its box's width, and its line takes a quarter of its
//! height, 4 mm at most, in the bitmap face on a dot a tenth of that band,
//! its grid rounded to that dot; a QR code's modules and quiet zone share
//! its box's shorter side, centred, fitted or not.
//!
//! # Text in the bitmap face
//!
//! A text frame whose every run is in the built-in `bitmap-8x8` face is laid
//! out on whole dots as v5 lays it out, by the rules v5's renderer and
//! the text layout share (`bitmap.rs`, story E4-11), from its content box,
//! its box less its inset on each side, placed on dots as v5 places a box:
//! its width and height rounded to dots, at least one, and its centre to
//! the nearest dot. Sizes are rounded to dots with a minimum of 8; each
//! glyph is the face's 8 by 8 bits at a whole scale, `size / 8` and at
//! least 1; a character takes a cell of `8 x scale` dots plus its letter
//! spacing, its glyph standing on the cell's bottom, the baseline; a
//! character outside ASCII takes its cell and draws nothing. A story
//! without runs is v5's text without runs, its defaults styling it, one
//! paragraph per line feed (decision 21 of the E4 stories, story E4-51,
//! where v5 keeps a line feed on its line): each paragraph's lines break by
//! characters at white space, and a frame that does not wrap draws each
//! paragraph's first characters that whole cells hold; shrink-to-fit steps
//! the glyphs' scale down until the widest paragraph fits across and the
//! lines fit down. A story without a line feed is v5's dot for dot. A story
//! with runs is v5's text with runs: one paragraph per
//! line feed, each run's size, letter spacing, italic, underline and colour
//! its own over the defaults', a paragraph's own alignment and line height
//! over the defaults' (which v5 could not hold), `justify` set left;
//! shrink-to-fit steps every size down by a dot of the largest. Each frame
//! keeps the lines whose baseline is in its content box, and always the
//! first, places them by its vertical alignment, and clips them to its box,
//! its inset included (decision 22 of the E4 stories), below too but for
//! `auto-height`.
//!
//! The frame's group holds one [`BitmapText`] per colour, scale and slant
//! of what its lines draw, in the order v5 prints them: one pass per grey,
//! each colour's Rec. 709 luma, in the order the runs first use them, so
//! that where two runs' dots meet, the later pass's colour is drawn. Each
//! holds the cells that light a dot and can show on the page, as v5 draws
//! nothing off its canvas (the page's bleed box in dots, or for a turned
//! frame every dot its turn can bring onto it), the underlines as
//! rectangles of dots ([`BitmapText::rules`]), an italic run's slant
//! ([`BitmapText::slant`]), the frame's clip and the element's alpha;
//! [`BitmapText::rectangles`] gives the dots every backend draws. A glyph
//! that lights a dot and whose cell has more dots than the page, wherever
//! it lies, is refused as v5 refuses it (`render.too_large`):
//! [`SceneErrorCode::Limit`].
//!
//! The dots are the scene's, at its [`dpi`](PageScene::dpi). In a scene
//! without one, through a profile that has none, such as a `pdf` or
//! `label-sheet` profile, the face is laid out at the dpi the canvas shows
//! it at (decision 20 of the E4 stories): the document's default profile's
//! (`defaultOutput`, or else its first profile), else its first `thermal`
//! profile's, else 300, the dpi every output without its own is drawn at
//! today. The scene still keeps no dpi of its own, so codes are drawn as in
//! "Codes", above, and each [`BitmapText::dot`] is that dpi's dot, so that
//! a PDF shows the cells the label printer prints, and no profile is
//! refused for its dpi.
//! `tests/scene_corpus.rs` and `tests/scene_bitmap.rs` hold the cells,
//! drawn to dots, to the dots v5 prints.
//!
//! With `text-layout`, a frame that mixes the bitmap face with an outline
//! face is laid out by the text engine as one story (story E4-51): each
//! run in the face is boxes of whole cells, by the same rules, beside the
//! outline runs, each box's left edge and the baseline under it on the
//! nearest dot of the content box placed as above. Its group holds, in the
//! order of each line, a [`GlyphRun`] for each outline glyph run, as "Text"
//! says, and a [`BitmapText`] for each stretch of cells of one colour,
//! scale and slant, with its underline in dots, at the same dpi; all are
//! clipped as "Text" clips a frame, and the cells to the frame's box on
//! dots too. Each character in the face is drawn with v5's cell for its
//! run, wherever the layout places it.
//!
//! # The JSON form and the fixtures
//!
//! [`PageScene::to_json`] writes the scene's stable JSON form (see "Types",
//! below), which `fixtures/scene/` of this crate holds for
//! every page of the 18 converted goldens of the corpus, the five valid
//! documents of `fixtures/v6/valid`, the shape sampler of
//! `fixtures/v6/sampler` and the text frames of `fixtures/layout/frames`;
//! `tests/scene.rs`, `tests/scene_corpus.rs`, `tests/scene_shapes.rs` and
//! `tests/scene_text.rs` compare them, and `UPDATE_SCENES=1` writes them
//! again.
//!
//! # Types
//!
//! Lengths and coordinates are micrometres as `f64`, from the page's top-left
//! corner, x to the right and y down, but for an image's
//! [`source`](Image::source), in its pixels. Angles are millidegrees and
//! ratios (an alpha, a gradient stop's offset, a pattern's scale, a placed
//! SVG's opacity) permille, as integers, in the document's own units.
//! Colours are 8-bit sRGB with straight alpha (decision W4).
//!
//! Every length and coordinate of a scene is a whole number of nanometres
//! (thousandths of a micrometre), none further from 0 than
//! [`MAX_COORDINATE`], 10^12 µm, a thousand kilometres. Those the builder
//! copies from the document, such as a box, a page's size and bleed, a
//! radius or an outline's width, are whole micrometres; those it computes,
//! such as a path's points, a polygon's corners, a rectangle's radius cut to
//! half its box, a rotation's centre, a line's ends, an image's target, a
//! glyph's origin or anything of a placed SVG, are rounded to whole
//! nanometres, and a glyph's angle along a path to whole millidegrees; an
//! image's source is a whole number of thousandths of a pixel, and the
//! ratios of a [`Transform::Matrix`] are rounded to 10^-9. So each is
//! written in at most fifteen significant digits and three decimals, and
//! [`PageScene::from_json`] reads back exactly the scene
//! [`PageScene::to_json`] wrote, whatever the document, validated or not. A
//! page with a value past the bound is refused with
//! [`SceneErrorCode::OutOfRange`]. In a valid document only a path can reach
//! it: the schema bounds every length to 10^8 µm, but not a path's
//! coordinates, fractions of its box that may lie any distance outside it.
//!
//! A scene is the same on every platform but in one place: a placed SVG's
//! points, which usvg computes in `f32`. usvg orients an SVG's markers with
//! `atan2`, `sin` and `cos` (and turns its arcs and rotations with the same
//! functions), which each platform's maths library computes, and wasm32's
//! and a native build's may differ in the last bit: such a point may lie
//! 1 nm apart in a wasm32 and a native scene of the same page. The
//! fixtures are built natively.
//!
//! The JSON form is what serde derives from these types, in field order,
//! with field names in camel case, each tagged enum tagged by `type`, `kind`
//! or `shape`, a value left out where it is `None`, empty or `false`, and a
//! [`Colour`] as its hex text. [`PageScene::from_json`] reads it back.

mod bitmap;
mod build;
mod code;
mod error;
#[cfg(all(feature = "text-layout", mb_studio_forks))]
mod glyphs;
mod image;
mod media;
mod outline;
mod paint;
pub(crate) mod shapes;
mod svg;
mod types;
#[cfg(all(feature = "text-layout", mb_studio_forks))]
mod walk;

pub use error::{SceneError, SceneErrorCode};
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub use glyphs::GlyphOutlines;
pub use image::{DecodedImage, ImageCache, decode_image};
// For the backends (story E4-23): a resource's bytes as the scene read
// them, and the sines and cosines a rotation is drawn with, so that every
// backend turns an element alike.
#[cfg(all(feature = "pdf", mb_studio_forks))]
pub(crate) use media::resource_bytes;
#[cfg(all(feature = "pdf", mb_studio_forks))]
pub(crate) use paint::sin_cos;
pub use types::{
    BitmapCell, BitmapText, Cap, Clip, Code, Colour, DEFAULT_MITER_LIMIT, Dither, DotClip, DotRect,
    EmbeddedImage, ErrorCorrection, FillRule, Fit, Geometry, Glyph, GlyphRun, Group, Image, Item,
    Join, LeftOut, PageScene, Paint, PathCommand, Pattern, PixelSize, Point, RasterHint, Rect,
    Shape, Size, Spot, SpotRole, Spread, Stop, Stroke, SvgPart, Symbology, Tile, Transform, Trim,
};

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use std::cell::RefCell;

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::layout::TextEngine;
use crate::model::{OutputProfile, StudioDocument};
use crate::store::ResourceStore;

/// The most element groups a page's scene holds, one per placement of an
/// element (see "Zones" in the module documentation): 10,000, as
/// [`MAX_BATCH_ELEMENTS`](crate::template::MAX_BATCH_ELEMENTS) and
/// [`DocumentLimits::max_elements`](crate::model::DocumentLimits::max_elements)
/// bound the elements. Past it the page is refused with
/// [`SceneErrorCode::Limit`].
pub const MAX_PLACEMENTS: usize = 10_000;

/// The furthest from 0, in micrometres, that a length or a coordinate of a
/// scene may be: 10^12, a thousand kilometres (see "Types" in the module
/// documentation). It is far past any page, whose lengths the schema bounds
/// to 10^8, and small enough that a whole number of nanometres within it has
/// at most fifteen significant digits, which serde_json reads back exactly.
/// Past it the page is refused with [`SceneErrorCode::OutOfRange`].
pub const MAX_COORDINATE: f64 = 1e12;

/// The most pixels an image may have, placed or embedded in a placed SVG:
/// 25 megapixels, as v5 bounds the images it decodes (its default
/// `ProcessingLimits::max_resource_pixels`). Past it the page is refused with
/// [`SceneErrorCode::ImageTooLarge`].
pub const MAX_IMAGE_PIXELS: u64 = 25_000_000;

/// The most path commands a page's placed SVGs may draw, every placement of
/// every SVG counted, its clip paths and the outlines it draws as filled
/// shapes included, each embedded image counted as one: 1,000,000, so that
/// the scene a small SVG with many uses makes stays bounded. Past it the
/// page is refused with [`SceneErrorCode::Limit`].
///
/// It bounds the scene, not the work before it: usvg expands every `<use>`
/// and entity of an SVG into its tree before the scene reads the tree, so a
/// small SVG can still make usvg's tree, and the time and memory it takes,
/// large, as it can for v5's resvg today.
pub const MAX_SVG_COMMANDS: usize = 1_000_000;

/// How deep a placed SVG's items may nest inside its element's group: 32
/// groups (its opacities and clip paths) and unions or intersections of
/// clips, one inside another on the deepest way down, so that its JSON form
/// stays within the 128 levels that serde_json reads back. Past it the page
/// is refused with [`SceneErrorCode::Limit`].
pub const MAX_SVG_NESTING: usize = 32;

/// How [`build_page`] builds a scene.
#[derive(Debug, Clone, Copy, Default)]
pub struct SceneOptions<'a> {
    /// The resolution, in dots per inch, of a profile without `dpi`: the
    /// scene's [`dpi`](PageScene::dpi). A profile's own `dpi` wins. Without
    /// either, text in the bitmap face takes the document's dpi of decision
    /// 20 (see "Text in the bitmap face", above), and the scene none.
    pub dpi: Option<u16>,
    /// The resource store that holds the bytes a document leaves out, as a
    /// package's `document.json` does. The scene reads an image's header and
    /// a placed SVG from it first, then from the document's `dataBase64`
    /// (story E4-07); a text frame's fonts too (stories E4-09 and E4-12).
    pub store: Option<&'a ResourceStore>,
    /// The text engine that lays out the page's text frames (story E4-12),
    /// whose faces and paragraph cache serve the scenes after this one too,
    /// as a module instance keeps one engine for all its layouts (S3).
    /// `None`, or an engine already borrowed when the scene is built: the
    /// scene lays its frames out with an engine of its own, which it drops.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    pub text: Option<&'a RefCell<TextEngine>>,
}

/// The scene of the page whose id is `page`, drawn through `profile`, which
/// need not be one of the document's (see the module documentation).
///
/// # Errors
///
/// A [`SceneError`] when the page is not in the document, the profile's
/// printable bounds are not inside the page, a reference names nothing, a
/// length or a coordinate of the scene would be further from 0 than
/// [`MAX_COORDINATE`] or another value is outside what a valid document
/// holds, the page has more than [`MAX_PLACEMENTS`] placements, an image or
/// a placed SVG cannot be read ([`SceneErrorCode::ResourceMissing`],
/// [`SceneErrorCode::Resource`], [`SceneErrorCode::ImageTooLarge`]), a code
/// cannot be encoded or does not fit its dots ([`SceneErrorCode::Barcode`],
/// [`SceneErrorCode::Qr`], [`SceneErrorCode::QrTooSmall`]), or an element is
/// one the scene does not draw yet (the codes of
/// [`SceneErrorCode::is_pending`]).
pub fn build_page(
    document: &StudioDocument,
    page: &str,
    profile: &OutputProfile,
    options: &SceneOptions<'_>,
) -> Result<PageScene, SceneError> {
    build::build(document, page, profile, options, false).map(|(scene, _)| scene)
}

/// [`build_page`] through the document's output profile whose id is
/// `profile`.
///
/// # Errors
///
/// The errors of [`build_page`], and [`SceneErrorCode::UnknownProfile`]
/// when no profile of the document has that id.
pub fn build_page_by_id(
    document: &StudioDocument,
    page: &str,
    profile: &str,
    options: &SceneOptions<'_>,
) -> Result<PageScene, SceneError> {
    build_page(
        document,
        page,
        find_profile(document, page, profile)?,
        options,
    )
}

/// The scene [`build_page`] builds, except that an element the scene does
/// not draw yet keeps its group, empty, in its place, and is listed with its
/// code instead of refusing the page: once per element, in paint order.
/// Until story E4-13 leaves nothing undrawn, and this function goes.
///
/// # Errors
///
/// The errors of [`build_page`] but the pending ones.
pub fn build_page_partial(
    document: &StudioDocument,
    page: &str,
    profile: &OutputProfile,
    options: &SceneOptions<'_>,
) -> Result<(PageScene, Vec<SceneError>), SceneError> {
    build::build(document, page, profile, options, true)
}

/// [`build_page_partial`] through the document's output profile whose id is
/// `profile`.
///
/// # Errors
///
/// The errors of [`build_page_partial`], and
/// [`SceneErrorCode::UnknownProfile`] when no profile of the document has
/// that id.
pub fn build_page_partial_by_id(
    document: &StudioDocument,
    page: &str,
    profile: &str,
    options: &SceneOptions<'_>,
) -> Result<(PageScene, Vec<SceneError>), SceneError> {
    build_page_partial(
        document,
        page,
        find_profile(document, page, profile)?,
        options,
    )
}

/// The length of the path element `path` in micrometres, every subpath's,
/// as a text frame set along it measures it (story E4-13; see "Text along a
/// path" in the module documentation): its commands in its box, unturned.
/// `None` for an element that is not a path, or a path whose points lie
/// further than [`MAX_COORDINATE`] from the page.
///
/// It is the length [`layout_on_path`](crate::layout::layout_on_path) lays
/// a story out along, for a caller that lays out a frame without building
/// its page's scene, such as the editor's `measureText`.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
#[must_use]
pub fn path_length(path: &crate::model::Element) -> Option<f64> {
    let crate::model::Element::Path {
        commands,
        transform,
        ..
    } = path
    else {
        return None;
    };
    #[allow(clippy::cast_precision_loss)]
    let bounds = Rect {
        x: build::coordinate(transform.x.0 as f64)?,
        y: build::coordinate(transform.y.0 as f64)?,
        width: build::coordinate(transform.width.0.get() as f64)?,
        height: build::coordinate(transform.height.0.get() as f64)?,
    };
    let commands = build::path_commands(commands, bounds)?;
    Some(walk::PathWalk::new(&commands).length())
}

/// The document's profile whose id is `profile`, once the page is found, so
/// that the errors come in the order [`build_page`] gives them: an unknown
/// page first, then an unknown profile, on that page.
fn find_profile<'d>(
    document: &'d StudioDocument,
    page: &str,
    profile: &str,
) -> Result<&'d OutputProfile, SceneError> {
    let page = document
        .pages
        .iter()
        .position(|candidate| candidate.id.as_str() == page)
        .ok_or(SceneError::new(SceneErrorCode::UnknownPage))?;
    document
        .outputs
        .iter()
        .find(|candidate| candidate.id.as_str() == profile)
        .ok_or(SceneError {
            page: Some(page),
            ..SceneError::new(SceneErrorCode::UnknownProfile)
        })
}
