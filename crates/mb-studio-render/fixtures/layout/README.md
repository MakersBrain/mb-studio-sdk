<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Layout test data

The data of `tests/layout.rs` (story E4-09), which the crate archive leaves
out with the test: it needs the `text-layout` feature, which builds only
with the MakersBrain fork of parley.

## Faces

`fonts/` holds DejaVu Sans 2.37, Book and Bold, from spike S2's
`spikes/s2/fonts/` (mb-printer-sdk, branch `spike/s2-text-layout`,
`3398782`), subset with fontTools 4.61.1:

- `dejavu-sans-400.ttf` and `dejavu-sans-700.ttf`: the 95 characters of
  S2's four frame sets and of `tests/soft_hyphen/frames.json` (without the
  line feed), printable ASCII, U+00A0 to U+00FF, the Greek letters with
  their tonos (U+0384 to U+03CE), the Cyrillic U+0400 to U+045F, and
  U+0152, U+0153, U+034F, U+2010, U+2011, U+2019, U+201C, U+201D, U+2026,
  U+202F and U+20AC: 371 characters;
- `dejavu-sans-no-u2010.ttf`: the Book face with only the space, `a` to
  `z`, U+002D and U+00AD, so a soft hyphen draws U+002D; `.woff` and
  `.woff2` are the same face wrapped by fontTools (`--flavor`);
- `dejavu-sans-no-hyphens.ttf`: the same without U+002D, so a soft hyphen
  draws nothing, and Greek is missing;
- `dejavu-sans-no-space.ttf`: the Book face with only `0` to `9`, `A` to
  `Z`, `a` to `z`, U+002C, U+002E and U+003B: without a space, a word
  joiner (U+2060) or a left-to-right mark (U+200E), so that it shapes the
  word joiner and the mark that story E4-51's layout adds into the
  character beside them (`tests/layout_mixed.rs`);
- `dejavu-sans-collection.ttc`: a font collection of
  `dejavu-sans-no-u2010.ttf` and of the Book face with only the space and
  `A` to `Z`, so that a capital is missing from the first face alone
  (`fonttools ttLib -o dejavu-sans-collection.ttc <the two faces>`).

```sh
pyftsubset dejavu-sans-$w.ttf --unicodes=<the characters> \
  --layout-features='*' --name-IDs='*' --name-languages='*' \
  --notdef-outline --notdef-glyph --no-hinting --output-file=<face>
```

Every glyph that the frames reach keeps its outline, advance, kerning and
ligatures: S2's own engine gives the same lines for its four frame sets
with these subsets as with its faces. The faces keep their copyright and
licence strings; DejaVu Sans is under the Bitstream Vera Fonts licence and
the Arev Fonts licence, with the DejaVu changes in the public domain
(`fonts/DejaVu-LICENSE.txt`).

`tests/pdf_text.rs` (story E4-24) reads `dejavu-sans-400.ttf` and
`dejavu-sans-700.ttf`, whose OS/2 `fsType` is 0, and changes the `fsType` of
copies in memory, with the table's checksum and the face's checksum
adjustment, to 2, 4, 8, 0x0102 and 0x0200: no changed face is written here.
The licence lets a changed font keep a name without "Bitstream" or "Vera",
as DejaVu's is.

## S2's 200 frames

- `s2/frames-200.json` is S2's `spikes/s2/data/frames-200.json`, and
  `s2/lines-s2.json` its `spikes/s2/data/lines-parley-200.json`, the lines
  S2's parley engine (`spikes/s2/textlayout/src/parley_impl.rs`) gave with
  crates.io's parley 0.14.0, both unchanged from the same commit. Sizes,
  widths and letter spacing are micrometres; `font` 0 is the Book face and
  1 the Bold. S2's lines are character offsets.
- `s2/lines.json` holds the lines of E4-09's engine for each frame, one
  frame per line, as the test lays them out: S2's frames as v6 stories,
  wrapped in word-wrap frames, unwrapped in no-wrap frames, and in
  shrink-to-fit frames unwrapped at S2's closed-form scale. Ranges are
  UTF-16 offsets of the story's text, and lengths `f32` micrometres:
  `naturalWidth` is S2's width, `width` the line's width in the frame
  (justification included), `top`, `height` and `baseline` the line box.
