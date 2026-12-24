# SPDX-License-Identifier: AGPL-3.0-or-later
"""Unit tests for check_printer_core_revision.py.

Run: python3 -m unittest discover -s scripts -p 'test_*.py'
"""

from __future__ import annotations

import contextlib
import io
import json
import unittest
import urllib.error
import urllib.request
from unittest import mock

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


def report(locks: dict[str, str], status) -> revision.Report:
    with contextlib.redirect_stdout(io.StringIO()):
        return revision.check(locks, status)


def run(locks: dict[str, str], status) -> list[str]:
    """The pin errors of a check that GitHub answered every call of."""
    result = report(locks, status)
    assert result.unanswered == [], result.unanswered
    return result.errors


class Response(io.BytesIO):
    """What urlopen returns: a readable body usable in a with statement."""


def http_error(code: int, reason: str) -> urllib.error.HTTPError:
    return urllib.error.HTTPError("https://api.github.com/", code, reason, {}, io.BytesIO(b"{}"))


class Opener:
    """A urlopen that gives the listed answers in turn and counts the calls."""

    def __init__(self, *answers: object) -> None:
        self.answers = list(answers)
        self.calls = 0

    def __call__(self, request: urllib.request.Request, timeout: float) -> Response:
        self.calls += 1
        answer = self.answers.pop(0)
        if isinstance(answer, BaseException):
            raise answer
        return Response(answer if isinstance(answer, bytes) else json.dumps(answer).encode())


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

        result = report({"Cargo.lock": lock(("mb-printer-core", git(ON_MAIN)))}, status)
        # Kept apart from the pin errors, whose remedy does not apply.
        self.assertEqual(result.errors, [])
        self.assertEqual(len(result.unanswered), 1)
        self.assertIn(f"could not check commit {ON_MAIN}: GitHub answered 403", result.unanswered[0])

    def test_no_printer_package_passes_and_says_so(self) -> None:
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            result = revision.check({"Cargo.lock": lock(("serde", None))}, statuses())
        self.assertEqual(result, revision.Report([], []))
        self.assertEqual(output.getvalue(), "No mb-printer-* package in Cargo.lock: nothing to check\n")

    def test_a_source_error_fails_without_asking(self) -> None:
        errors = run({"Cargo.lock": lock(("mb-printer-core", None))}, statuses())
        self.assertEqual(len(errors), 1)
        self.assertIn("comes from a path", errors[0])


class Main(unittest.TestCase):
    def remedy(self, result: revision.Report) -> tuple[int, str]:
        stderr = io.StringIO()
        with mock.patch.object(revision, "check", return_value=result), contextlib.redirect_stderr(stderr):
            code = revision.main()
        return code, stderr.getvalue()

    def test_no_answer_names_its_own_remedy(self) -> None:
        code, stderr = self.remedy(revision.Report([], ["Cargo.lock: x: could not check commit y"]))
        self.assertEqual(code, 1)
        self.assertIn("GitHub did not answer; re-run the job, or set GITHUB_TOKEN locally.", stderr)
        self.assertNotIn("Pin mb-printer-core", stderr)

    def test_a_wrong_pin_names_the_pin_remedy(self) -> None:
        code, stderr = self.remedy(revision.Report(["Cargo.lock: x: commit y is not on main"], []))
        self.assertEqual(code, 1)
        self.assertIn("Pin mb-printer-core to a merged commit", stderr)
        self.assertNotIn("GitHub did not answer", stderr)

    def test_all_good_passes(self) -> None:
        self.assertEqual(self.remedy(revision.Report([], [])), (0, ""))


class CompareStatus(unittest.TestCase):
    """compare_status on a mocked urlopen, without waiting between tries."""

    def call(self, opener: Opener) -> tuple[str | BaseException, list[float]]:
        slept: list[float] = []
        with contextlib.redirect_stderr(io.StringIO()):
            try:
                result: str | BaseException = revision.compare_status(ON_MAIN, opener, slept.append)
            except (revision.NotFound, revision.Unavailable) as error:
                result = error
        return result, slept

    def test_the_status_of_an_answer(self) -> None:
        opener = Opener({"status": "behind", "behind_by": 3})
        self.assertEqual(self.call(opener), ("behind", []))
        self.assertEqual(opener.calls, 1)

    def test_404_is_an_unknown_commit_at_once(self) -> None:
        opener = Opener(http_error(404, "Not Found"))
        result, slept = self.call(opener)
        self.assertIsInstance(result, revision.NotFound)
        self.assertEqual((opener.calls, slept), (1, []))

    def test_403_is_final(self) -> None:
        opener = Opener(http_error(403, "rate limit exceeded"))
        result, slept = self.call(opener)
        self.assertIsInstance(result, revision.Unavailable)
        self.assertIn("403 rate limit exceeded", str(result))
        self.assertEqual((opener.calls, slept), (1, []))

    def test_429_is_tried_three_times(self) -> None:
        opener = Opener(*[http_error(429, "Too Many Requests")] * 3)
        result, slept = self.call(opener)
        self.assertIsInstance(result, revision.Unavailable)
        self.assertIn("429 Too Many Requests (attempt 3)", str(result))
        self.assertEqual((opener.calls, slept), (3, list(revision.RETRY_DELAYS)))

    def test_a_500_then_an_answer_passes(self) -> None:
        opener = Opener(http_error(500, "Internal Server Error"), http_error(502, "Bad Gateway"), {"status": "identical"})
        self.assertEqual(self.call(opener), ("identical", list(revision.RETRY_DELAYS)))
        self.assertEqual(opener.calls, 3)

    def test_no_connection_is_tried_again(self) -> None:
        opener = Opener(urllib.error.URLError("Name or service not known"), {"status": "ahead"})
        self.assertEqual(self.call(opener), ("ahead", [revision.RETRY_DELAYS[0]]))

    def test_an_answer_without_a_status_is_no_answer(self) -> None:
        for body in ({"message": "odd"}, [], {"status": 3}, b"<html>"):
            result, slept = self.call(Opener(body))
            self.assertIsInstance(result, revision.Unavailable, body)
            self.assertEqual(slept, [], body)


if __name__ == "__main__":
    unittest.main()
