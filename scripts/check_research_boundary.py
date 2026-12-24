#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Enforce the production SDK/research repository boundary.

Adapted from mb-printer-sdk's check for mb-studio-sdk (story E2-13, question
6): PDF files are allowed in the fixture folders, `fixtures/` and
`crates/*/fixtures/`, because PDF import and the PDF exports are tested on
them; every other banned suffix, the research paths and the 1,000,000-byte
limit stay, in the tree and in the whole history. There is no protocol
metadata check, because the printer fixtures it read stay in mb-printer-sdk.

The history scan lists the tree of every commit (story E2-14), so a blob is
checked at every path it ever had: a payload copied or renamed out of a
fixture folder, or one under a research folder, fails even when the same
bytes were also committed at an allowed path.
"""

from __future__ import annotations

import subprocess
import sys
from collections.abc import Iterable, Iterator
from pathlib import Path, PurePosixPath


ROOT = Path(__file__).resolve().parents[1]
MAX_FILE_BYTES = 1_000_000
BANNED_SUFFIXES = {
    ".7z", ".aab", ".apk", ".apks", ".bndb", ".dex", ".dll", ".dylib",
    ".elf", ".exe", ".img", ".ipa", ".iso", ".jar", ".o", ".pdf", ".rar",
    ".rom", ".so", ".sqlite", ".sqlite3", ".tar", ".tgz", ".xz", ".zip", ".zst",
}
# Suffixes allowed in the fixture folders only.
FIXTURE_SUFFIXES = {".pdf"}
BANNED_COMPONENTS = {
    "artifacts", "downloads", "recovered_dex", "recovered_src", "reverse",
    "brother-reverse-engineering",
}


def in_fixture_folder(path: PurePosixPath) -> bool:
    """Whether a repository path lies under `fixtures/` or `crates/*/fixtures/`."""
    parts = path.parts
    return (len(parts) > 1 and parts[0] == "fixtures") or (
        len(parts) > 3 and parts[0] == "crates" and parts[2] == "fixtures"
    )


def banned_suffix(path: PurePosixPath) -> bool:
    suffix = path.suffix.lower()
    if suffix in FIXTURE_SUFFIXES and in_fixture_folder(path):
        return False
    return suffix in BANNED_SUFFIXES


def research_path(path: PurePosixPath) -> bool:
    return any(
        component in BANNED_COMPONENTS
        or component.startswith(("recovered_dex-", "recovered_src-"))
        for component in path.parts
    )


def problems(path: PurePosixPath, size: int) -> list[str]:
    """What is wrong with a file of this size at this repository path."""
    found = []
    if size > MAX_FILE_BYTES:
        found.append("exceeds the committed SDK file-size limit")
    if banned_suffix(path):
        found.append("vendor/research payload suffix is forbidden")
    if research_path(path):
        found.append("research workspace path is forbidden")
    return found


def git(root: Path, *args: str) -> bytes:
    return subprocess.run(
        ["git", *args], cwd=root, check=True, capture_output=True
    ).stdout


def candidate_paths(root: Path) -> list[Path]:
    output = git(root, "ls-files", "--cached", "--others", "--exclude-standard", "-z")
    return [root / value.decode() for value in output.split(b"\0") if value]


def check_files(root: Path = ROOT) -> list[str]:
    errors: list[str] = []
    for path in candidate_paths(root):
        if not path.is_file():
            continue
        relative = path.relative_to(root)
        for problem in problems(PurePosixPath(relative.as_posix()), path.stat().st_size):
            errors.append(f"{relative}: {problem}")
    return errors


def tree_blobs(listing: bytes) -> Iterator[tuple[str, int, str]]:
    """The blobs of `git ls-tree -r -z --long` output: (object id, size, path)."""
    for entry in listing.split(b"\0"):
        if not entry:
            continue
        meta, _, raw_path = entry.partition(b"\t")
        _mode, object_type, object_id, raw_size = meta.decode().split()
        # Gitlinks (type commit) have no size and no content here.
        if object_type == "blob":
            yield object_id, int(raw_size), raw_path.decode("utf-8", "surrogateescape")


def check_history(root: Path, commits: Iterable[str]) -> list[str]:
    """Check every blob at every path in the trees of the given commits.

    Each (blob, path) pair is checked once, in the first listed commit that
    has it; `git rev-list` lists the newest first.
    """
    seen: set[tuple[str, str]] = set()
    errors: list[str] = []
    for commit in commits:
        for object_id, size, path in tree_blobs(
            git(root, "ls-tree", "-r", "-z", "--long", "--full-tree", commit)
        ):
            if (object_id, path) in seen:
                continue
            seen.add((object_id, path))
            for problem in problems(PurePosixPath(path), size):
                errors.append(
                    f"historical blob {object_id} ({path}, in commit {commit[:12]}): {problem}"
                )
    return errors


def check_historical_payloads(root: Path = ROOT) -> list[str]:
    commits = git(root, "rev-list", "--all").decode().split()
    return check_history(root, commits)


def main() -> int:
    errors = [*check_files(), *check_historical_payloads()]
    for error in errors:
        print(error, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