- `s2/diff.json` lists each value of `lines.json` that differs from S2's
  lines, which the test recomputes and compares; `[]` when none does.
- `s2/frames-keystroke.json` is S2's `spikes/s2/data/frames-keystroke.json`,
  unchanged from the same commit: 30 states of one justified 110 by 150 mm
  frame as its story is typed, the keystroke set on which
  `scripts/perf_measure_text.mjs` times the Studio module's `measureText`
  in Chromium (story E4-14), with the 45 shrink-to-fit frames of
  `s2/frames-200.json`. No test reads it.

`UPDATE_LAYOUT=1 cargo test -p mb-studio-render --features text-layout
--test layout` rewrites `lines.json` and `diff.json`.

### The recorded diff

S2 laid the frames out with parley 0.14.0 (`030e8f7`); the fork is 0.14.0
plus the commits up to `29fd529`. S2's own engine, built against the fork
with nothing else changed, gives byte-identical lines for all 200 frames
(and for S2's keystroke and fixture sets; of its stress set only the
`soft-hyphens` frame's widths move, by the hyphen that both S2's
workaround and the fork's #999 then add). So no commit between `v0.14.0`
and `29fd529` changes a line of the 200 frames, and none is listed.

E4-09's lines differ from S2's only by E4-09's own rules. All 200 frames
keep S2's line ranges, widths and shrink-to-fit scales, bit for bit. The
heights of 34 word-wrap frames of 6 to 18 lines differ, by at most
0.0234 um (`diff.json`). Each line's height is the one S2's parley gave,
bit for bit: E4-09 places lines itself, as v5 does and the schema's
`lineHeight` describes (each line the largest size on it times the line
height), and sums their `f32` heights in its own order, where S2 read
parley's `Layout::height`; the totals differ by that order alone.
One-line frames, and so every shrink-to-fit scale, are unchanged.

`diff.json` records no line's x, since S2's lines have none. Against the
x that S2's engine gives an unwrapped line (centred or right-aligned in
the box by its own arithmetic):

- the 8 lines of no-wrap frames wider than their box (labels 33, 51, 53,
  62, 113, 140, 141 and 152) start at 0, at the box's left edge, as CSS
  and so the canvas start-align an overflowing line; S2, like v5, centred
  or right-aligned them, to the left of the box;
- 5 lines of shrink-to-fit frames, which the closed-form scale makes
  0.001 to 0.004 um wider than the box (labels 0, 92, 93, 101 and 131),
  start at 0 rather than at -0.004 to -0.001 um, for the same reason;
- 14 other centred or right-aligned lines, whose x E4-09 takes from
  parley, differ from S2's arithmetic by at most 0.004 um in `f32`.

## Text frames

The data of `tests/layout_frame.rs` (story E4-10), the frames that
`layout::layout_frame` lays a story out in.

- `frames/document.json` is a valid v6 document (package container) of one
  210 x 120 mm page with 20 text frames, each with its own story in the
  two faces above: every overflow mode at every vertical alignment (frame
  ids `<overflow>-<verticalAlign>`, such as `clip-middle`), with three
  lines of runs in the no-wrap, clip and shrink-to-fit frames, a justified
  sentence in the word-wrap frames and the auto-height frames (these with
  a 1.5 mm inset), and five more: `shrink-to-fit-fits`, which fits at
  1000; `word-wrap-inset`, with a 2 mm inset; `clip-inset-past-middle`
  and `word-wrap-inset-past-middle`, whose 4 mm inset is more than half
  their 6 mm width, so their content box is 0 wide; and
  `shrink-to-fit-height`, "Mug" at 4 mm with a line height of 1200 in a
  30 x 4 mm frame, bound by its height, which fits at 1000 because one
  line fits by its size, not its 4.8 mm line box (decision 16 of the E4
  stories).
