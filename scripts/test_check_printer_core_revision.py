# SPDX-License-Identifier: AGPL-3.0-or-later
"""Unit tests for check_printer_core_revision.py.

Run: python3 -m unittest discover -s scripts -p 'test_*.py'
"""

from __future__ import annotations

import contextlib
import io
import unittest

import check_printer_core_revision as revision

ON_MAIN = "fb3c2e75cca1dab7671970ac9bef6485986e2df0"
OFF_MAIN = "1111111111111111111111111111111111111111"


def lock(*packages: tuple[str, str | None]) -> str:
    entries = ['version = 4\n']
    for name, source in packages:
        entries.append(f'[[package]]\nname = "{name}"\nversion = "0.1.0"\n')
        if source is not None:
            entries.append(f'source = "{source}"\n')
    return "\n".join(entries)


def git(commit: str, query: str = "?rev=") -> str:
    return f"git+https://github.com/MakersBrain/mb-printer-sdk{query}{commit if query.endswith('=') else ''}#{commit}"


def statuses(**by_commit: str):
    def status(commit: str) -> str:
        if commit not in by_commit:
            raise revision.NotFound(commit)
        return by_commit[commit]
    return status


def run(locks: dict[str, str], status) -> list[str]:
    with contextlib.redirect_stdout(io.StringIO()):
        return revision.check(locks, status)


class PinnedCommits(unittest.TestCase):
    def test_reads_the_commit_of_each_printer_package(self) -> None:
        text = lock(
            ("mb-printer-core", git(ON_MAIN)),
            ("mb-studio-render", None),
            ("serde", "registry+https://github.com/rust-lang/crates.io-index"),
        )
        self.assertEqual(
            revision.pinned_commits(text, "Cargo.lock"),
            ({ON_MAIN: ["Cargo.lock: mb-printer-core 0.1.0"]}, []),
        )

    def test_accepts_branch_and_bare_git_sources(self) -> None:
        for source in (git(ON_MAIN, "?branch=main"), git(ON_MAIN, ""),
                       f"git+https://github.com/MakersBrain/mb-printer-sdk.git?rev={ON_MAIN}#{ON_MAIN}"):
            commits, errors = revision.pinned_commits(lock(("mb-printer-core", source)), "Cargo.lock")
            self.assertEqual((list(commits), errors), ([ON_MAIN], []), source)

    def test_refuses_other_sources(self) -> None:
        for source in (
            "git+https://github.com/someone/mb-printer-sdk?rev=abc#" + ON_MAIN,
            "registry+https://github.com/rust-lang/crates.io-index",
            "git+https://github.com/MakersBrain/mb-printer-sdk?rev=fb3c2e7#fb3c2e7",
            None,
        ):
            commits, errors = revision.pinned_commits(lock(("mb-printer-core", source)), "Cargo.lock")
            self.assertEqual(commits, {}, source)
            self.assertEqual(len(errors), 1, source)


class Check(unittest.TestCase):
    def test_a_commit_on_main_passes(self) -> None:
        for status in ("identical", "behind"):
            self.assertEqual(
                run({"Cargo.lock": lock(("mb-printer-core", git(ON_MAIN)))}, statuses(**{ON_MAIN: status})),
                [],
            )

    def test_a_commit_off_main_fails(self) -> None:
        for status in ("ahead", "diverged"):
            errors = run({"Cargo.lock": lock(("mb-printer-core", git(OFF_MAIN)))}, statuses(**{OFF_MAIN: status}))
            self.assertEqual(len(errors), 1)
            self.assertIn(f"commit {OFF_MAIN} is not on MakersBrain/mb-printer-sdk main ({status})", errors[0])

    def test_an_unknown_commit_fails(self) -> None:
        errors = run({"Cargo.lock": lock(("mb-printer-core", git(OFF_MAIN)))}, statuses())
        self.assertEqual(errors, [f"Cargo.lock: mb-printer-core 0.1.0: commit {OFF_MAIN} is not in MakersBrain/mb-printer-sdk"])

    def test_each_commit_is_asked_once(self) -> None:
        asked = []

        def status(commit: str) -> str:
            asked.append(commit)
            return "behind"

        locks = {
            "Cargo.lock": lock(("mb-printer-core", git(ON_MAIN)), ("mb-printer-executor", git(ON_MAIN))),
            "tools/generate-types/Cargo.lock": lock(("mb-printer-core", git(ON_MAIN))),
        }
        self.assertEqual(run(locks, status), [])
        self.assertEqual(asked, [ON_MAIN])

    def test_no_answer_from_github_fails(self) -> None:
        def status(commit: str) -> str:
            raise revision.Unavailable("GitHub answered 403 rate limit exceeded")

        errors = run({"Cargo.lock": lock(("mb-printer-core", git(ON_MAIN)))}, status)
        self.assertEqual(len(errors), 1)
        self.assertIn(f"could not check commit {ON_MAIN}: GitHub answered 403", errors[0])

    def test_no_printer_package_passes(self) -> None:
        self.assertEqual(run({"Cargo.lock": lock(("serde", None))}, statuses()), [])

    def test_a_source_error_fails_without_asking(self) -> None:
        errors = run({"Cargo.lock": lock(("mb-printer-core", None))}, statuses())
        self.assertEqual(len(errors), 1)
        self.assertIn("comes from a path", errors[0])


if __name__ == "__main__":
    unittest.main()
