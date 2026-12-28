#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check the sizes of the WebAssembly modules against their ceilings.

scripts/build_wasm_packages.sh, which `npm run build` runs in
crates/mb-studio-wasm, writes the raw and brotli size of each module the npm
package ships to target/wasm-sizes.json, as it prints them (brotli at quality
11 with a 16 MiB window). This check (story E4-03) reads that file and
scripts/wasm-size-ceilings.json, and fails when a module is over its raw or
its brotli ceiling, when the build wrote a module that has no ceiling, or
when a module that has a ceiling is not in the sizes. A module over its
warnAbove size, spike S3's trigger for the Studio module, passes with a
warning.

Errors and warnings are written to stdout as GitHub workflow commands
(::error:: and ::warning::), which the Actions log shows as annotations;
elsewhere they read as plain lines.

Run after the build:
  python3 scripts/check_wasm_size.py [--sizes FILE] [--ceilings FILE]
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parents[1]
SIZES = ROOT / "target" / "wasm-sizes.json"
CEILINGS = ROOT / "scripts" / "wasm-size-ceilings.json"
MEASURES = ("raw", "brotli")
# Keys a module's ceiling may carry: basis and measured only document it.
CEILING_KEYS = {"name", "raw", "brotli", "warnAbove", "basis", "measured"}


class Unreadable(Exception):
    """A sizes or ceilings file that is missing or has the wrong shape."""


class Ceiling(NamedTuple):
    name: str
    limits: dict[str, int]
    # Sizes past which the module passes with a warning, and its text.
    warn_above: dict[str, int]
    warning: str


class Report(NamedTuple):
    lines: list[str]
    errors: list[str]
    warnings: list[str]


def shown(path: Path) -> str:
    """A path relative to the repository where it is inside it."""
    resolved = path.resolve()
    return resolved.relative_to(ROOT).as_posix() if resolved.is_relative_to(ROOT) else str(path)


def load(path: Path) -> object:
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        raise Unreadable(f"{shown(path)} does not exist") from None
    try:
        return json.loads(text)
    except json.JSONDecodeError as error:
        raise Unreadable(f"{shown(path)} is not JSON: {error}") from None


def byte_count(value: object, where: str) -> int:
    # bool is an int in Python, and true is no size.
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        raise Unreadable(f"{where} is {json.dumps(value)}, not a number of bytes")
    return value


def read_sizes(data: object, source: str) -> dict[str, dict[str, int]]:
    """{module: {"raw": bytes, "brotli": bytes}} from the build's sizes file."""
    if not isinstance(data, dict):
        raise Unreadable(f"{source} is not an object of modules")
    sizes = {}
    for module, size in data.items():
        if not isinstance(size, dict):
            raise Unreadable(f"{source}: {module} is not an object of sizes")
        sizes[module] = {
            measure: byte_count(size.get(measure), f"{source}: {module} {measure}") for measure in MEASURES
        }
    return sizes


def read_ceilings(data: object, source: str) -> dict[str, Ceiling]:
    """{module: Ceiling} from the ceilings file."""
    modules = data.get("modules") if isinstance(data, dict) else None
    if not isinstance(modules, dict) or not modules:
        raise Unreadable(f"{source} has no modules")
    ceilings = {}
    for module, entry in modules.items():
        where = f"{source}: {module}"
        if not isinstance(entry, dict):
            raise Unreadable(f"{where} is not an object")
        unknown = sorted(set(entry) - CEILING_KEYS)
        if unknown:
            raise Unreadable(f"{where} has unknown keys {unknown}")
        name = entry.get("name")
        if not isinstance(name, str) or not name:
            raise Unreadable(f"{where} has no name")
        limits = {measure: byte_count(entry.get(measure), f"{where} {measure}") for measure in MEASURES}
        warn_above: dict[str, int] = {}
        warning = ""
        if "warnAbove" in entry:
            warn = entry["warnAbove"]
            if not isinstance(warn, dict):
                raise Unreadable(f"{where} warnAbove is not an object")
            unknown = sorted(set(warn) - {*MEASURES, "message"})
            if unknown:
                raise Unreadable(f"{where} warnAbove has unknown keys {unknown}")
            warn_above = {
                measure: byte_count(warn[measure], f"{where} warnAbove {measure}")
                for measure in MEASURES
                if measure in warn
            }
            warning = warn.get("message")
            if not warn_above or not isinstance(warning, str) or not warning:
                raise Unreadable(f"{where} warnAbove needs a raw or brotli size and a message")
        ceilings[module] = Ceiling(name, limits, warn_above, warning)
    return ceilings


def check(sizes: dict[str, dict[str, int]], ceilings: dict[str, Ceiling]) -> Report:
    lines: list[str] = []
    errors: list[str] = []
    warnings: list[str] = []
    for module in sorted(set(sizes) - set(ceilings)):
        errors.append(
            f"{module} has no ceiling: give every module the build writes a raw and a brotli "
            "ceiling in scripts/wasm-size-ceilings.json"
        )
    for module, ceiling in ceilings.items():
        label = f"{ceiling.name} ({module})"
        size = sizes.get(module)
        if size is None:
            errors.append(f"{label} was not measured: the build did not write it")
            continue
        lines.append(
            f"{module}: "
            + ", ".join(
                f"{size[measure]:,} bytes {measure} of {ceiling.limits[measure]:,}" for measure in MEASURES
            )
        )
        for measure in MEASURES:
            over = size[measure] - ceiling.limits[measure]
            if over > 0:
                errors.append(
                    f"{label} is {size[measure]:,} bytes {measure}, {over:,} over its ceiling of "
                    f"{ceiling.limits[measure]:,}"
                )
        for measure, threshold in ceiling.warn_above.items():
            if size[measure] > threshold:
                warnings.append(
                    f"{label} is {size[measure]:,} bytes {measure}, over {threshold:,}: {ceiling.warning}"
                )
    return Report(lines, errors, warnings)


def annotation(command: str, message: str) -> str:
    """A GitHub workflow command, with the characters it reserves escaped."""
    escaped = message.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    return f"::{command}::{escaped}"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Check the WebAssembly module sizes against their ceilings.")
    parser.add_argument("--sizes", type=Path, default=SIZES, help="the build's sizes (default: %(default)s)")
    parser.add_argument("--ceilings", type=Path, default=CEILINGS, help="the ceilings (default: %(default)s)")
    args = parser.parse_args(argv)
    try:
        sizes = read_sizes(load(args.sizes), shown(args.sizes))
    except Unreadable as error:
        print(annotation("error", f"{error}; npm run build in crates/mb-studio-wasm writes it"))
        return 1
    try:
        ceilings = read_ceilings(load(args.ceilings), shown(args.ceilings))
    except Unreadable as error:
        print(annotation("error", str(error)))
        return 1
    report = check(sizes, ceilings)
    for line in report.lines:
        print(line)
    for warning in report.warnings:
        print(annotation("warning", warning))
    for error in report.errors:
        print(annotation("error", error))
    if report.errors:
        print(f"{len(report.errors)} module size check(s) failed; the ceilings are in {shown(args.ceilings)}")
        return 1
    print(f"Every module is within its ceilings in {shown(args.ceilings)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
