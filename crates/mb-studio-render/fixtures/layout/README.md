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
