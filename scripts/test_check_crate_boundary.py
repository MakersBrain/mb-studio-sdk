# SPDX-License-Identifier: AGPL-3.0-or-later
"""Unit tests for check_crate_boundary.py.

Run: python3 -m unittest discover -s scripts -p 'test_*.py'
"""

from __future__ import annotations

import unittest

import check_crate_boundary

CORE = "git+https://github.com/MakersBrain/mb-printer-sdk?rev=abc#mb-printer-core@0.1.0"
RENDER = "path+file:///sdk/crates/mb-studio-render#0.1.0"
WASM = "path+file:///sdk/crates/mb-studio-wasm#0.1.0"
CONVERT = "path+file:///sdk/tools/convert-v5#0.1.0"
SERDE = "registry+https://github.com/rust-lang/crates.io-index#serde@1.0.0"
HELPER = "registry+https://github.com/rust-lang/crates.io-index#helper@1.0.0"


def name_of(package_id: str) -> str:
    tail = package_id.rsplit("#", 1)[1]
    return tail.split("@")[0] if "@" in tail else package_id.rsplit("/", 1)[1].split("#")[0]


def metadata(edges: dict[str, list[tuple[str, list[str | None]]]], members: list[str]) -> dict:
    """cargo metadata with the given dependency kinds per edge."""
    ids = set(edges) | {dep for deps in edges.values() for dep, _ in deps}
    return {
        "packages": [
            {
                "id": package_id,
                "name": name_of(package_id),
                # cargo gives path packages no source.
                "source": None if package_id.startswith("path+") else package_id.split("#")[0],
            }
            for package_id in sorted(ids)
        ],
        "workspace_members": members,
        "resolve": {
            "root": None,
            "nodes": [
                {
                    "id": package_id,
                    "deps": [
                        {
                            "name": name_of(dep).replace("-", "_"),
                            "pkg": dep,
                            "dep_kinds": [{"kind": kind, "target": None} for kind in kinds],
                        }
                        for dep, kinds in edges.get(package_id, [])
                    ],
                }
                for package_id in sorted(ids)
            ],
        },
    }


MEMBERS = [RENDER, WASM, CONVERT]


def today(**extra: list[tuple[str, list[str | None]]]) -> dict:
    """This repository's graph: the core dev-dependency of render and convert-v5."""
    edges = {
        RENDER: [(SERDE, [None]), (CORE, ["dev"])],
        WASM: [(RENDER, [None])],
        CONVERT: [(RENDER, [None]), (CORE, ["dev"])],
        CORE: [(SERDE, [None])],
    }
    for package_id, deps in extra.items():
        edges[{"render": RENDER, "wasm": WASM, "convert": CONVERT, "helper": HELPER}[package_id]] = deps
    return metadata(edges, MEMBERS)


class Violations(unittest.TestCase):
    def test_dev_dependencies_are_allowed(self) -> None:
        self.assertEqual(check_crate_boundary.violations(today()), [])

    def test_a_normal_dependency_fails(self) -> None:
        found = check_crate_boundary.violations(today(render=[(SERDE, [None]), (CORE, [None])]))
        # Render and, through it, wasm and convert-v5.
        self.assertIn("mb-studio-render -> mb-printer-core (normal)", found)
        self.assertIn("mb-studio-wasm -> mb-studio-render (normal) -> mb-printer-core (normal)", found)
        self.assertEqual(len(found), 3)

    def test_a_dependency_that_is_both_dev_and_normal_fails(self) -> None:
        found = check_crate_boundary.violations(today(convert=[(RENDER, [None]), (CORE, ["dev", None])]))
        self.assertEqual(found, ["convert-v5 -> mb-printer-core (normal)"])

    def test_a_build_dependency_fails(self) -> None:
        found = check_crate_boundary.violations(today(wasm=[(RENDER, [None]), (CORE, ["build"])]))
        self.assertEqual(found, ["mb-studio-wasm -> mb-printer-core (build)"])

    def test_a_dependency_through_a_third_party_crate_fails(self) -> None:
        meta = today(wasm=[(RENDER, [None]), (HELPER, [None])], helper=[(CORE, [None])])
        self.assertEqual(
            check_crate_boundary.violations(meta),
            ["mb-studio-wasm -> helper (normal) -> mb-printer-core (normal)"],
        )

    def test_what_a_dev_dependency_pulls_in_is_not_followed(self) -> None:
        meta = today(render=[(HELPER, ["dev"])], helper=[(CORE, [None])])
        self.assertEqual(check_crate_boundary.violations(meta), [])

    def test_any_mb_printer_crate_counts(self) -> None:
        printer_wasm = "git+https://github.com/MakersBrain/mb-printer-sdk?rev=abc#mb-printer-wasm@0.1.0"
        found = check_crate_boundary.violations(today(wasm=[(RENDER, [None]), (printer_wasm, [None])]))
        self.assertEqual(found, ["mb-studio-wasm -> mb-printer-wasm (normal)"])

    def test_other_names_starting_alike_do_not_count(self) -> None:
        other = "registry+https://github.com/rust-lang/crates.io-index#mb-printerish@1.0.0"
        self.assertEqual(check_crate_boundary.violations(today(wasm=[(RENDER, [None]), (other, [None])])), [])

    def test_any_crate_of_the_printer_repository_counts(self) -> None:
        # A crate of mb-printer-sdk under another name, written as the
        # repository URL may be, in another case and with .git.
        renamed = "git+https://github.com/makersbrain/MB-Printer-SDK.git?rev=abc#printer-protocol@0.1.0"
        found = check_crate_boundary.violations(today(render=[(SERDE, [None]), (renamed, [None])]))
        self.assertIn("mb-studio-render -> printer-protocol (normal)", found)
        self.assertEqual(len(found), 3)
        # As a dev-dependency it is allowed like mb-printer-core.
        self.assertEqual(check_crate_boundary.violations(today(render=[(renamed, ["dev"])])), [])


if __name__ == "__main__":
    unittest.main()
