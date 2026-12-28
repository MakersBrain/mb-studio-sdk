#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds the npm package of the WebAssembly crate into its pkg/ and dist/:
#   build_wasm_packages.sh mb-studio-wasm    @makersbrain/studio-sdk
# The package's npm run build passes its crate. The crate makes two modules
# (story E2-38): the Studio module, mb_studio_wasm, from its default
# features, and the PDF module, mb_studio_pdf, from its import-pdf feature
# alone, which the package exports as @makersbrain/studio-sdk/pdf.
set -eu
sdk_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
# Cargo reads the workspace's .cargo/config.toml only inside the checkout, and
# the Studio module's text layout needs it (crates/mb-studio-render/build.rs),
# so cargo runs from the root whatever directory the script starts in.
cd "$sdk_root"
usage="usage: build_wasm_packages.sh mb-studio-wasm"
crate_name=${1:?$usage}
case "$crate_name" in
  mb-studio-wasm) ;;
  *) echo "build_wasm_packages.sh: unknown crate $crate_name; $usage" >&2; exit 2 ;;
esac
crate="$sdk_root/crates/$crate_name"
lib=$(printf '%s' "$crate_name" | tr - _)
# The module sizes of this build (story E4-03): first remove an earlier
# build's, so a build that stops before the end leaves none to check.
sizes="$sdk_root/target/wasm-sizes.json"
rm -f "$sizes"
tool="$sdk_root/.tools/wasm-bindgen/bin/wasm-bindgen"
if [ ! -x "$tool" ]; then
  cargo install wasm-bindgen-cli --version 0.2.127 --locked --root "$sdk_root/.tools/wasm-bindgen"
fi

# wasm-opt comes from binaryen's release archive, checked against the SHA-256
# of that archive, and lands in .tools like wasm-bindgen, so the machines that
# build the packages (CI, mb-studio's CI and Dockerfile) need nothing else.
binaryen_version=129
binaryen="$sdk_root/.tools/binaryen"
wasm_opt="$binaryen/bin/wasm-opt"
if ! "$wasm_opt" --version 2>/dev/null | grep -q "version $binaryen_version "; then
  case "$(uname -s) $(uname -m)" in
    "Linux x86_64")
      platform=x86_64-linux
      sha256=50b9fa62b9abea752da92ec57e0c555fee578760cd237c40107957715d2976ba ;;
    "Linux aarch64" | "Linux arm64")
      platform=aarch64-linux
      sha256=81d46b86b10876ab615eec67e09fcc5615115a7b189cfe3d466725ee36c46ac2 ;;
    "Darwin arm64")
      platform=arm64-macos
      sha256=d1bb014775ca3002506712b81b4406d126ff6845e8b2f343bc2696a1a88b7117 ;;
    "Darwin x86_64")
      platform=x86_64-macos
      sha256=cc38897d3d93c968f24819fae210e04afd0146d0e2467e307207ea7e798a59b9 ;;
    *)
      echo "build_wasm_packages.sh: no binaryen $binaryen_version archive for $(uname -s) $(uname -m)" >&2
      exit 1 ;;
  esac
  folder="binaryen-version_$binaryen_version"
  archive="$folder-$platform.tar.gz"
  mkdir -p "$sdk_root/.tools"
  download=$(mktemp -d "$sdk_root/.tools/binaryen-download.XXXXXX")
  trap 'rm -rf "$download"' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  # The SHA-256 check below guards whatever a retried download returns.
  curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location \
    --retry 3 --retry-connrefused --retry-all-errors \
    --output "$download/$archive" \
    "https://github.com/WebAssembly/binaryen/releases/download/version_$binaryen_version/$archive"
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$download/$archive" | cut -d ' ' -f 1)
  else
    actual=$(shasum -a 256 "$download/$archive" | cut -d ' ' -f 1)
  fi
  if [ "$actual" != "$sha256" ]; then
    echo "build_wasm_packages.sh: $archive has SHA-256 $actual, expected $sha256" >&2
    exit 1
  fi
  # wasm-opt is static on Linux; on macOS it loads lib/libbinaryen.dylib.
  members="$folder/bin/wasm-opt"
  case "$platform" in *-macos) members="$members $folder/lib/libbinaryen.dylib" ;; esac
  mkdir "$download/binaryen"
  # shellcheck disable=SC2086
  tar -xzf "$download/$archive" -C "$download/binaryen" --strip-components=1 $members
  rm -rf "$binaryen"
  mv "$download/binaryen" "$binaryen"
  rm -rf "$download"
  trap - EXIT INT TERM
fi

