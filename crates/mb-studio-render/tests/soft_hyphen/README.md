<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Soft hyphen test data

The data of `tests/soft_hyphen.rs` (story E4-01), which the crate archive
leaves out with the test.

- `frames.json` is spike S2's narrow-box corpus, from mb-printer-sdk's branch
  `spike/s2-soft-hyphen` at `ce49ea3`: the `soft-hyphens` frame of
  `spikes/s2/data/frames-stress.json`, then the 32 frames of
  `spikes/s2/data/frames-shy.json`, unchanged, one frame per line. Sizes,
  widths and letter spacing are in micrometres; `font` 0 is DejaVu Sans
  400 and 1 is DejaVu Sans 700.
- `dejavu-sans-400.ttf` and `dejavu-sans-700.ttf` are S2's faces,
  `spikes/s2/fonts/` on the same branch (DejaVu Sans 2.37, Book and Bold),
  subset with fontTools 4.61.1 to 57 characters: the 55 of the corpus
  (without the line feed), U+002D HYPHEN-MINUS and U+2010 HYPHEN:

  ```sh
  pyftsubset dejavu-sans-$w.ttf --unicodes=<those 57 characters> \
    --layout-features='*' --name-IDs='*' --name-languages='*' \
    --notdef-outline --notdef-glyph --no-hinting --output-file=dejavu-sans-$w.ttf
  ```

  Every glyph the corpus reaches keeps its outline, advance, kerning and
  ligatures, so the corpus lays out as with S2's faces. The faces keep their
  copyright and licence strings; DejaVu Sans is under the Bitstream Vera
  Fonts licence and the Arev Fonts licence, with the DejaVu changes in the
  public domain (`DejaVu-LICENSE.txt`).
