#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Runs the Node equivalence tests of the package on the module it ships, as
# build_wasm_packages.sh (npm run build) leaves it, like test_wasm_browser.sh:
#   test_wasm_node.sh mb-studio-wasm
# MB_PRINTER_SDK_NODE, the Node bindings of a printer package built in
# mb-printer-sdk, makes the tests also plan every E2-02 record from the
# Studio pages in that printer module, and the records of the v5 corpus from
# the v6 pages of the converted goldens (story E3-05). The records hold the
# plans and error texts of the revision that mb-printer-core is pinned to.
# wasm-node-pdf-bounds.mjs then checks the bounds of the package's wrapper
# of the PDF module on the PDFs of fixtures/pdf-bombs (story E3-51).
set -eu
sdk_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
usage="usage: test_wasm_node.sh mb-studio-wasm"
crate_name=${1:?$usage}
case "$crate_name" in
  mb-studio-wasm) ;;
  *) echo "test_wasm_node.sh: unknown crate $crate_name; $usage" >&2; exit 2 ;;
esac
crate="$sdk_root/crates/$crate_name"
lib=$(printf '%s' "$crate_name" | tr - _)
bindings="$crate/pkg/node/$lib.cjs"
if [ ! -f "$bindings" ]; then
  echo "test_wasm_node.sh: $bindings is missing; run npm run build first" >&2
  exit 1
fi
# shellcheck disable=SC2086
node "$crate/wasm-node-equivalence.cjs" "$bindings" ${MB_PRINTER_SDK_NODE:+"$MB_PRINTER_SDK_NODE"}
# In a process of its own, which measures how much it grows.
node --expose-gc "$crate/wasm-node-pdf-bounds.mjs" "$bindings"
