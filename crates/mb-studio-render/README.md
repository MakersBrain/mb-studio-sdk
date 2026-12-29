<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# mb-studio-render

The Studio document crate: the v6 document model now, the renderer later. The
`model` feature, on by default, holds the types generated from the v6 schema
and `model::validate`, which accepts or refuses a document against the
schema, the rules of `schema/studio-v6.md` and the document limits, with
errors that carry no document data. A consumer that only
validates documents builds with `default-features = false, features =
["model"]` and does not compile the renderer once it exists. Without `model`
the crate has no dependencies.

The types are in `src/model/generated.rs`, written by `tools/generate-types`
from `schema/studio-v6.schema.json` at the repository root. Do not edit that
file: change the schema, run
`cargo run --manifest-path tools/generate-types/Cargo.toml` from the
repository root and commit both. CI runs the generator with `--check` and fails when the
file differs from what the schema generates. The `model` module re-exports the
types under fixed names (`StudioDocument`, `Page`, `Element`, `Story`, `Font`,
`Resource`, `Swatch`, `OutputProfile`); the generated module itself is
private.

The crate came to `mb-studio-sdk` from mb-printer-sdk with its history in
phase 2 of the universal editor plan (story E2-13). It is never published to
crates.io (`publish = false`); it carries the lockstep version of
`VERSIONING.md`, and each release attaches its `.crate` archive to the GitHub
release. It depends on no other crate of this workspace; `mb-studio-wasm` and
`tools/convert-v5` depend on it for the v5 code. Its tests alone use
mb-printer-core, a dev-dependency that the `.crate` archive leaves out with
the tests that need it: `tests/catalogue.rs` checks the printer models and
media presets of the fixtures against mb-printer-core's catalogue
(`schema/studio-output-profile.md`), two tests of `tests/v5_render.rs` render
a document and fit it to a printer's head end to end, `tests/thermal_plan.rs`
checks every E2-02 document record of `fixtures/thermal-plan/records.json` by
rendering here and planning with mb-printer-core's `page::plan_pages` (story
E2-12), `tests/thermal_identity.rs` replays the records of the converted
goldens through the current print path and holds them, and each golden's
page, to those records (story E4-16), and `tests/dither_copies.rs` checks
that this crate's `v5::raster` and mb-printer-core's `raster` dither the
render goldens to the same bits. The names are recorded in
`docs/studio-sdk-names.md`.

The `v5` feature adds the `v5` module: the v5 document code the editor opens,
renders, exports and prints today, which story E2-11 moved here from
mb-printer-core with its tests (`tests/v5_*.rs`) and fixtures
(`fixtures/v4`, `v5`, `template`, `wasm` and `materialize`, and the
`schema/mb-label-*` files). It keeps its own copies of `raster.rs`, whose
dithering ends the render, and of the document limits; a render reaches the
printer side as a packed mono page. `import-pdf` adds `v5::pdf_import` and
hayro. The v5 tests build only with their feature, so run them with
`cargo test -p mb-studio-render --all-features`.

The PDF import (`import::pdf`) holds a PDF to limits on its bytes, pages and
rendered pixels, but nothing bounds the memory or the time reading it takes
natively: hayro bounds neither the bytes a stream inflates to nor the size
of an image a page embeds (story E3-51). The PDF module of `mb-studio-wasm`
bounds both in WebAssembly. A native caller that takes untrusted PDFs runs
the import in a child process with a memory limit, such as `RLIMIT_AS` on
Linux, and a timeout, and kills it past them.

The `template` module, with `model` or `v5`, holds the template expressions
every document version shares (story E3-03): the evaluator, which `v5`
re-exports as `v5::template`, and, with `model`, the v6 functions that
replace mb-studio's TypeScript ones: `materialize` fills a copy of a
document with one record after `resolve_record` has computed its derived
columns, and reads the record's copies (`quantity`), and `fields` lists the
fields the document's expressions read (`placeholder_fields`).
`tests/template_v6.rs` holds them to what the TypeScript gives, recorded in
`fixtures/template/v6-documents.json` by
`scripts/generate_template_v6_fixture.ts`. Paragraph settings, which the
TypeScript's v4 model does not have, follow their paragraphs in the copy:
the lines that the line feeds of a value add take the settings of the
paragraph that holds the expression, the paragraphs after it keep their
own, the settings of a paragraph that an expression's own line feeds join
to the one before are dropped, and paragraphs at the end that set nothing
get no entry. The settings count against the copy's 128 MiB, at the
length of their JSON.

