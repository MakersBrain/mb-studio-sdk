<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Changelog

All notable changes follow Keep a Changelog; versions follow Semantic
Versioning as `VERSIONING.md` applies it.

## Unreleased

These changes make the first release, 0.1.0.

- mb-studio-sdk was extracted from `MakersBrain/mb-printer-sdk` `main` at
  commit `fb3c2e75cca1dab7671970ac9bef6485986e2df0` with `git filter-repo`,
  history included (story E2-13): the crates `mb-studio-render` and
  `mb-studio-wasm`, the npm package `@makersbrain/studio-sdk`, the tools
  `convert-v5` and `generate-types`, the Studio v6 schema, the `.mbs`
  package contract and the output profile, the v4 and v5 label schemas, and
  their fixtures, the WebAssembly goldens and the E2-02 document records.
  The code, its results and its error texts are those of that commit; the
  changes before it are in mb-printer-sdk's `CHANGELOG.md`, and the pull
  request references of the kept commit messages name
  `MakersBrain/mb-printer-sdk`. `docs/extraction/` records the paths kept
  and the message rewrite.
- The repository is a Cargo workspace of its own (`mb-studio-render`,
  `mb-studio-wasm` and `tools/convert-v5`; `tools/generate-types` stays a
  workspace apart). Its `Cargo.lock` is derived from mb-printer-sdk's, so
  every kept package has the version it had there. No crate depends on a
  crate of mb-printer-sdk: `mb-printer-core` is a dev-dependency only, at a
  git revision of mb-printer-sdk `main`, for the tests that check documents
  against the printer catalogue, the head fitting and the planned bytes.
- The package scripts build and test `@makersbrain/studio-sdk` alone, and
  its `PROVENANCE.json`, `repository`, `homepage` and `bugs` name
  mb-studio-sdk.
- The history check (`scripts/check_research_boundary.py`) allows `.pdf`
  files under `fixtures/` and `crates/*/fixtures/` only and has no protocol
  metadata check; every other banned suffix and the 1,000,000-byte limit
  stay.
- The Studio SDK has its own version line, starting at 0.1.0, one lockstep
  version for `mb-studio-render`, `mb-studio-wasm` and
  `@makersbrain/studio-sdk` (story E2-15). `VERSION` records it, and
  `scripts/check_release_version.sh` checks it against the workspace
  manifest, the package manifest and its lock file, and the tag. A `v*` tag
  runs `.github/workflows/release.yml`, which makes a GitHub release with
  the `mb-studio-render` crate archive, the npm tarball, `SHA256SUMS`, an
  SPDX SBOM and provenance, and publishes to no registry.
- PDF import is a WebAssembly module of its own, the package export
  `@makersbrain/studio-sdk/pdf` (with `/pdf/web` and `/pdf/node`), built from
  `mb-studio-wasm`'s new `import-pdf` feature without its new default feature
  `studio` (story E2-38). `normalizePdf` and `extractLaPostePdf` moved there
  from the Studio module, which exports the other 15 functions, holds no PDF
  reader (hayro) and is 1,124,556 bytes smaller after brotli (774,771
  against 1,899,327). Both functions keep their parameters and error texts
  and return an array of objects with the same fields instead of JSON text,
  the grey pixels as a `Uint8Array` instead of an array of numbers
  (`PdfPage` and `LaPosteStamp`); the pixels are byte for byte the same,
  which `fixtures/pdf-import/records.json` records and the Node and browser
  tests check. A PDF whose results came close to the JSON output limit,
  128 MiB of text, now imports; the pixel limits are unchanged.
- `scripts/test_wasm_browser.sh` passes only when the page reports a pass:
  it matched the pass marker in the page's own script text before, so it
  could not fail.