- `frames/layouts.json` holds each frame's layout, one frame per line, in
  page order: its content box (`[x, y, width, height]` from the frame's
  top-left corner), the `top` of its first line in the content box, the
  frame's drawn height, whether it is clipped, how many lines it keeps and
  drops, the layouts it made, the `TextMetrics` the editor receives
  (`lines` with UTF-16 offsets, `height`, `overflows` and `scale`), and
  every line of the story with `kept`, its `x`, `baseline` (from the
  content box's top, alignment included), `height`, `width` and
  `naturalWidth`. Lengths are `f32` micrometres.

`UPDATE_LAYOUT=1 cargo test -p mb-studio-render --features text-layout
--test layout_frame` rewrites `layouts.json`.

### Scene fixtures

Story E4-12 draws the page of `document.json` with `scene::build_page`,
its faces from the store, and `fixtures/scene/frames/document.json` holds
its scene, as the other scene fixtures are held (`tests/scene_text.rs`;
`UPDATE_SCENES=1` writes it again). Each frame's glyph runs are the kept
lines of `layouts.json`, at the frame's position plus the content box's
offset and the line's `x` and `baseline`, which the test checks; the frame
is clipped to its box where `clipped` is true, and an auto-height frame is
drawn `frameHeight` tall, below its box. A change to a frame's layout
shows in `layouts.json` first, and in the scene fixture only through it.

### Shrink-to-fit against v5

A shrink-to-fit story fits its content box (decision 16 of the E4
stories) when every line is as narrow as the box, no line after the first
has its baseline below it, and its text height is as short as it: from
the top of the first line's text to the lowest bottom of any line's text,
a line's text being its largest size tall and centred in its line box.
One line so fits by its size, as v5's `text_embedded` and the canvas fit
it; v5's text with runs (`runs.rs`) fits whole line boxes instead.

`frames/shrink-v5.json` compares E4-10's scale with v5's dot stepping on
S2's 45 shrink-to-fit frames (from `s2/frames-200.json`), one frame per
line, as the unit test `layout::shrink_v5` (feature `v5` too) computes
them: the frame's box and size; E4-10's permille, size, widest line, story
height and what binds it; v5's start and fitted size in dots at 203 dpi
(`text_embedded`'s loop, which starts at the size in dots or the box's
height if smaller, and steps down one dot while the advance is wider than
the box or the size taller than it), its size in micrometres and what
binds it; S2's closed-form scale; and v5's size over E4-10's. Nine rows
marked `"set": "height"` follow S2's: "Mug" in 30 x 4 mm, "4.50" in 40 x
9 mm and "SALE" in 50 x 10 mm, in DejaVu Sans Book at 1.5 times the box's
height, each at a line height of 1000, 1100 and 1200
(`lineHeightPermille`). The test checks what follows and
`UPDATE_LAYOUT=1` rewrites the file.

- Both shrink the same 24 of S2's frames, each for its width; none binds
  on height in either, and the other 21 fit at 1000 in both.
- The nine frames bound by their height shrink to the box's height in
  both, at every line height: E4-10 at 666 permille, its size 0.999 of
  the box's height, and v5 to the box's height in dots, 1.002 of
  E4-10's, within one dot.
- E4-10's permille is S2's closed-form scale rounded down to a permille
  in every frame (439 for label-0's 0.43937): one line per paragraph, the
  width scales with the size, so the bisection lands on the closed form.
- v5's size is smaller by less than one dot (125 um at 203 dpi) where it
  shrinks, 0.93 to 0.999 of E4-10's (median 0.986), because v5 rounds the
  size down to whole dots and E4-10 to a permille. The ratio is lowest
  where the fitted size is smallest: label-91 fits at 12 dots, 1501.5 um,
  against 1614.4 um at 220 permille, a dot being 8 % of the size there.
  Where both fit at 1000, v5's size differs only by its rounding of the
  size to whole dots, 0.987 to 1.006.

v5 measures with rustybuzz advances rounded to dots and E4-10 with
parley's in `f32`; on these frames that moves no frame across a dot.

Each of these frames is one paragraph without runs. v5 draws a text
without runs on one line in every mode that does not wrap, its line feeds
included (`text_embedded`), where E4-10 lays out one line per paragraph,
as the canvas does and v5 does a text with runs; no corpus frame has such
a text, and the difference belongs on story E4-22's re-baseline list.

### Timing

`five_thousand_words_shrink_into_an_a6_frame` shrinks 5,000 words into an
A6 frame (105 x 148 mm, justified, 4 mm DejaVu Sans) and prints the times
of five runs from an empty engine; only a release build checks that the
median of the 50-paragraph story is under 50 ms. The same words as one paragraph
are one line of 33,000 characters, which shrinks to 1 permille in 11
layouts that each shape the whole line again, and are only printed.
