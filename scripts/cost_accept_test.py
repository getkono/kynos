"""Tests for what `cost_accept.py` commits, what it tells the reviewer, and when
it must prepare nothing.

Over tables rendered by `cost_features.py`'s own `render_tsv`, the writer the
artifact's tables come from, so a format drift between the two fails here
rather than on a refused release. Sending the request and opening the pull
request are the workflow's, and are not covered here.

Run as `mise run cost:test`, or directly.
"""

import base64
import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import cost_accept as accept  # noqa: E402  (the path insert must come first)
import cost_features as cost  # noqa: E402

OLD = ("1.97.1 (8bab26f4f 2026-07-14)", "x86_64-unknown-linux-gnu", "cc 15.2.0")
NEW = ("1.100.1 (20ddd0171 2026-11-25)", "x86_64-unknown-linux-gnu", "cc 15.2.0")


def rows(name, floor, deltas):
    """A kind's rows: the floor's absolute, and each other row's delta."""
    kind = cost.KINDS[name]
    out = {}
    for label, delta in {kind.baseline: 0, **deltas}.items():
        if name == "codegen":
            copies, delta_copies = delta if isinstance(delta, tuple) else (delta, 0)
            out[label] = {
                "lines": floor + copies,
                "copies": 100 + delta_copies,
                "delta_lines": copies,
                "delta_copies": delta_copies,
            }
        else:
            out[label] = {"text": floor + delta, "delta": delta}
    return out


def text(name, versions, table):
    """`table` as `cost:record` writes `name`'s baseline under `versions`."""
    kind = cost.KINDS[name]
    rustc, host, cc = versions
    header = kind.header.format(
        toolchain=rustc,
        host=host,
        cc=cc,
        baseline=table[kind.baseline][kind.value],
    )
    return cost.render_tsv(header, list(kind.columns), table)


TABLES = {
    "binary": rows("binary", 1000, {"json": 0, "openapi32": 400}),
    "codegen": rows("codegen", 500, {"json": 0, "docs": 50}),
    "codec": rows("codec", 2000, {"json": 600}),
}


def artifact(directory, versions=NEW, tables=TABLES):
    """The `cost-report` artifact's three tables, written into `directory`."""
    for name, kind in cost.KINDS.items():
        (Path(directory) / kind.generated).write_text(
            text(name, versions, tables[name])
        )


