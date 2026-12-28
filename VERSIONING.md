<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Versioning and release policy

The Rust crates `mb-studio-render` and `mb-studio-wasm` and the npm package
`@makersbrain/studio-sdk`, which is built from `mb-studio-wasm`, share one
lockstep SemVer version. It is recorded in the workspace manifest
(`[workspace.package]` in `Cargo.toml`, which both crates inherit), in the npm
manifest and lock file (`crates/mb-studio-wasm/package.json` and
`package-lock.json`) and in `VERSION`. `scripts/check_release_version.sh`
fails when they differ, and, given a tag, unless the tag is exactly
`v<version>`; the release workflow runs it before it builds anything. The
`version` field of the JSON that `buildInfo()` returns reports this version.

This version line is the Studio SDK's own and does not follow mb-printer-sdk's:
it starts at 0.1.0, the version the code already carried when it was extracted
from mb-printer-sdk. `tools/convert-v5` shares the workspace version but is a
development tool and is never released. `tools/generate-types` is a workspace
of its own with its own version, outside the lockstep, and is never released
either.

The public contracts are the Rust API of `mb-studio-render` (its `model`,
`v5`, `import-pdf` and `schema` features), the JavaScript exports and types of
`@makersbrain/studio-sdk`, with their results and their errors (the codes,
messages and details of `fixtures/engine-errors.json`), and the
semantics of the v4 and v5 label schemas. While the version is 0.x, as Cargo
and npm read it, a change that breaks one of them raises the minor version and
any other change the patch version. From 1.0.0 on, a breaking change requires
a major version, a backward-compatible addition a minor version, and a fix
that keeps every contract a patch version. Prereleases use standard SemVer
suffixes.

The Studio document v6 schema (`schema/studio-v6.schema.json`, described in
`schema/studio-v6.md`), the `.mbs` package contract
(`schema/studio-package.md`), the output profile
(`schema/studio-output-profile.md`) and their fixtures are contracts that no
Studio release uses yet, so they may change, incompatibly too, in a minor
version until epic E3 of the universal editor plan ships the editor that
reads and writes them. From then on they follow the rules above.

## Releases

A release publishes to no registry. crates.io never receives
`mb-studio-render` or `mb-studio-wasm`: both have `publish = false`
(`docs/studio-sdk-names.md`). `@makersbrain/studio-sdk` is `private` and does
not go to npm either (story E2-15, question 3 of the E2 stories). The
consumers pin commits of this repository, not versions.

Pushing a tag `v<version>` runs `.github/workflows/release.yml`, which checks
the version, runs the Rust and package tests, and attaches to a GitHub
release:

- `mb-studio-render-<version>.crate`, the source archive `cargo package`
  builds, after the archive's own tests pass;
- `makersbrain-studio-sdk-<version>.tgz`, the npm tarball `npm pack` builds
  from the same commit, with the release WebAssembly module;
- `LICENSE`, `CHANGELOG.md`, `VERSIONING.md`, `NOTICE.md` and
  `THIRD_PARTY_LICENSES.md`;
- `mb-studio-sdk.spdx.json`, an SPDX SBOM made by Syft;
- `SHA256SUMS` of all of these, and GitHub artifact provenance for each.

While the workspace takes a dependency from a MakersBrain fork through
`[patch.crates-io]` (parley, story E4-01; krilla, story E4-02), the `.crate`
archive cannot build the features that need the fork, since `cargo package`
drops `[patch]`: the release tests the archive with every feature but
`text-layout` and `pdf`, turning either on in the archive stops the build
with a message that names its fork, and the release notes say so. The npm
tarball is built in the workspace and has the forks' code.

`mb-studio-wasm` has no `.crate` archive: it depends on `mb-studio-render`,
which `publish = false` keeps out of the local registry `cargo package`
resolves dependencies against, so cargo cannot package it. Its release form is
the npm tarball. `tools/convert-v5` cannot be packaged for the same reason and
is never released.

Publishing to a registry later is the owner's decision. It would need the
`private` flag dropped and access to the `@makersbrain` npm scope for the
package, the registry tokens or trusted publishing, and a publish job in the
release workflow; the crates would need `publish = false` lifted, starting with
`mb-studio-render`.
