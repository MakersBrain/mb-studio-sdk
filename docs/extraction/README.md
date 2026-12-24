<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# How mb-studio-sdk was extracted

mb-studio-sdk was filled from `MakersBrain/mb-printer-sdk` `main` at
`fb3c2e75cca1dab7671970ac9bef6485986e2df0` with `git filter-repo` (story
E2-13), so the Studio code keeps its history and `git blame`:

```sh
git clone --single-branch --branch main --no-tags https://github.com/MakersBrain/mb-printer-sdk mb-studio-sdk
cd mb-studio-sdk
git filter-repo --analyze
git filter-repo --paths-from-file ../studio-paths.txt --replace-message ../pr-refs.txt
```

- [`studio-paths.txt`](studio-paths.txt) lists the paths kept: the Studio
  tree, the old locations of the v5 code that moved to
  `crates/mb-studio-render/src/v5/`, and the shared files whose printer
  copies stay in mb-printer-sdk. The commit after these records deletes
  those printer copies from the tip.
- [`pr-refs.txt`](pr-refs.txt) rewrites the pull request references of the
  commit messages, `(#NN)` and `pull request #NN`, into
  `MakersBrain/mb-printer-sdk#NN`, so they keep pointing at the pull
  requests of mb-printer-sdk. A third rule qualifies the one message that
  names a pull request of mb-studio, `PR #40, branch schema/e1-01`, as
  `MakersBrain/mb-studio#40`. Other `#` and digits, such as colour values,
  stay as they were. `--replace-message` reads every line of the file as a
  rule, so it holds no comments.

The paths differ from Appendix B.1 of mb-studio's
`docs/stories/e2-sdk-split.md` in three ways:

- `crates/mb-printer-wasm/src/wasm/page_types.rs` and
  `crates/mb-printer-wasm/tsconfig.json` are kept too: story E2-12 copied
  both to `crates/mb-studio-wasm/` (git finds them as copies in `e4ebd0f`),
  so `git blame -C -C -C` follows their lines.
- The history of `crates/mb-printer-wasm/package-lock.json` is left out,
  although E2-12 copied it to `crates/mb-studio-wasm/` as well: it holds
  only npm lock updates of the printer package.
- `crates/mb-printer-core/tests/render.rs` no longer existed at the source
  commit; its history is kept as the old path of
  `crates/mb-studio-render/tests/v5_render.rs`.

Commit ids in `studio-paths.txt` and in the old commit messages are
mb-printer-sdk's: the rename `ca0ba05` named there is `5988c2a` here.

Commits that touched only paths left out became empty and were dropped:
356 commits of mb-printer-sdk `main` became 276 here. The commits after
these records build the workspace on its own.

From the extraction until mb-printer-sdk deletes its copy (story E2-22), a CI
step in mb-printer-sdk refuses any change to the Studio tree there, so the
Studio code changes only here.