class Measured(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.dir = Path(directory.name)
        artifact(self.dir)

    def refused(self, needle):
        with self.assertRaises(accept.Refused) as caught:
            accept.measured(self.dir)
        self.assertIn(needle, str(caught.exception))

    def test_the_artifact_tables_read_back_as_written(self):
        tables = accept.measured(self.dir)
        for name in cost.KINDS:
            self.assertEqual(tables[name].rows, TABLES[name])
            self.assertEqual(cost.recorded_versions(tables[name]), NEW)

    def test_an_absent_table_is_refused(self):
        (self.dir / "cost-codec.tsv").unlink()
        self.refused("`cost-codec.tsv`")

    def test_a_linked_table_is_refused(self):
        target = self.dir / "elsewhere.tsv"
        (self.dir / "cost-binary.tsv").rename(target)
        (self.dir / "cost-binary.tsv").symlink_to(target)
        self.refused("no `cost-binary.tsv`")

    def test_a_table_that_names_no_compiler_is_refused(self):
        path = self.dir / "cost-binary.tsv"
        path.write_text(
            "".join(
                line
                for line in path.read_text().splitlines(keepends=True)
                if not line.startswith("# cc:")
            )
        )
        self.refused("does not name its compilers")

    def test_a_table_without_its_floor_is_refused(self):
        path = self.dir / "cost-codec.tsv"
        path.write_text(
            "".join(
                line
                for line in path.read_text().splitlines(keepends=True)
                if not line.startswith(f"{cost.CODEC_BASELINE}\t")
            )
        )
        self.refused(f"no `{cost.CODEC_BASELINE}` row")

    def test_a_table_with_other_columns_is_refused(self):
        (self.dir / "cost-binary.tsv").write_text(
            text("codegen", NEW, TABLES["codegen"])
        )
        self.refused("has columns")


class Rendered(unittest.TestCase):
    def test_a_baseline_is_rendered_as_cost_record_writes_it(self):
        with tempfile.TemporaryDirectory() as directory:
            artifact(directory)
            tables = accept.measured(directory)
            for name, kind in cost.KINDS.items():
                self.assertEqual(
                    accept.rendered(kind, tables[name]),
                    (Path(directory) / kind.generated).read_text(),
                )


class Title(unittest.TestCase):
    def test_the_version_is_read_from_release_plz_title(self):
        self.assertEqual(accept.release_version("chore: release v0.7.0"), "0.7.0")
        self.assertEqual(
            accept.release_version("chore: release v1.2.3-rc.1"), "1.2.3-rc.1"
        )

    def test_a_title_naming_no_version_still_titles_the_commit(self):
        self.assertIsNone(accept.release_version("chore: release"))
        self.assertEqual(
            accept.title(None),
            "chore(cost): re-record the baselines for the release head",
        )

    def test_the_title_is_a_conventional_commit_headline(self):
        self.assertEqual(
            accept.title("0.7.0"),
            "chore(cost): re-record the baselines for the v0.7.0 release head",
        )


def recorded(name, versions, table):
    return cost.parse_recorded(text(name, versions, table))


class Changes(unittest.TestCase):
    def test_the_floor_compares_its_absolute_and_a_row_its_delta(self):
        kind = cost.KINDS["binary"]
        was = recorded("binary", NEW, rows("binary", 900, {"json": 0, "x": 100}))
        now = recorded("binary", NEW, rows("binary", 1000, {"json": 0, "x": 150}))
        moved, new, gone, quiet = accept.changes("binary", kind, was, now)
        # `json`'s absolute moved with the floor; its delta held.
        self.assertEqual(moved, [(cost.BASELINE, 900, 1000), ("x", 100, 150)])
        self.assertEqual((new, gone, quiet), ([], [], 0))

    def test_new_and_gone_rows_are_named_and_not_counted_as_moves(self):
        kind = cost.KINDS["binary"]
        was = recorded("binary", NEW, rows("binary", 1000, {"old": 5}))
        now = recorded("binary", NEW, rows("binary", 1000, {"fresh": 7}))
        moved, new, gone, _ = accept.changes("binary", kind, was, now)
        self.assertEqual((moved, new, gone), ([], [("fresh", 7)], ["old"]))

    def test_a_copy_count_alone_is_counted_quiet(self):
        kind = cost.KINDS["codegen"]
        was = recorded("codegen", NEW, rows("codegen", 500, {"docs": (50, 1)}))
        now = recorded("codegen", NEW, rows("codegen", 500, {"docs": (50, 2)}))
        moved, _, _, quiet = accept.changes("codegen", kind, was, now)
        self.assertEqual((moved, quiet), ([], 1))


class Digest(unittest.TestCase):
    CONTEXT = {
        "RUN_URL": "https://example.invalid/run/7",
        "RELEASE_PR": "12",
        "RELEASE_HEAD": "0123456789abcdef",
        "version": "0.7.0",
    }

    def digest(self, committed):
        with tempfile.TemporaryDirectory() as directory:
            artifact(directory)
            return accept.digest(accept.measured(directory), committed, self.CONTEXT)

    def test_a_compiler_change_is_named_and_disclaims_the_moves(self):
        said = self.digest(
            {name: recorded(name, OLD, TABLES[name]) for name in cost.KINDS}
        )
        self.assertIn(f"rustc `{OLD[0]}` → `{NEW[0]}`", said)
        self.assertIn("none of their moves is evidence about Kynos", said)
        self.assertNotIn("same compiler.**", said)

    def test_a_move_under_one_compiler_is_said_to_be_kynos(self):
        committed = {name: recorded(name, NEW, TABLES[name]) for name in cost.KINDS}
        committed["binary"] = recorded(
            "binary", NEW, rows("binary", 1000, {"json": 0, "openapi32": 300})
        )
        said = self.digest(committed)
        self.assertIn("**Numbers moved under the same compiler.**", said)
        self.assertIn("| `openapi32` | +300 | +400 | +100 | +10.00% |", said)
        self.assertNotIn("compiler changed", said)

    def test_a_moved_floor_is_shown_as_its_absolute(self):
        committed = {name: recorded(name, NEW, TABLES[name]) for name in cost.KINDS}
        committed["codec"] = recorded("codec", NEW, rows("codec", 1600, {"json": 600}))
        said = self.digest(committed)
        self.assertIn(
            f"| floor `{cost.CODEC_BASELINE}` | 1600 | 2000 | +400 | +20.00% |", said
        )

    def test_a_new_row_is_named_as_unrecorded(self):
        committed = {name: recorded(name, NEW, TABLES[name]) for name in cost.KINDS}
        committed["binary"] = recorded(
            "binary", NEW, rows("binary", 1000, {"openapi32": 400})
        )
        said = self.digest(committed)
        self.assertIn("`binary.tsv` gains rows nothing was recorded for: `json`", said)

    def test_a_table_with_no_baseline_says_so(self):
        committed = {name: recorded(name, NEW, TABLES[name]) for name in cost.KINDS}
        committed["codec"] = None
        self.assertIn("`codec.tsv` had no baseline at all", self.digest(committed))

    def test_a_run_on_the_old_compiler_splits_each_move(self):
        committed = {name: recorded(name, OLD, TABLES[name]) for name in cost.KINDS}
        committed["binary"] = recorded(
            "binary", OLD, rows("binary", 800, {"json": 0, "openapi32": 300})
        )
        middle = {
            "binary": recorded(
                "binary", OLD, rows("binary", 1100, {"json": 0, "openapi32": 350})
            )
        }
        with tempfile.TemporaryDirectory() as directory:
            artifact(directory)
            said = accept.digest(
                accept.measured(directory),
                committed,
                dict(
                    self.CONTEXT,
                    BRIDGE_URL="https://example.invalid/run/5",
                    BRIDGE_SHA="abcdef0123456789",
                ),
                middle,
            )
        self.assertIn(
            "| row | recorded | now | change | Kynos | compiler + later", said
        )
        self.assertIn(
            f"| floor `{cost.BASELINE}` | 800 | 1000 | +200 | +300 | -100 |", said
        )
        self.assertIn("| `openapi32` | +300 | +400 | +100 | +50 | +50 |", said)
        # Only `binary.tsv` was bridged, so the group cannot claim a split.
        self.assertIn("No run of `master` on the old compiler is left", said)

    def test_a_run_on_another_compiler_does_not_split(self):
        committed = {name: recorded(name, OLD, TABLES[name]) for name in cost.KINDS}
        middle = {name: recorded(name, NEW, TABLES[name]) for name in cost.KINDS}
        self.assertEqual(accept.bridged(committed, middle), {})
        self.assertEqual(
            set(
                accept.bridged(
                    committed,
                    {name: recorded(name, OLD, TABLES[name]) for name in cost.KINDS},
                )
            ),
            set(cost.KINDS),
        )

    def test_the_digest_says_what_merging_decides_and_what_follows(self):
        said = self.digest(
            {name: recorded(name, OLD, TABLES[name]) for name in cost.KINDS}
        )
        self.assertIn("**Merging accepts the cost. Closing sends it back**", said)
        self.assertIn("close and reopen this pull request to run CI", said)
        self.assertIn("Release-plz refreshes #12", said)
        self.assertIn("(https://example.invalid/run/7)", said)


class Main(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.temp = Path(directory.name)
        self.report = self.temp / "report"
        self.report.mkdir()
        self.checkout = self.temp / "checkout"
        self.baselines = self.checkout / cost.COST.relative_to(cost.ROOT)
        self.baselines.mkdir(parents=True)
        self.output = self.temp / "output"
        self.output.touch()
        self.environment = {
            "REPORT": str(self.report),
            "RUN_ID": "7",
            "RUN_URL": "https://example.invalid/run/7",
            "RELEASE_PR": "12",
            "RELEASE_TITLE": "chore: release v0.7.0",
            "RELEASE_HEAD": "0123456789abcdef",
            "HEAD": "fedcba9876543210",
            "GITHUB_REPOSITORY": "owner/repo",
            "RUNNER_TEMP": str(self.temp),
            "GITHUB_OUTPUT": str(self.output),
        }

    def commit(self, versions, tables=TABLES):
        for name, kind in cost.KINDS.items():
            (self.baselines / kind.baseline_tsv).write_text(
                text(name, versions, tables[name])
            )

    def run_main(self):
        said = io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            code = accept.main(self.environment, self.checkout)
        outputs = dict(
            line.split("=", 1) for line in self.output.read_text().splitlines()
        )
        return code, outputs, said.getvalue()

    def test_baselines_that_already_hold_the_run_prepare_nothing(self):
        artifact(self.report)
        self.commit(NEW)
        code, outputs, said = self.run_main()
        self.assertEqual((code, outputs), (0, {}))
        self.assertIn("already holds", said)

    def test_a_refused_run_prepares_one_commit_of_the_moved_baselines(self):
        artifact(self.report)
        self.commit(NEW)
        moved = dict(TABLES, codec=rows("codec", 1600, {"json": 600}))
        (self.baselines / cost.CODEC_TSV).write_text(text("codec", NEW, moved["codec"]))
        code, outputs, _ = self.run_main()
        self.assertEqual(code, 0)
        self.assertEqual(outputs["branch"], "chore/cost-accept-7")
        self.assertEqual(
            outputs["title"],
            "chore(cost): re-record the baselines for the v0.7.0 release head",
        )
        sent = json.loads(Path(outputs["request"]).read_text())["variables"]["input"]
        self.assertEqual(sent["expectedHeadOid"], "fedcba9876543210")
        self.assertEqual(
            sent["branch"],
            {
                "repositoryNameWithOwner": "owner/repo",
                "branchName": "chore/cost-accept-7",
            },
        )
        self.assertEqual(sent["message"]["headline"], outputs["title"])
        additions = {
            change["path"]: base64.b64decode(change["contents"]).decode()
            for change in sent["fileChanges"]["additions"]
        }
        self.assertEqual(
            additions,
            {
                f"crates/kynos/cost/{cost.CODEC_TSV}": (
                    self.report / "cost-codec.tsv"
                ).read_text()
            },
        )
        self.assertIn("## What you are accepting", Path(outputs["body"]).read_text())

    def test_an_unreadable_artifact_prepares_nothing_and_fails(self):
        self.commit(OLD)
        code, outputs, said = self.run_main()
        self.assertEqual((code, outputs), (1, {}))
        self.assertIn("cost:accept: the artifact holds no", said)


if __name__ == "__main__":
    unittest.main()
