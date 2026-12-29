<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Text along a path

The data of `tests/scene_text_path.rs` (story E4-13), which the crate
archive leaves out with the test: it needs the `text-layout` feature, which
builds only with the MakersBrain fork of parley.

- `document.json`: a package's document of one page, 200 by 200 mm, of
  nine text frames, each set along a path element of its own. Its faces are
  `fixtures/layout/fonts/dejavu-sans-400.ttf` and `dejavu-sans-700.ttf`,
  which the test puts in the resource store. The frames: a quadratic arch
  in two runs, Bold at 6 mm and Book at 4 mm, from 5 percent; a closed
  circle of four cubic curves from 90 percent, past whose end 25 of its 30
  characters lie; a polyline with two corners; two subpaths; an S curve
  with 0.5 mm of letter spacing; a slanted line, off its box's middle,
  turned by 30 degrees about the box's centre, whose frame is turned by
  45, which the text ignores; a cubic curve running right to left, so
  upside down; a centred story of three paragraphs with a tab, a carriage
  return and a line separator, laid out as one line from the start, each
  of those a space as Chromium lays it out; and an arch of the ligatures
  `ffi`, `fl` and `ff`.
- `chromium.html`: sets each frame as an SVG `<textPath>` along its path,
  `startOffset` the frame's offset in percent as mb-studio's canvas sets
  it, a `<tspan>` per run in its face, size and letter spacing with
  `white-space: pre` as mb-studio's SVG export sets it, its text as the
  story holds it, and reads where Chromium places each character
  (`getStartPositionOfChar`, `getEndPositionOfChar`, `getRotationOfChar`)
  and each path's `getTotalLength`. The SVG's user unit is the micrometre,
  one CSS pixel each, so that Chromium lays the text out at its size in
  thousands of pixels, where its advances are the face's: at a few pixels,
  a millimetre each, it rounds them (`AB` in Book at 4 mm measures
  5.5 mm, against the face's 5.4805).
- `chromium.json`: what `chromium.html` read in headless Chromium
  156.0.8078.47, written by `scripts/generate_text_path_fixture.sh`
  (`CHROMIUM_BIN` names the browser): per frame, its path's length and,
  per UTF-16 code unit of its story, the start and end of its character on
  its baseline and its rotation in degrees, in micrometres from the page's
  corner, rounded to 0.1 nm; `null` where Chromium hides a character past
  the path's end, which it reports at (0, 0). A ligature's later
  characters share its rotation, their starts spread along its advance.

The test holds the scene to it: each glyph's origin within 1 µm of the
start Chromium gives its character, its rotation within 0.01 degrees, the
characters Chromium hides left out, and each path's length within 1 µm of
Chromium's. On this data the scene lies at most 0.19 µm and 0.0008 degrees
from Chromium. The test also holds every glyph to a walk of its own, each
segment flattened into 65,536 chords: the middle of each character within
1 µm of the point at its distance along the path, at most 0.0007 µm here,
and its rotation within 0.01 degrees of the chord's direction.

## The comparison the raster backend needs

Story E4-13's browser criterion, the raster of a frame along a path at
4 px/mm within E4-37's tolerance of the canvas's, needs E4-18's raster
backend and E4-37's test, neither of which exists yet. When they land, the
comparison is of this page, or of each of its frames, drawn by E4-18 at
4 px/mm against the canvas's SVG of the same page rasterised by Chromium
at 4 px/mm, with E4-37's tolerance and the same faces. For the two to
agree, the canvas has to set text along a path as `chromium.html` does,
which it does not yet (mb-studio's `ui/canvas/ElementLayer.svelte` at
`345221a4`):

- it draws the story's defaults only, where the scene draws each run in
  its face, size, colour, letter spacing, italic and underline, as the SVG
  export does with a `<tspan>` per run;
- it collapses spaces and strips them at the ends, where the scene keeps
  them as the export does with `white-space: pre`;
- it sets a frame in the bitmap face along the path, where the scene sets
  it straight in its frame (E1 decision T8);
- it draws every frame along a path above every element, in a layer of
  its own (`.text-path-layer`, `z-index: 1`), where the scene draws it in
  the document's order;
- its user unit, now the millimetre, has to be small enough that Chromium
  does not round the advances: the micrometre, as here, or a text scaled
  up by a transform.

Neither the canvas nor the export draws the other control characters as
the scene does: Chromium draws the face's missing glyph for U+0001 and
U+000B, leaves out U+000C and gives U+0085 no advance, where the scene
draws none of them and gives each the advance the text engine gives it.

The canvas and the scene already agree that the frame's own rotation, box,
inset, overflow and vertical alignment play no part, that the path's
rotation turns the text, and that text does not wrap round a closed path.
