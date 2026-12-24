#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Check that the mb-printer-sdk revision the tests build is on its `main`.

Tests use mb-printer-core as a dev-dependency at a git revision of
mb-printer-sdk's `main` (story E2-13, question 5). This check (story E2-14)
reads every `mb-printer-*` package of `Cargo.lock` and of each build tool's
lock file, fails unless it comes from MakersBrain/mb-printer-sdk at a full
commit, and asks GitHub's compare API whether that commit is on `main`, as
mb-studio's CI does for its SDK pin: `compare/main...<sha>` answers
`identical` or `behind` for a commit on `main`, `ahead` or `diverged` for one
that is not, and 404 for one GitHub does not have.

GITHUB_TOKEN or GH_TOKEN, when set, authenticates the calls; the repository
is public, so a token only raises the rate limit.
"""

from __future__ import annotations

import json
import os
import re
import sys
import tomllib
import urllib.error
import urllib.request
from collections.abc import Callable
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LOCKS = ["Cargo.lock", "tools/generate-types/Cargo.lock"]
REPOSITORY = "MakersBrain/mb-printer-sdk"
PRINTER_CRATE = re.compile(r"^mb-printer(-|$)")
# git+https://github.com/MakersBrain/mb-printer-sdk[.git][?rev=...]#<commit>
SOURCE = re.compile(
    r"^git\+https://github\.com/" + re.escape(REPOSITORY) + r"(?:\.git)?(?:\?[^#]*)?#([0-9a-f]{40})$"
)
ON_MAIN = {"identical", "behind"}


class NotFound(Exception):
    """GitHub has no such commit in the repository."""


class Unavailable(Exception):
    """GitHub gave no answer on the commit: rate limit, outage, network."""


def pinned_commits(lock_text: str, lock_name: str) -> tuple[dict[str, list[str]], list[str]]:
    """The commits of the printer packages of one lock file, and what is wrong with them.

    Returns {commit: ["<lock>: <package> <version>", ...]} and a list of errors
    for printer packages that do not come from the repository at a commit.
    """
    commits: dict[str, list[str]] = {}
    errors: list[str] = []
    for package in tomllib.loads(lock_text).get("package", []):
        name = package["name"]
        if not PRINTER_CRATE.match(name):
            continue
        label = f"{lock_name}: {name} {package.get('version', '')}".rstrip()
        source = package.get("source")
        match = SOURCE.match(source or "")
        if not match:
            errors.append(
                f"{label} comes from {source or 'a path'}, not from a commit of "
                f"https://github.com/{REPOSITORY}"
            )
            continue
        commits.setdefault(match.group(1), []).append(label)
    return commits, errors


def compare_status(commit: str) -> str:
    """GitHub's status of `compare/main...<commit>` in the repository."""
    request = urllib.request.Request(
        f"https://api.github.com/repos/{REPOSITORY}/compare/main...{commit}?per_page=1",
        headers={
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2022-11-28",
            "User-Agent": "mb-studio-sdk-ci",
        },
    )
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)["status"]
    except urllib.error.HTTPError as error:
        if error.code == 404:
            raise NotFound(commit) from error
        raise Unavailable(f"GitHub answered {error.code} {error.reason}") from error
    except (urllib.error.URLError, TimeoutError) as error:
        raise Unavailable(f"GitHub could not be reached: {error}") from error


def check(locks: dict[str, str], status: Callable[[str], str] = compare_status) -> list[str]:
    """Errors for every printer package not at a commit on mb-printer-sdk main."""
    commits: dict[str, list[str]] = {}
    errors: list[str] = []
    for lock_name, text in locks.items():
        found, problems = pinned_commits(text, lock_name)
        errors += problems
        for commit, labels in found.items():
            commits.setdefault(commit, []).extend(labels)
    for commit, labels in commits.items():
        users = ", ".join(labels)
        try:
            result = status(commit)
        except NotFound:
            errors.append(f"{users}: commit {commit} is not in {REPOSITORY}")
            continue
        except Unavailable as error:
            errors.append(f"{users}: could not check commit {commit}: {error}")
            continue
        if result in ON_MAIN:
            print(f"{users}: commit {commit} is on {REPOSITORY} main ({result})")
        else:
            errors.append(f"{users}: commit {commit} is not on {REPOSITORY} main ({result})")
    return errors


def main() -> int:
    locks = {name: (ROOT / name).read_text() for name in LOCKS if (ROOT / name).is_file()}
    errors = check(locks)
    for error in errors:
        print(f"::error::{error}", file=sys.stderr)
    if errors:
        print(
            "Pin mb-printer-core to a merged commit of mb-printer-sdk main (merge the SDK change "
            "first): change the rev in "
            "crates/mb-studio-render/Cargo.toml and tools/convert-v5/Cargo.toml, then run "
            "cargo update -p mb-printer-core.",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
