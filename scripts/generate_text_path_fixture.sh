#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Writes crates/mb-studio-render/fixtures/scene/text-path/chromium.json, the
# reference that tests/scene_text_path.rs holds the scene's text along a
# path to (story E4-13): where headless Chromium's SVG textPath places each
# character of the frames of the fixture's document.json, measured by its
# chromium.html with getStartPositionOfChar, getEndPositionOfChar and
# getRotationOfChar, and each path's getTotalLength, in micrometres.
#   generate_text_path_fixture.sh
# CHROMIUM_BIN names the browser (default: chromium); python3 serves the
# crate and writes the file.
set -eu
sdk_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
crate="$sdk_root/crates/mb-studio-render"
folder="$crate/fixtures/scene/text-path"
port=18767
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$crate" >/dev/null 2>&1 &
server_pid=$!
trap 'kill "$server_pid" 2>/dev/null || true' EXIT INT TERM
sleep 1
chromium_bin=${CHROMIUM_BIN:-chromium}
version=$("$chromium_bin" --version 2>/dev/null | head -n 1 | sed 's/ *$//')
output=$("$chromium_bin" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage \
  --virtual-time-budget=30000 --dump-dom \
  "http://127.0.0.1:$port/fixtures/scene/text-path/chromium.html" 2>/dev/null)
result=$(printf '%s' "$output" | sed -n 's:.*<pre id="result">\(.*\)</pre>.*:\1:p')
case "$result" in
  '{'*) ;;
  *) echo "generate_text_path_fixture.sh: no result: $result" >&2; exit 1 ;;
esac
printf '%s' "$result" | BROWSER="$version" python3 -c '
import json, os, sys
result = json.load(sys.stdin)
about = (
    "Where Chromium places each character of the text frames of "
    "document.json set along their paths, as an SVG textPath (story E4-13), "
    "written by scripts/generate_text_path_fixture.sh from chromium.html, "
    "headless: per frame, its path getTotalLength and, per UTF-16 code unit "
    "of its story, the start and end of the character on its baseline and "
    "its rotation in degrees (getStartPositionOfChar, getEndPositionOfChar, "
    "getRotationOfChar), in micrometres from the page corner, rounded to "
    "0.1 nm; null for a character that Chromium hides past the path end, "
    "which it reports at (0, 0). The user unit is the micrometre, one CSS "
    "pixel each."
)
lines = ["{"]
lines.append("  \"about\": %s," % json.dumps(about))
lines.append("  \"browser\": %s," % json.dumps(os.environ["BROWSER"]))
lines.append("  \"frames\": [")
for index, frame in enumerate(result["frames"]):
    lines.append("    {")
    lines.append("      \"element\": %s," % json.dumps(frame["element"]))
    lines.append("      \"length\": %s," % json.dumps(frame["length"]))
    lines.append("      \"characters\": [")
    characters = [json.dumps(character) for character in frame["characters"]]
    for at, character in enumerate(characters):
        lines.append("        %s%s" % (character, "," if at + 1 < len(characters) else ""))
    lines.append("      ]")
    lines.append("    }%s" % ("," if index + 1 < len(result["frames"]) else ""))
lines.append("  ]")
lines.append("}")
sys.stdout.write("\n".join(lines) + "\n")
' >"$folder/chromium.json"
echo "wrote $folder/chromium.json ($version)"
