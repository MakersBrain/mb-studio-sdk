# SPDX-License-Identifier: AGPL-3.0-or-later
"""Unit tests for check_wasm_size.py.

Run: python3 -m unittest discover -s scripts -p 'test_*.py'
"""

from __future__ import annotations

import contextlib
import io
import json
import re
import tempfile
import unittest
from pathlib import Path

import check_wasm_size

STUDIO = "crates/mb-studio-wasm/pkg/web/mb_studio_wasm_bg.wasm"
PDF = "crates/mb-studio-wasm/pkg/web/mb_studio_pdf_bg.wasm"
TRIGGER = "the module that opens a document is over 2 MB brotli"
WORKFLOW = check_wasm_size.ROOT / ".github" / "workflows" / "ci.yml"


def ceilings(**overrides: object) -> dict:
    """A test ceilings file: the Studio module warns past 2,000,000 bytes brotli."""
    studio = {
        "name": "The Studio module",
        "raw": 6_000_000,
        "brotli": 2_500_000,
        "warnAbove": {"brotli": 2_000_000, "message": TRIGGER},
    }
    studio.update(overrides)
    return {"modules": {STUDIO: studio, PDF: {"name": "The PDF module", "raw": 4_000_000, "brotli": 1_500_000}}}


def sizes(studio: tuple[int, int] = (3_000_000, 900_000), pdf: tuple[int, int] = (3_500_000, 1_200_000)) -> dict:
    return {STUDIO: {"raw": studio[0], "brotli": studio[1]}, PDF: {"raw": pdf[0], "brotli": pdf[1]}}


def run(sizes_data: object, ceilings_data: object) -> tuple[int, list[str]]:
    """main() on the two files written out: its exit code and its output lines."""
    with tempfile.TemporaryDirectory() as folder:
        sizes_file = Path(folder, "wasm-sizes.json")
        ceilings_file = Path(folder, "wasm-size-ceilings.json")
        for path, data in ((sizes_file, sizes_data), (ceilings_file, ceilings_data)):
            if data is not None:
                path.write_text(data if isinstance(data, str) else json.dumps(data))
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = check_wasm_size.main(["--sizes", str(sizes_file), "--ceilings", str(ceilings_file)])
    return code, output.getvalue().splitlines()


def annotations(lines: list[str], command: str) -> list[str]:
    return [line for line in lines if line.startswith(f"::{command}::")]


def job(workflow: str, name: str) -> tuple[list[str], list[str]]:
    """A job of a workflow, read without a YAML parser: its lines before steps:,
    and its steps, each the text of one list item without its comment lines."""
    lines = workflow.splitlines()
    start = lines.index(f"  {name}:")
    # The job ends at the next line indented as a job, or at the end.
    end = next((at for at in range(start + 1, len(lines)) if re.match(r"  \S", lines[at])), len(lines))
    body = lines[start + 1 : end]
    steps_at = body.index("    steps:")
    steps: list[str] = []
    for line in body[steps_at + 1 :]:
        if line.lstrip().startswith("#"):
            continue
        if line.startswith("      - "):
            steps.append(line)
        elif steps:
            steps[-1] += "\n" + line
    return body[:steps_at], steps


