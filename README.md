<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Makers' Brain Studio SDK

The document side of Makers' Brain: the Studio v6 document model and the v5
label documents the editor prints today, their validation, templates,
rendering, exports and PDF import, for Rust and, through WebAssembly, for
browsers and Node. Printers, their protocols and their transports live in
[mb-printer-sdk](https://github.com/MakersBrain/mb-printer-sdk); the two SDKs
never depend on each other (`docs/studio-sdk-names.md`).

- `crates/mb-studio-render` holds the v6 Studio document model and, behind its
  `v5` and `import-pdf` features, the v5 document code: documents, templates,
  rendering, exports, sheets, La Poste extraction and PDF import. Its default
  feature `model` builds the v6 types, validation and limits alone. Its
  `text-layout` feature adds parley and its `pdf` feature krilla, which the
  workspace takes from MakersBrain forks, so the crate's `.crate` archive
  cannot build either (see its [README](crates/mb-studio-render/README.md)).
  Its schema
  is [`schema/studio-v6.schema.json`](schema/studio-v6.schema.json), described
  in [`schema/studio-v6.md`](schema/studio-v6.md), with fixtures in
  [`fixtures/v6/`](fixtures/v6/); the `.mbs` package that carries a v6
  document is described in [`schema/studio-package.md`](schema/studio-package.md),
  with fixtures in [`fixtures/package/`](fixtures/package/).
- `crates/mb-studio-wasm` makes the two WebAssembly modules of the npm
  package `@makersbrain/studio-sdk`: the Studio module and, from its
  `import-pdf` feature, the PDF module, `@makersbrain/studio-sdk/pdf` (see its
  [README](crates/mb-studio-wasm/README.md)). The API they offer the editor is
  in [`docs/engine-api.md`](docs/engine-api.md).
- `tools/convert-v5` is the one-time converter of v5 label files to v6. It is
  not published and is deleted once the team's files are converted.
- `tools/generate-types` writes the Rust types of the v6 schema into
  `mb-studio-render` (`cargo run --manifest-path tools/generate-types/Cargo.toml`).
  It is a Cargo workspace of its own, with its own `Cargo.lock`, so its typify
  dependencies change nothing in the crates the SDK ships.

`schema/` and the fixture folders `v4`, `v5`, `v6`, `package`, `template` and
`wasm` are mirrored in `crates/mb-studio-render`, whose tests read the
copies; keep both in step. `fixtures/thermal-plan/` and
`fixtures/pdf-import/` have no copy: the tests read them at the root.

Nothing here is published to crates.io (`publish = false`) or npm (the package
is private). A `v<version>` tag makes a GitHub release with the
`mb-studio-render` crate archive and the npm tarball;
[`VERSIONING.md`](VERSIONING.md) gives the version policy and
[`CHANGELOG.md`](CHANGELOG.md) the changes.

## Tests and mb-printer-core

Some tests check what the documents become on a printer: the printer models
and media presets of the fixtures against mb-printer-core's catalogue, the
head fitting of rendered pages, the planned bytes of the E2-02 document
records in `fixtures/thermal-plan/` and the two copies of the dithering. They
use mb-printer-core as a dev-dependency only, at a git revision of
mb-printer-sdk's `main`, named in `crates/mb-studio-render/Cargo.toml` and
`tools/convert-v5/Cargo.toml`. No crate of this repository depends on a
printer crate otherwise.

## Building and testing

The toolchain is pinned in `rust-toolchain.toml`.

```sh
cargo test --workspace --all-features --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
python3 scripts/generate_schema_projection.py --check
python3 scripts/check_research_boundary.py
python3 scripts/check_crate_boundary.py
python3 scripts/check_printer_core_revision.py
python3 scripts/check_wasm_bindgen_version.py
python3 scripts/generate_dependency_inventory.py
python3 -m unittest discover -s scripts -p 'test_*.py'
```

`check_crate_boundary.py` fails if a crate depends on an `mb-printer-*` crate
other than as a dev-dependency; `check_printer_core_revision.py` asks GitHub
whether the mb-printer-core revision of `Cargo.lock` is on mb-printer-sdk
`main` (set `GITHUB_TOKEN` if the anonymous rate limit runs out).
`.github/workflows/ci.yml` runs all of these on every pull request and on
`main`; its required checks are `rust-and-packages` and `npm-wasm-runtime`.

The PDF tests check the files they write with Ghostscript (`gs`), poppler's
`pdfinfo`, `pdffonts`, `pdftotext`, `pdftoppm` and `pdfimages`, and `qpdf`,
which they find on `PATH`. Where they are not installed, run the tests with
them from nixpkgs, without installing them anywhere permanent:

```sh
nix shell nixpkgs#ghostscript nixpkgs#poppler-utils nixpkgs#qpdf -c cargo test --workspace --all-features --locked
```

A PDF test that cannot find a tool skips and writes a line that names this
command; with `MB_STUDIO_REQUIRE_PDF_TOOLS` set to any value except empty or
`0` it fails instead. CI's `rust-tests` job installs the Ubuntu packages `ghostscript`,
`poppler-utils` and `qpdf` and sets the variable, so there a PDF test never
skips. A test asks for its tools through
`crates/mb-studio-render/tests/pdf_support`, and `tests/pdf_tools.rs` runs
each tool on a page written by hand; `tests/separations.rs` reads back the
plates of a page that krilla writes with the fork's overprint switch.

The npm package is built and tested from its folder:

```sh
cd crates/mb-studio-wasm
npm ci
npm run build              # scripts/build_wasm_packages.sh mb-studio-wasm
python3 ../../scripts/check_wasm_size.py
npm run test:schema
npm run test:wasm-node
npm run test:wasm-browser  # headless Chromium; CHROMIUM_BIN names it
```

`npm run build` installs wasm-bindgen-cli and binaryen's `wasm-opt` into the
git-ignored `.tools/` when they are missing. With `MB_PRINTER_SDK_NODE` set to
the Node bindings of a printer package built in mb-printer-sdk,
`npm run test:wasm-node` also plans every E2-02 document record from the
pages of this module in that printer module, as the editor prints.

`npm run build` prints the raw and brotli size of every module of `pkg/web`
and writes them to `target/wasm-sizes.json`. `scripts/check_wasm_size.py`
reads that file and fails when a module is over a ceiling of
`scripts/wasm-size-ceilings.json`, or when the build wrote a module that has no
ceiling; it warns when the Studio module passes 2 MB brotli, spike S3's trigger
for a small inline module. CI runs it after the build in `npm-wasm-runtime`,
where a warning shows as an annotation. A change that moves a module records
its new sizes in its pull request, and one that needs a higher ceiling changes
the file and says why. Sizes from a local build differ a little from CI's (CI's
modules are about 490 bytes larger raw), and the Studio module records the
commit it is built from, so its brotli size moves by up to about 1.5 KB from
one commit to the next.

`THIRD_PARTY_LICENSES.md` lists every dependency and its licence; regenerate it
with `scripts/generate_dependency_inventory.py` when a dependency changes.

## History

The code came from mb-printer-sdk with its history, extracted with
`git filter-repo` from mb-printer-sdk `main` at `fb3c2e7`; the commits up to
the extraction are mb-printer-sdk's, and their pull request references name
`MakersBrain/mb-printer-sdk`. [`docs/extraction/`](docs/extraction/) records
the paths kept and how the messages were rewritten.

## Licence

AGPL-3.0-or-later; see [`LICENSE`](LICENSE) and [`NOTICE.md`](NOTICE.md).
