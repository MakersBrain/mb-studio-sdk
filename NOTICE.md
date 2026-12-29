<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Notices

Copyright 2026 Makers' Brain contributors.

This SDK is licensed under AGPL-3.0-or-later. The complete license is in
`LICENSE`; the `mb-studio-render` crate archive and the
`@makersbrain/studio-sdk` npm tarball include it, and every GitHub release
attaches it beside them. Nothing is published to a registry
(`VERSIONING.md`).

The label documents, golden outputs and plan records in `fixtures/` are this
SDK's own and are under its licence, apart from the font data below. The
WebAssembly goldens in `fixtures/wasm/` record this SDK's rendered output. The
E2-02 plan records in `fixtures/thermal-plan/` are written by
`crates/mb-studio-render/tests/thermal_plan.rs`, which plans the rendered
pages with mb-printer-core, the AGPL-3.0-or-later printer SDK that the tests
use as a dev-dependency. No fixture here was captured from the Python
reference implementation of the printer protocols; those protocol fixtures
stay in mb-printer-sdk. The PDF import fixtures in `fixtures/pdf-import/` are
this SDK's own too: `vector-a4.pdf` is written by its script there, with
base-14 font names and no embedded font data, and `render-goldens.pdf` is this
SDK's PDF export of `fixtures/wasm/render-goldens.json` (see its `README.md`).

The Studio v6 fixtures in `fixtures/v6/` (mirrored in
`crates/mb-studio-render/fixtures/v6/`) embed a printable-ASCII subset of
DejaVu Sans 2.37 as base64 data, and the package fixture
`fixtures/package/valid/leaflet-a5.mbs` (mirrored in
`crates/mb-studio-render/fixtures/package/`) holds the same subset as a
resource. DejaVu Sans is under the Bitstream Vera Fonts
licence and the Arev Fonts licence (Tavmjong Bah), with the DejaVu changes in
the public domain; the subset keeps the font's copyright and licence strings.
The soft hyphen test's faces, `crates/mb-studio-render/tests/soft_hyphen/`,
are subsets of DejaVu Sans 2.37 Book and Bold to the characters of its corpus,
under the same licences, with their text in `DejaVu-LICENSE.txt` beside them;
the crate archive leaves them out. The layout test's faces,
`crates/mb-studio-render/fixtures/layout/fonts/`, are subsets of the same two
faces, some wrapped as WOFF, WOFF2 or a font collection, under the same
licences, with their text in `DejaVu-LICENSE.txt` beside them and how they
were made in `fixtures/layout/README.md`; the crate archive leaves them out
too. The PDF text test, `crates/mb-studio-render/tests/pdf_text.rs` (story
E4-24), changes copies of the Book and Bold subsets in memory while it runs:
their embedding permissions (the OS/2 table's `fsType`), to hold the PDF
backend to each permission, and the version of the Book subset's `post`
table, or a `post` table it adds in place of it, to hold the backend to a
face it cannot subset, each with its checksums. No changed font is
committed or shipped. DejaVu's licence, whose whole text is in
`DejaVu-LICENSE.txt`, is the Bitstream Vera Fonts licence, the Arev Fonts
licence and the DejaVu changes in the public domain; both licences let a
font be changed, and ask that a changed font be renamed: the copies keep
DejaVu's names, which hold neither "Bitstream" nor "Vera", as the Bitstream
Vera licence asks, nor "Tavmjong Bah" nor "Arev", as the Arev Fonts licence
asks.

Third-party components retain their own copyrights and licenses. The generated
inventory is in `THIRD_PARTY_LICENSES.md`; release artifacts additionally include
an SPDX JSON SBOM. Current dependencies declare permissive or weak-copyleft
licenses compatible with distribution of this AGPL work. No dependency license
is relicensed by this notice.

The WebAssembly packages are built with wasm-bindgen-cli 0.2.127 (MIT OR
Apache-2.0) and binaryen 129's wasm-opt (Apache-2.0), which
`scripts/build_wasm_packages.sh` installs into `.tools/`. They are build tools
that run in development and CI only; neither is shipped in a package.