class Ceilings(unittest.TestCase):
    def test_passes_modules_under_their_ceilings(self) -> None:
        code, lines = run(sizes(), ceilings())
        self.assertEqual(code, 0)
        self.assertEqual(annotations(lines, "error"), [])
        self.assertEqual(annotations(lines, "warning"), [])
        self.assertIn(f"{STUDIO}: 3,000,000 bytes raw of 6,000,000, 900,000 bytes brotli of 2,500,000", lines)

    def test_passes_a_module_exactly_at_its_ceilings(self) -> None:
        code, lines = run(sizes(pdf=(4_000_000, 1_500_000)), ceilings())
        self.assertEqual(code, 0)
        self.assertEqual(annotations(lines, "error"), [])

    def test_fails_a_module_one_byte_over_its_raw_ceiling(self) -> None:
        code, lines = run(sizes(pdf=(4_000_001, 1_200_000)), ceilings())
        self.assertEqual(code, 1)
        self.assertEqual(
            annotations(lines, "error"),
            [f"::error::The PDF module ({PDF}) is 4,000,001 bytes raw, 1 over its ceiling of 4,000,000"],
        )

    def test_fails_a_module_one_byte_over_its_brotli_ceiling(self) -> None:
        code, lines = run(sizes(studio=(3_000_000, 2_500_001)), ceilings())
        self.assertEqual(code, 1)
        self.assertIn(
            f"::error::The Studio module ({STUDIO}) is 2,500,001 bytes brotli, 1 over its ceiling of 2,500,000",
            annotations(lines, "error"),
        )

    def test_reports_every_module_over_a_ceiling(self) -> None:
        code, lines = run(sizes(studio=(6_000_001, 900_000), pdf=(3_500_000, 1_500_001)), ceilings())
        self.assertEqual(code, 1)
        self.assertEqual(len(annotations(lines, "error")), 2)

    def test_fails_a_module_the_build_wrote_without_a_ceiling(self) -> None:
        extra = "crates/mb-studio-wasm/pkg/web/mb_studio_inline_bg.wasm"
        measured = {**sizes(), extra: {"raw": 1, "brotli": 1}}
        code, lines = run(measured, ceilings())
        self.assertEqual(code, 1)
        self.assertTrue(annotations(lines, "error")[0].startswith(f"::error::{extra} has no ceiling"))

    def test_fails_a_module_with_a_ceiling_the_build_did_not_write(self) -> None:
        measured = sizes()
        del measured[PDF]
        code, lines = run(measured, ceilings())
        self.assertEqual(code, 1)
        self.assertEqual(
            annotations(lines, "error"),
            [f"::error::The PDF module ({PDF}) was not measured: the build did not write it"],
        )


class Warnings(unittest.TestCase):
    def test_warns_past_the_trigger_and_passes_under_the_ceiling(self) -> None:
        code, lines = run(sizes(studio=(3_000_000, 2_000_001)), ceilings())
        self.assertEqual(code, 0)
        self.assertEqual(
            annotations(lines, "warning"),
            [f"::warning::The Studio module ({STUDIO}) is 2,000,001 bytes brotli, over 2,000,000: {TRIGGER}"],
        )

    def test_does_not_warn_at_the_trigger(self) -> None:
        code, lines = run(sizes(studio=(3_000_000, 2_000_000)), ceilings())
        self.assertEqual(code, 0)
        self.assertEqual(annotations(lines, "warning"), [])

    def test_warns_and_fails_past_a_trigger_that_is_the_ceiling(self) -> None:
        code, lines = run(sizes(studio=(3_000_000, 2_000_001)), ceilings(brotli=2_000_000))
        self.assertEqual(code, 1)
        self.assertEqual(len(annotations(lines, "warning")), 1)
        self.assertEqual(len(annotations(lines, "error")), 1)

    def test_escapes_the_characters_workflow_commands_reserve(self) -> None:
        self.assertEqual(
            check_wasm_size.annotation("warning", "10 % more\nand more"), "::warning::10 %25 more%0Aand more"
        )
        self.assertEqual(check_wasm_size.annotation("error", "one\rtwo\r\nthree"), "::error::one%0Dtwo%0D%0Athree")


