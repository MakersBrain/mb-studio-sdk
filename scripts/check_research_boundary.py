#!/usr/bin/env python3
"""Enforce the production SDK/research repository boundary.

Adapted from mb-printer-sdk's check for mb-studio-sdk (story E2-13, question
6): PDF files are allowed in the fixture folders, `fixtures/` and
`crates/*/fixtures/`, because PDF import and the PDF exports are tested on
them; every other banned suffix, the research paths and the 1,000,000-byte
limit stay, in the tree and in the whole history. There is no protocol
metadata check, because the printer fixtures it read stay in mb-printer-sdk.
"""

from __future__ import annotations

import subprocess
import sys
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


def candidate_paths() -> list[Path]:
    result = subprocess.run(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
        cwd=ROOT,
        check=True,
        capture_output=True,
    )
    return [ROOT / value.decode() for value in result.stdout.split(b"\0") if value]


def check_files() -> list[str]:
    errors: list[str] = []
    for path in candidate_paths():
        if not path.is_file():
            continue
        relative = path.relative_to(ROOT)
        if path.stat().st_size > MAX_FILE_BYTES:
            errors.append(f"{relative}: exceeds the committed SDK file-size limit")
        if banned_suffix(PurePosixPath(relative.as_posix())):
            errors.append(f"{relative}: vendor/research payload suffix is forbidden")
        if any(
            component in BANNED_COMPONENTS
            or component.startswith(("recovered_dex-", "recovered_src-"))
            for component in relative.parts
        ):
            errors.append(f"{relative}: research workspace path is forbidden")
    return errors


def check_historical_payloads() -> list[str]:
    objects = subprocess.run(
        ["git", "rev-list", "--objects", "--all"],
        cwd=ROOT,
        check=True,
        capture_output=True,
    )
    inspected = subprocess.run(
        [
            "git",
            "cat-file",
            "--batch-check=%(objecttype) %(objectname) %(objectsize) %(rest)",
        ],
        cwd=ROOT,
        check=True,
        input=objects.stdout,
        capture_output=True,
    )
    errors: list[str] = []
    for raw_line in inspected.stdout.splitlines():
        object_type, object_id, raw_size, *path_parts = raw_line.decode().split(" ", 3)
        if object_type != "blob":
            continue
        path = path_parts[0] if path_parts else "<unknown-path>"
        size = int(raw_size)
        if size > MAX_FILE_BYTES:
            errors.append(
                f"historical blob {object_id} ({path}) exceeds the committed SDK file-size limit"
            )
        if banned_suffix(PurePosixPath(path)):
            errors.append(f"historical blob {object_id} ({path}) has a forbidden payload suffix")
    return errors


def main() -> int:
    errors = [*check_files(), *check_historical_payloads()]
    for error in errors:
        print(error, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