The `text-layout` feature adds parley 0.14 for the text layout of epic E4,
without parley's system font discovery and without its dictionaries for
complex scripts (Latin, Greek and Cyrillic in 1.0). The workspace takes
parley from the MakersBrain fork, which carries the soft hyphen fixes the
editor needs (linebender/parley#999 and a fix on top of it, story E4-01);
`tests/soft_hyphen.rs` holds them and fails without the fork. `cargo
package` drops the workspace's `[patch]`, so the `.crate` archive resolves
crates.io's parley and has no text layout: `build.rs` turns the feature into
a compile error that names the fork in the archive and in any workspace but
this one, which `.cargo/config.toml` names; cargo reads that file only when
it runs inside the checkout. The archive leaves out the files
only `text-layout` compiles (`src/layout/`, `tests/soft_hyphen.rs`,
`tests/layout.rs` and their data), and CI and the release test it with
every other feature. When a parley release carries both fixes, the crate
depends on it and the archive has text layout again.

The `layout` module, with `text-layout`, lays out a v6 story with parley
(story E4-09). `layout::TextEngine::lay_out` takes the story, with the
record's values in place, the document's fonts, where their bytes are (the
resource store, else the document's own `dataBase64`) and the frame's
width, and returns each paragraph's lines, clusters and glyphs in
micrometres: per line its UTF-8 and UTF-16 range, box, baseline, x, width
and justified word spacing, and why it ends (a soft hyphen's U+2010,
U+002D or nothing); per cluster, in visual order, its range, x, advance and
flags (right to left, space, word start, end of a wrapped line, ligature
continuation, missing). Paragraphs are split at line feeds and keep their
own `align` and `lineHeight` over the defaults'; lines break as the canvas
breaks them (`overflow-wrap: anywhere`), two or more soft hyphens count as
one, and a character its run's face lacks draws that face's `.notdef`, with
no fallback across fonts; a font collection lays out as its first face
alone, as v5 draws it. A document's own `dataBase64` must have its
resource's hash (`resource.hash_mismatch`), and a WOFF or WOFF2 file whose
headers claim more than 50 MiB is refused before wuff decompresses it
(`layout.font_too_large`); the WOFF header check lives in `src/woff.rs`,
where v5 can call it too. Each engine caches paragraph layouts, at most
4096 paragraphs and about 16 MiB, under a key of the paragraph's text, its
runs' faces, sizes and letter spacing, its settings, the width and the
scale, so a keystroke lays out one paragraph. `layout::layout_frame` lays
a story in the built-in bitmap face out in whole dots at the frame's dpi
(`layout.bitmap_no_dpi` without one), as v5 lays it out (story E4-11), by
the rules `src/bitmap.rs` shares with v5's renderer and the scene, outside
`src/layout/` so that v5 and the archive build without the layout. Each
piece of such a story carries its cells as the scene draws them, the dot,
its x and its line's baseline in whole dots, the scale, advance, slant,
underline and each character's 8 by 8 bits from font8x8, which
`text-layout` therefore brings too (`TextPiece::bitmap`, story E4-14). A
story that mixes the face with an outline face is laid out by parley as
one story, each run in the face boxes of whole cells on whole dots at the
frame's dpi (story E4-51, `src/layout/mixed.rs`), which reads the line
break opportunities of `parley_engine`, the parley fork's own analysis.

The `pdf` feature adds krilla 0.8.2 for the PDF backend of epic E4, without
krilla's own text shaping and with its raster images (spike S4). With
`model` and `v5`, `backend::pdf` writes each `PageScene` as one vector PDF
page at its physical size, its media and bleed boxes at the bleed and its
trim box at the page (story E4-23): `write_pdf` for a list of scenes, or a
`PdfWriter` a page at a time. Each element is composited once at its alpha,
paints are shadings and tiling patterns, each image is embedded once
however often it is drawn (a JPEG passed through, a PNG without loss) and
clipped to its crop, bitmap text is filled as its dots, and glyph runs as
their outlines until story E4-24 writes text. The output is deterministic:
no creation date unless one is given, and an id from the content. The
workspace takes krilla from the MakersBrain fork, which adds
`Surface::push_overprint(fill, stroke)`, ended with `pop`, so that a spot
colour such as a cut line, white ink or varnish overprints the inks under
it instead of knocking them out (story E4-02). The fork has no test of its
own: `tests/separations.rs` writes a page with a process fill, a spot fill
and a spot line that overprint it, and a spot fill that knocks it out, and
reads back Ghostscript's `tiffsep` plates. The `.crate` archive is as for
parley: it resolves crates.io's krilla, which has no overprint switch, so
`build.rs` turns `pdf` into a compile error that names the fork there, the
archive leaves out the files only `pdf` compiles (`src/backend/pdf`,
`tests/pdf_pages.rs` and `tests/separations.rs`), and CI and the release
test it without `pdf`. When a krilla release can set overprint, the crate
depends on it and the archive has PDF export again; if upstream has not
taken the change by the end of E4, the fork stays and is reviewed at E6b.

With `model` and `v5`, and no fork, `backend::svg` writes a `PageScene` as
one SVG of the page, sized in millimetres, as editable vectors (story
E4-29): `write_svg`, with `SvgSources` naming the document, the resource
store, the text engine whose faces the glyph runs are drawn from (with
`text-layout`) and the template page whose expressions the codes keep.
Shapes are the SVG elements of their kinds, gradients and patterns are in
`userSpaceOnUse` units at the scene's points, each element's group carries
its alpha as `opacity`, images are data URLs of their PNG or JPEG bytes seen
through a nested viewport over their crop, in a group clipped to the same
box for Inkscape, which does not clip the viewport, a round trim is not
clipped, so the bleed shows as in the PDF, a placed SVG is written as the
scene holds it, never as its own markup, and each QR code and barcode
carries the `data-mb` markers mb-studio's import reads back. Bitmap text is
its dots and glyph runs their outlines until story E4-30. The archive keeps
the module; without `text-layout` it cannot write a page with a glyph run.

The `scene` module, with `model` and `v5`, builds the scene of one page of
a v6 document through an output profile (story E4-04):
`scene::build_page` returns a `PageScene`, the page's items in paint order
in micrometres, one group per element, which every backend composites once
at the element's alpha, its opacity multiplied down its groups, with paints
resolved: what the backends of E4 are to draw. Every shape kind has the
geometry mb-studio's canvas draws (story E4-05), and `Shape::outline` gives
the path every backend fills and strokes, with each outline's
`Stroke::miter_limit`. An image keeps its crop exactly, in its own pixels,
and its fit as written, and a placed SVG becomes vector items from its usvg
tree (story E4-07); `scene::ImageCache` decodes each image once per
resource hash for the backends that draw its pixels. A text frame in the
built-in bitmap face is drawn as `BitmapText` cells on the scene's dots,
whose `rectangles` are the dots v5 prints for it (story E4-11); in a scene
without a dpi, on the dots of the document's default profile, else its
first thermal profile, else 300 dpi (decision 20 of the E4 stories). The
module documentation says how a page becomes a scene and what it does not
draw yet. `fixtures/scene/` holds the scenes of the converted goldens
(`corpus`), of `fixtures/v6/valid` (`valid`) and of the shape sampler,
`fixtures/v6/sampler` (`sampler`), which `tests/scene_corpus.rs`,
`tests/scene.rs` and `tests/scene_shapes.rs` compare; `UPDATE_SCENES=1`
writes them again. The archive
leaves out the corpus test and its scenes, since the goldens live in
`tools/convert-v5`, outside the crate.

It builds for native Rust and `wasm32-unknown-unknown`. `validate` checks
the schema with an interpreter of its own, written for the keywords the v6
schema uses, so the wasm32 build validates exactly as the native one without
the `jsonschema` crate. The `schema` feature, native only, adds
`jsonschema` and `model::conforms_with_jsonschema`, the reference that
`tests/agreement.rs` holds the interpreter to; on wasm32 it adds nothing.
`validate` uses the interpreter whatever the features, so a document gets
the same answer everywhere.

Its tests check the v6 schema and fixtures (`tests/schema.rs`) and the
converted v5 labels of `fixtures/v6/converted/` (`tests/converted.rs`), and
hold the reference reader of the `.mbs` package contract,
`schema/studio-package.md` (`tests/package_contract.rs`), whose fixtures
`examples/write_package_fixtures.rs` writes.

The PDF tests check their files with Ghostscript, poppler's tools and qpdf,
programs they find on `PATH` through `tests/pdf_support` (story E4-47);
`tests/pdf_tools.rs` runs each of them on a page written by hand, and
`tests/separations.rs`, with `pdf`, reads the plates of a page krilla
writes. `tests/pdf_pages.rs`, with `pdf` and `text-layout`, checks every
page of the corpus through `backend::pdf` with `qpdf --check` and `pdfinfo
-box`, and holds poppler's render of it to a render of its scene that the
test writes as SVG for resvg, until story E4-18's raster backend exists;
it checks the images a PDF embeds with `pdfimages`. `tests/svg_pages.rs`,
with `pdf` and `text-layout`, holds resvg's render of every corpus page
through `backend::svg` to poppler's render of the PDF backend's page, and
checks that no SVG holds a script, a reference outside the file or a placed
SVG's markup, and that today's reader of an exported code, written out
again in `tests/svg_pages/reader.rs`, reads each code back (story E4-29);
where Inkscape is on `PATH`, it holds Inkscape's render of the pages to
poppler's too, skipped without it unless `MB_STUDIO_REQUIRE_INKSCAPE` is
set. `tests/scene_bitmap.rs`
holds poppler's render of bitmap text, without anti-aliasing, to the dots
v5 prints (decision 19 of the E4 stories). A test
without a tool it needs skips, naming the `nix shell` command that provides
it, and fails instead when `MB_STUDIO_REQUIRE_PDF_TOOLS` is set to any value
except empty or `0`, as CI sets it; the repository's README gives the command
("Building and testing").

Licensed under AGPL-3.0-or-later; see `LICENSE` at the repository root.
