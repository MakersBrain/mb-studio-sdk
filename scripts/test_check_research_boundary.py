# SPDX-License-Identifier: AGPL-3.0-or-later
"""Unit tests for check_research_boundary.py.

Run: python3 -m unittest discover -s scripts -p 'test_*.py'
"""

from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path, PurePosixPath

import check_research_boundary as boundary


class Repository:
    """A scratch git repository whose commits the tests write one by one."""

    def __init__(self, root: Path) -> None:
        self.root = root
        self.git("init", "--quiet", "--initial-branch=main")

    def git(self, *args: str) -> str:
        env = {
            **os.environ,
            "GIT_AUTHOR_NAME": "Test", "GIT_AUTHOR_EMAIL": "test@example.invalid",
            "GIT_COMMITTER_NAME": "Test", "GIT_COMMITTER_EMAIL": "test@example.invalid",
            "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
        }
        return subprocess.run(
            ["git", *args], cwd=self.root, env=env, check=True, capture_output=True, text=True
        ).stdout

    def commit(
        self, message: str, write: dict[str, bytes] | None = None, remove: tuple[str, ...] = ()
    ) -> str:
        write = write or {}
        for name, content in write.items():
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
        if write:
            self.git("add", "--", *write)
        if remove:
            self.git("rm", "--quiet", "--", *remove)
        self.git("commit", "--quiet", "--allow-empty", "-m", message)
        return self.git("rev-parse", "HEAD").strip()


class Rules(unittest.TestCase):
    def test_pdf_is_allowed_in_the_fixture_folders_only(self) -> None:
        self.assertEqual(boundary.problems(PurePosixPath("fixtures/v5/a.pdf"), 10), [])
        self.assertEqual(boundary.problems(PurePosixPath("crates/mb-studio-render/fixtures/v5/a.PDF"), 10), [])
        self.assertTrue(boundary.problems(PurePosixPath("docs/a.pdf"), 10))
        # A crate's own fixtures, not any folder named fixtures.
        self.assertTrue(boundary.problems(PurePosixPath("crates/fixtures/a.pdf"), 10))
        self.assertTrue(boundary.problems(PurePosixPath("tools/convert-v5/fixtures/a.pdf"), 10))

    def test_other_payload_suffixes_are_banned_everywhere(self) -> None:
        self.assertTrue(boundary.problems(PurePosixPath("fixtures/v5/a.zip"), 10))
        self.assertTrue(boundary.problems(PurePosixPath("lib.so"), 10))

    def test_research_folders_and_size_limit(self) -> None:
        self.assertIn(
            "research workspace path is forbidden",
            boundary.problems(PurePosixPath("notes/reverse/a.txt"), 10),
        )
        self.assertTrue(boundary.problems(PurePosixPath("recovered_src-2026/a.java"), 10))
        self.assertEqual(boundary.problems(PurePosixPath("a.txt"), boundary.MAX_FILE_BYTES), [])
        self.assertEqual(
            boundary.problems(PurePosixPath("a.txt"), boundary.MAX_FILE_BYTES + 1),
            ["exceeds the committed SDK file-size limit"],
        )

    def test_tree_blobs_parses_ls_tree_long_output(self) -> None:
        listing = (
            b"100644 blob " + b"a" * 40 + b"     12\tdocs/with space.md\0"
            b"160000 commit " + b"b" * 40 + b"       -\tvendor/module\0"
        )
        self.assertEqual(
            list(boundary.tree_blobs(listing)), [("a" * 40, 12, "docs/with space.md")]
        )


class History(unittest.TestCase):
    def setUp(self) -> None:
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.repo = Repository(Path(self.scratch.name))
        self.repo.commit("start", {"README.md": b"readme\n", "fixtures/v5/in.pdf": b"%PDF-1.7 fixture\n"})

    def scan(self) -> list[str]:
        return boundary.check_historical_payloads(self.repo.root)

    def test_clean_history_passes(self) -> None:
        self.assertEqual(self.scan(), [])
        self.assertEqual(boundary.check_files(self.repo.root), [])

    def test_a_fixture_pdf_copied_out_of_the_fixtures_fails(self) -> None:
        # The same blob at an allowed path and at a banned one: a scan that
        # keeps one path per blob may see only the allowed one.
        self.repo.commit("copy", {"docs/in.pdf": b"%PDF-1.7 fixture\n"})
        self.repo.commit("drop the copy", remove=("docs/in.pdf",))
        errors = self.scan()
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("(docs/in.pdf, in commit ", errors[0])
        self.assertIn("payload suffix is forbidden", errors[0])
        self.assertEqual(boundary.check_files(self.repo.root), [])

    def test_a_fixture_pdf_renamed_out_of_the_fixtures_fails(self) -> None:
        self.repo.commit("move", {"notes/in.pdf": b"%PDF-1.7 fixture\n"}, remove=("fixtures/v5/in.pdf",))
        self.repo.commit("move back", {"fixtures/v5/in.pdf": b"%PDF-1.7 fixture\n"}, remove=("notes/in.pdf",))
        errors = self.scan()
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("notes/in.pdf", errors[0])

    def test_a_deleted_research_folder_fails(self) -> None:
        self.repo.commit("notes", {"reverse/notes.txt": b"notes\n"})
        self.repo.commit("drop them", remove=("reverse/notes.txt",))
        errors = self.scan()
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("(reverse/notes.txt, in commit ", errors[0])
        self.assertIn("research workspace path is forbidden", errors[0])

    def test_a_deleted_large_blob_fails(self) -> None:
        self.repo.commit("big", {"data/big.bin": b"\0" * (boundary.MAX_FILE_BYTES + 1)})
        self.repo.commit("drop it", remove=("data/big.bin",))
        errors = self.scan()
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("file-size limit", errors[0])

    def test_a_payload_only_on_another_branch_fails(self) -> None:
        self.repo.git("checkout", "--quiet", "-b", "side")
        self.repo.commit("side", {"tools/x.exe": b"MZ"})
        self.repo.git("checkout", "--quiet", "main")
        errors = self.scan()
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("tools/x.exe", errors[0])

    def test_each_blob_and_path_is_reported_once(self) -> None:
        self.repo.commit("payload", {"reverse/a.txt": b"a\n"})
        self.repo.commit("unrelated", {"README.md": b"readme 2\n"})
        self.repo.commit("unrelated again", {"README.md": b"readme 3\n"})
        self.assertEqual(len(self.scan()), 1)

    def test_the_working_tree_is_checked_too(self) -> None:
        (self.repo.root / "downloads").mkdir()
        (self.repo.root / "downloads" / "a.txt").write_text("untracked\n")
        errors = boundary.check_files(self.repo.root)
        self.assertEqual(errors, ["downloads/a.txt: research workspace path is forbidden"])


if __name__ == "__main__":
    unittest.main()
