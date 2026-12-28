// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sets `cfg(mb_studio_forks)` when this crate is built as a member of the
//! mb-studio-sdk workspace, whose `[patch.crates-io]` pins the MakersBrain
//! forks of parley (story E4-01) and krilla (story E4-02), decision 8 of the
//! E4 stories.
//!
//! The workspace's `.cargo/config.toml` sets `MB_STUDIO_FORKS_WORKSPACE` to
//! the workspace root, and the cfg is set only when this crate is that root's
//! `crates/mb-studio-render`. Cargo reads `.cargo/config.toml` from the
//! directory it runs in and its parents, so cargo must run inside the
//! checkout (with `--manifest-path` from elsewhere it does not read the file),
//! and a build in the unpacked crate archive under `target/package/` sees the
//! variable too; the path tells the two apart. Without the cfg, `text-layout`
//! and `pdf` are compile errors that name their forks (`src/lib.rs`): in the
//! crate archive, which `cargo package` writes without `[patch]`, and in a
//! workspace that takes this crate by path, such as mb-printer-cli's. Such a
//! workspace can patch in the same forks and set the variable to this
//! repository's root to build `text-layout` and `pdf`.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo::rustc-check-cfg=cfg(mb_studio_forks)");
    println!("cargo::rerun-if-env-changed=MB_STUDIO_FORKS_WORKSPACE");
    let Some(workspace) = env::var_os("MB_STUDIO_FORKS_WORKSPACE") else {
        return;
    };
    let member = PathBuf::from(workspace)
        .join("crates")
        .join("mb-studio-render");
    let here =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    if let (Ok(member), Ok(here)) = (fs::canonicalize(member), fs::canonicalize(here))
        && member == here
    {
        println!("cargo::rustc-cfg=mb_studio_forks");
    }
}