# The crate is a cdylib and an rlib, and cargo passes no -C lto to a crate
# that is both, so the profile's LTO applies only to a build of the cdylib
# alone (spike S3). Each module is a build of its own, with its own features,
# into the same target file, so each is bound before the next is built.
wasm="$sdk_root/target/wasm32-unknown-unknown/wasm-release/$lib.wasm"
# A fresh pkg/, so that nothing of an earlier build stays.
rm -rf "$crate/pkg"
# build_module <output name> [<cargo feature arguments>...]
build_module() {
  name=$1
  shift
  cargo rustc --manifest-path "$sdk_root/Cargo.toml" -p "$crate_name" --lib --crate-type cdylib \
    --target wasm32-unknown-unknown --profile wasm-release --locked "$@"
  "$tool" "$wasm" --target web --out-dir "$crate/pkg/web" --out-name "$name"
  "$tool" "$wasm" --target nodejs --out-dir "$crate/pkg/node" --out-name "$name"
  # The Node bindings load the web module, so it is the one module to optimise.
  # wasm-opt reads the enabled features from the target_features section and
  # writes no name section.
  module="$crate/pkg/web/${name}_bg.wasm"
  "$wasm_opt" -Oz "$module" -o "$module.opt"
  mv "$module.opt" "$module"
  mv "$crate/pkg/node/$name.js" "$crate/pkg/node/$name.cjs"
  perl -pi -e "s#/${name}_bg\\.wasm#/../web/${name}_bg.wasm#" "$crate/pkg/node/$name.cjs"
  rm -f "$crate/pkg/node/${name}_bg.wasm" \
    "$crate/pkg/node/${name}_bg.wasm.d.ts"
}
build_module "$lib"
# The PDF module's memory may grow to 512 MiB and no more (story E3-51): an
# allocation past it fails, and the module, or the package's wrapper of it
# (js/pdf_host.js), answers pdf.too_large with details.limit "memory". The
# legitimate PDFs measured peak at 240 MiB, under half of it.
build_module mb_studio_pdf --no-default-features --features import-pdf \
  -- -C link-arg=--max-memory=536870912
# The PDF module's wrapper (story E3-51), which runs each call in a worker of
# its own: its browser files beside the web bindings, its Node files beside
# the Node bindings.
cp "$crate/js/pdf.js" "$crate/js/pdf.d.ts" "$crate/js/pdf_host.js" "$crate/js/pdf_call.js" \
  "$crate/js/pdf_worker.js" "$crate/pkg/web/"
cp "$crate/js/pdf.mjs" "$crate/js/pdf_worker.mjs" "$crate/pkg/node/"
python3 "$sdk_root/scripts/stamp_wasm_bindings.py" "$crate/pkg" "$crate_name"
cp "$sdk_root/LICENSE" "$crate/LICENSE"
(cd "$crate" && npm run build:types && npm run check:types)
# The package exports the v4 and v5 label schemas.
cp "$sdk_root/schema/mb-label-v4.schema.json" "$crate/dist/mb-label-v4.schema.json"
cp "$sdk_root/schema/mb-label-v5.schema.json" "$crate/dist/mb-label-v5.schema.json"
# Brotli at quality 11 with a 16 MiB window, as `brotli -q 11` compresses.
# Every module of pkg/web is measured, and the sizes also go to
# target/wasm-sizes.json, keyed by each module's path from the repository,
# which scripts/check_wasm_size.py holds to scripts/wasm-size-ceilings.json
# (story E4-03), so a module without a ceiling fails it.
# shellcheck disable=SC2016
node -e '
const fs = require("node:fs");
const path = require("node:path");
const zlib = require("node:zlib");
const {BROTLI_PARAM_QUALITY, BROTLI_PARAM_LGWIN, BROTLI_PARAM_SIZE_HINT} = zlib.constants;
const [sizesFile, root, ...files] = process.argv.slice(1);
const sizes = {};
for (const file of files) {
  const bytes = fs.readFileSync(file);
  const brotli = zlib.brotliCompressSync(bytes, {params: {
    [BROTLI_PARAM_QUALITY]: 11, [BROTLI_PARAM_LGWIN]: 24, [BROTLI_PARAM_SIZE_HINT]: bytes.length,
  }}).length;
  console.log(`${file.split("/crates/").pop()}: ${bytes.length} bytes raw, ${brotli} bytes brotli`);
  sizes[path.relative(root, file)] = {raw: bytes.length, brotli};
}
fs.writeFileSync(sizesFile, JSON.stringify(sizes, null, 2) + "\n");
' "$sizes" "$sdk_root" "$crate"/pkg/web/*.wasm
