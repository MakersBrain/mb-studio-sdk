#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# The lockstep version of VERSIONING.md: the workspace manifest, the
# @makersbrain/studio-sdk manifest and lock file, and VERSION carry one
# version. Given a tag, the tag must be v<version>.
set -eu
sdk_root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
package_dir="$sdk_root/crates/mb-studio-wasm"
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$sdk_root/Cargo.toml")
npm_version=$(node -p "require('$package_dir/package.json').version")
lock_version=$(node -p "require('$package_dir/package-lock.json').version")
lock_root_version=$(node -p "require('$package_dir/package-lock.json').packages[''].version")
file_version=$(tr -d '\r\n' <"$sdk_root/VERSION")
test -n "$version" || {
  echo "Cargo.toml names no workspace version" >&2
  exit 1
}
same_version() {
  test "$2" = "$version" || {
    echo "$1 has version $2, Cargo.toml has $version" >&2
    exit 1
  }
}
same_version crates/mb-studio-wasm/package.json "$npm_version"
same_version crates/mb-studio-wasm/package-lock.json "$lock_version"
same_version 'packages[""] of crates/mb-studio-wasm/package-lock.json' "$lock_root_version"
same_version VERSION "$file_version"
tag=${1:-}
if [ -n "$tag" ]; then
  test "$tag" = "v$version" || {
    echo "tag $tag does not match package version v$version" >&2
    exit 1
  }
fi
echo "release version $version is consistent"
