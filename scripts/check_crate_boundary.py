#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Fail if a crate of this repository depends on a crate of mb-printer-sdk.

The Studio side never depends on the printer side (plan 3.2): no crate here
may have a normal or build dependency on an `mb-printer-*` crate, or on any
crate whose source is the mb-printer-sdk repository, directly or through
other crates. A dev-dependency is allowed, because tests check
what the documents become on a printer with mb-printer-core (story E2-13,
question 5); what a dev-dependency itself depends on is not followed.

The check reads `cargo metadata` with all features, for every target, of the
workspace and of each build tool that is a workspace of its own (story
E2-14):
    check_crate_boundary.py [MANIFEST_DIR ...]
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from collections import deque
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKSPACES = [ROOT, ROOT / "tools/generate-types"]
PRINTER_CRATE = re.compile(r"^mb-printer(-|$)")
# Any crate built from the printer SDK's repository counts too, whatever its
# name (compared in lower case, as GitHub URLs are case-insensitive).
PRINTER_SOURCE = "github.com/makersbrain/mb-printer-sdk"
# Kinds of dependency a crate's build or its users need: normal (None) and
# build. "dev" is the only other kind.
SHIPPED_KINDS = {None, "build"}


def metadata(manifest_dir: Path) -> dict:
    return json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--all-features", "--format-version", "1"],
        cwd=manifest_dir, text=True,
    ))


def violations(meta: dict) -> list[str]:
    """Each chain from a workspace crate to a printer crate over normal or build edges."""
    names = {package["id"]: package["name"] for package in meta["packages"]}
    printer = {
        package["id"] for package in meta["packages"]
        if PRINTER_CRATE.match(package["name"])
        or PRINTER_SOURCE in (package.get("source") or "").lower()
    }
    edges = {
        node["id"]: [
            (dep["pkg"], sorted({kind["kind"] or "normal" for kind in dep["dep_kinds"]
                                 if kind["kind"] in SHIPPED_KINDS}))
            for dep in node["deps"]
            if any(kind["kind"] in SHIPPED_KINDS for kind in dep["dep_kinds"])
        ]
        for node in meta["resolve"]["nodes"]
    }
    found: list[str] = []
    for member in meta["workspace_members"]:
        # Breadth first, so each printer crate is reported by its shortest chain.
        chains = {member: [names[member]]}
        queue = deque([member])
        while queue:
            current = queue.popleft()
            for dep, kinds in edges.get(current, []):
                if dep in chains:
                    continue
                chains[dep] = [*chains[current], f"{names[dep]} ({', '.join(kinds)})"]
                if dep in printer:
                    found.append(" -> ".join(chains[dep]))
                    # Whatever a printer crate pulls in is already reported.
                    continue
                queue.append(dep)
    return found


def shown(workspace: Path) -> str:
    """A workspace's folder relative to the repository, as messages name it."""
    resolved = workspace.resolve()
    return resolved.relative_to(ROOT).as_posix() if resolved.is_relative_to(ROOT) else str(workspace)


def main(argv: list[str]) -> int:
    workspaces = [Path(arg) for arg in argv] or WORKSPACES
    errors = []
    for workspace in workspaces:
        for chain in violations(metadata(workspace)):
            errors.append(f"{shown(workspace)}: {chain}")
    for error in errors:
        print(f"forbidden dependency on a printer crate: {error}", file=sys.stderr)
    if errors:
        print(
            "Crates of mb-studio-sdk may depend on mb-printer-* crates, and on any crate "
            "of the mb-printer-sdk repository, as dev-dependencies only (plan 3.2).",
            file=sys.stderr,
        )
        return 1
    print("No normal or build dependency on a crate of mb-printer-sdk in: "
          + ", ".join(shown(workspace) for workspace in workspaces))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
