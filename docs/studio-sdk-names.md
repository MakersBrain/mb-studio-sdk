<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Studio SDK names

Phase 2 of the universal editor plan moved the Studio document code out of
mb-printer-sdk into this second SDK (story E2-13). Its names were decided on
2026-12-21 (contract C1, first part):

| What | Name |
| --- | --- |
| Repository | `mb-studio-sdk` |
| Render crate | `mb-studio-render`, with the `model` feature for the types, validation and limits |
| WASM crate | `mb-studio-wasm` |
| npm package of the WASM crate | `@makersbrain/studio-sdk` |

`crates/mb-studio-render` was created in mb-printer-sdk first, under its
final name, so that the v6 types, validation and converter had a home that
phase 2 moved here with `git filter-repo` without renaming. Story E2-12 added
`crates/mb-studio-wasm` and its npm package `@makersbrain/studio-sdk` there
too.

The two crates and the package share the lockstep version of
`VERSIONING.md`, starting at 0.1.0. Both crates have `publish = false`:
crates.io never receives them. The package is private and goes to no
registry either (question 3 of the E2 stories). Each release attaches the
`mb-studio-render` `.crate` archive and the package's npm tarball to the
GitHub release; `mb-studio-wasm`, which cargo cannot package because
`mb-studio-render` is unpublished, ships as that tarball.

The two SDKs never depend on each other: `mb-printer-sdk` keeps the printers,
`mb-studio-sdk` the documents. Only this repository's tests use
`mb-printer-core`, as a dev-dependency.

The rest of C1 belongs to epic E2: the `mb-studio-sdk` repository (story
E2-13), its submodule in the root repository (E2-16), and the second SDK pin,
`.github/studio-sdk-ref`, in the editor (`mb-studio`, E2-17) and in
`mb-printer-cli` (E2-20).