class BadFiles(unittest.TestCase):
    def test_fails_without_a_sizes_file(self) -> None:
        code, lines = run(None, ceilings())
        self.assertEqual(code, 1)
        self.assertIn("wasm-sizes.json does not exist; npm run build in crates/mb-studio-wasm writes it", lines[0])

    def test_fails_on_a_sizes_file_that_is_not_json(self) -> None:
        code, lines = run("{", ceilings())
        self.assertEqual(code, 1)
        self.assertIn("is not JSON", lines[0])

    def test_fails_on_a_size_that_is_not_a_number_of_bytes(self) -> None:
        for value in (None, -1, 1.5, True, "1"):
            measured = sizes()
            measured[STUDIO]["brotli"] = value
            code, lines = run(measured, ceilings())
            self.assertEqual(code, 1, value)
            self.assertIn(f"{STUDIO} brotli is {json.dumps(value)}, not a number of bytes", lines[0])

    def test_fails_on_a_ceiling_without_a_brotli_size(self) -> None:
        limits = ceilings()
        del limits["modules"][PDF]["brotli"]
        code, lines = run(sizes(), limits)
        self.assertEqual(code, 1)
        self.assertIn(f"{PDF} brotli is null, not a number of bytes", lines[0])

    def test_fails_on_a_misspelt_ceiling_key(self) -> None:
        code, lines = run(sizes(), ceilings(brotl=1))
        self.assertEqual(code, 1)
        self.assertIn("has unknown keys ['brotl']", lines[0])

    def test_fails_on_a_warning_without_a_size_or_a_message(self) -> None:
        for warn in ({"message": TRIGGER}, {"brotli": 2_000_000}, {"brotli": 2_000_000, "message": ""}):
            code, lines = run(sizes(), ceilings(warnAbove=warn))
            self.assertEqual(code, 1, warn)
            self.assertIn("warnAbove needs a raw or brotli size and a message", lines[0])


class RepositoryCeilings(unittest.TestCase):
    """scripts/wasm-size-ceilings.json, the file CI checks the build against."""

    def setUp(self) -> None:
        data = json.loads(check_wasm_size.CEILINGS.read_text())
        self.modules = data["modules"]
        self.ceilings = check_wasm_size.read_ceilings(data, "scripts/wasm-size-ceilings.json")

    def test_names_both_modules_the_package_ships(self) -> None:
        self.assertEqual(set(self.ceilings), {STUDIO, PDF})

    def test_holds_the_studio_module_to_e2_05_and_warns_at_s3s_trigger(self) -> None:
        studio = self.ceilings[STUDIO]
        self.assertEqual(studio.limits, {"raw": 6_100_000, "brotli": 2_000_000})
        self.assertEqual(studio.warn_above, {"brotli": 2_000_000})

    def test_sets_the_pdf_ceiling_ten_percent_over_its_measured_size(self) -> None:
        measured = self.modules[PDF]["measured"]
        for measure in check_wasm_size.MEASURES:
            # Rounded up to a whole byte.
            self.assertEqual(self.ceilings[PDF].limits[measure], -(-measured[measure] * 11 // 10), measure)


class Workflow(unittest.TestCase):
    """CI's npm-wasm-runtime job, which checks the modules it builds."""

    def setUp(self) -> None:
        self.head, self.steps = job(WORKFLOW.read_text(), "npm-wasm-runtime")

    def test_runs_the_check_after_npm_run_build(self) -> None:
        builds = [at for at, step in enumerate(self.steps) if re.search(r"(?m)^\s*- run: npm run build$", step)]
        checks = [at for at, step in enumerate(self.steps) if "check_wasm_size.py" in step]
        self.assertEqual(len(builds), 1, builds)
        self.assertEqual(len(checks), 1, checks)
        self.assertGreater(checks[0], builds[0])
        check = self.steps[checks[0]]
        self.assertRegex(check, r"(?m)^\s+run: python3 \.\./\.\./scripts/check_wasm_size\.py$")
        # Nothing skips the step or lets the job pass when it fails.
        for key in ("if:", "continue-on-error:", "working-directory:"):
            self.assertNotIn(key, check)
        self.assertNotIn("continue-on-error:", "\n".join(self.head))

    def test_runs_the_script_from_the_jobs_working_directory(self) -> None:
        self.assertIn("        working-directory: crates/mb-studio-wasm", self.head)
        script = check_wasm_size.ROOT / "crates" / "mb-studio-wasm" / "../../scripts/check_wasm_size.py"
        self.assertEqual(script.resolve(), Path(check_wasm_size.__file__).resolve())


if __name__ == "__main__":
    unittest.main()
