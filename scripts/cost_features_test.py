"""Tests for the pure half of `cost_features.py`: its parsers and its report.

Everything under test here reads text and returns a number or a string. The
half that shells out to `cargo` is deliberately absent: a sweep is fifty builds
and testing it would test cargo, while a parser regression is silent -- it
yields a plausible wrong attribution and exits zero. `DISAMBIGUATOR` is the
sharpest case: a pattern for a crate id that also matches a float slice
collapses two functions onto one key.

`LLVM_LINES_SAMPLE` is captured output rather than invented: `cargo llvm-lines
--package kynos --example cost_fixture --color never --sort lines
--no-default-features --features openapi31` at 0.4.48, whose `(TOTAL)` is the
`openapi31` row of the committed `crates/kynos/cost/codegen.tsv`. Its column
widths, its two parenthesised shares per column and its bare integer total are
the tool's, not a guess at them. `LLVM_SIZE_SAMPLE` is captured the same way,
whole: `llvm-size -A` from the 1.97.1 toolchain's `llvm-tools` (LLVM 22.1.6)
over that point's `--release` build of the fixture. The float-slice row is the
one line here that is constructed, and it is marked as such: no target in this workspace
instantiates a float-slice generic today, which is exactly why that defect was
a wrong number waiting rather than a wrong number.

The codec half is tested for a different exposure. Its parsing is the binary
half's, but its *point list* and its baseline label are its own, and both are
places a wrong answer looks right: a sweep whose points drifted from the six
`mise run lint:codecs` builds would measure a set nothing lints, and a report
that ranked against `openapi31` rather than against the fixture's floor would
print a plausible table of the wrong subtraction. Both are asserted here, and so
is `measure_binary` over captured tool output both ways: the `.text` it reads,
and the refusals it gained with the codec half — a build that named no
artifact, and an `llvm-size` that printed no `.text`.

`main` is reached with the sweeps stubbed out, for what only it decides: which
`--kind` runs which sweep and writes which table, the baseline
`KYNOS_COST=overwrite` records, and the release gate's exit code, which is what
makes a release pull request red, so it is asserted where it is decided rather
than inferred from the pure verdict beneath it.

Run it as `mise run cost:test`, or directly. There is no Python test runner in
this repository and `unittest` needs none.
"""

import contextlib
import io
import os
import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from collections import namedtuple
from pathlib import Path
from unittest import mock

# Before the import below, and before anything else can trigger one: a run,
# through the task or directly, writes no `.pyc` into the tree it reads, and
# `.gitignore` covers the imports no task controls.
sys.dont_write_bytecode = True

sys.path.insert(0, str(Path(__file__).resolve().parent))

import cost_features as cost  # noqa: E402  (the path insert must come first)

# Captured from the run described in the module docstring: four of its 1590
# rows, chosen for what each one exercises, none of them altered.
LLVM_LINES_SAMPLE = """\
  Lines                Copies              Function name
  -----                ------              -------------
  50217                1590                (TOTAL)
   1608 (3.2%,  3.2%)     1 (0.1%,  0.1%)  <matchit[97f224fc0a92797f]::tree::Node<usize>>::insert
    918 (1.8%,  5.0%)     1 (0.1%,  0.1%)  <kynos[a28856ce07048254]::router::Router<(), kynos[a28856ce07048254]::middleware::catch_panic::Propagate, (), kynos[a28856ce07048254]::middleware::stack::Cons<kynos[a28856ce07048254]::middleware::limits::BodySize, ()>>>::describe
    407 (0.8%, 11.6%)     1 (0.1%,  0.5%)  core[37f591cfbe66b0b1]::str::pattern::simd_contains
      1 (0.0%,100.0%)     1 (0.1%, 99.9%)  hashbrown[30cec78cb8082ff]::util::cold_path
"""

# The same `describe`, as a second point of the sweep prints it: same program,
# different enabled features, therefore a different `StableCrateId`.
DESCRIBE_AT_ANOTHER_POINT = """\
  Lines                Copies              Function name
  -----                ------              -------------
  50318                1590                (TOTAL)
    918 (1.8%,  5.0%)     1 (0.1%,  0.1%)  <kynos[7c2f01aa9b3d5e60]::router::Router<(), kynos[7c2f01aa9b3d5e60]::middleware::catch_panic::Propagate, (), kynos[7c2f01aa9b3d5e60]::middleware::stack::Cons<kynos[7c2f01aa9b3d5e60]::middleware::limits::BodySize, ()>>>::describe
"""

# Constructed, not captured -- see the module docstring.
FLOAT_SLICES = """\
  Lines                Copies              Function name
  -----                ------              -------------
    120                   2                (TOTAL)
     70 (58.3%, 58.3%)     1 (50.0%, 50.0%)  <[f64] as core[37f591cfbe66b0b1]::fmt::Debug>::fmt
     50 (41.7%,100.0%)     1 (50.0%,100.0%)  <[f32] as core[37f591cfbe66b0b1]::fmt::Debug>::fmt
"""

LLVM_SIZE_SAMPLE = """\
target/release/examples/cost_fixture  :
section                      size      addr
.interp                        28       736
.note.ABI-tag                  32       764
.note.gnu.build-id             36       796
.dynsym                      1560       832
.gnu.version                  130      2392
.gnu.version_r                272      2524
.gnu.hash                      28      2800
.dynstr                       956      2828
.rela.dyn                   18096      3784
.rela.plt                      48     21880
.gcc_except_table           40764     21928
.rodata                     65072     62720
.eh_frame_hdr               11644    127792
.eh_frame                   86408    139440
.text                     1052028    229952
.init                          27   1281980
.fini                          13   1282008
.plt                           48   1282032
.tbss                          48   1282080
.data.rel.ro                13752   1286176
.fini_array                     8   1299928
.init_array                    16   1299936
.dynamic                      448   1299952
.got                          504   1300400
.got.plt                       40   1300904
.relro_padding               1584   1300944
.tm_clone_table                 0   1305040
.data                        2472   1305040
.bss                          176   1307512
.comment                      231         0
.gnu.build.attributes         324         0
.annobin.notes                247         0
Total                     1297040


"""

DESCRIBE = (
    "<kynos::router::Router<(), kynos::middleware::catch_panic::Propagate, (),"
    " kynos::middleware::stack::Cons<kynos::middleware::limits::BodySize,"
    " ()>>>::describe"
)

RECORDED_TOOLCHAIN = "1.97.1 (8bab26f4f 2026-07-14)"
RECORDED_HOST = "x86_64-unknown-linux-gnu"
RECORDED_CC = "cc (Ubuntu 13.3.0-6ubuntu2~24.04) 13.3.0"
LIVE = (RECORDED_TOOLCHAIN, RECORDED_HOST, RECORDED_CC)
OTHER_TOOLCHAIN = ("1.98.0 (0000000000 2026-09-01)", RECORDED_HOST, RECORDED_CC)
# The same rustc on a runner image whose system compiler is newer: what
# `zstd-sys` is built by moved, and nothing about Kynos did.
OTHER_CC = (RECORDED_TOOLCHAIN, RECORDED_HOST, "cc (Ubuntu 15.2.0-4ubuntu4) 15.2.0")


def binary_header(baseline):
    """The real `binary.tsv` prose, so a round-trip crosses the real format."""
    return cost.BINARY_HEADER.format(
        toolchain=RECORDED_TOOLCHAIN,
        host=RECORDED_HOST,
        cc=RECORDED_CC,
        baseline=baseline,
    )


def binary_rows(**deltas):
    """`{feature: {text, delta}}`, with the baseline point always present."""
    base = 865004
    rows = {cost.BASELINE: {"text": base, "delta": 0}}
    for label, delta in deltas.items():
        rows[label.replace("_", "-")] = {"text": base + delta, "delta": delta}
    return rows


def codegen_rows(**deltas):
    """`{feature: {lines, copies, delta_lines, delta_copies}}`, baseline first."""
    base = 50217
    rows = {
        cost.BASELINE: {
            "lines": base,
            "copies": 1590,
            "delta_lines": 0,
            "delta_copies": 0,
        }
    }
    for label, delta in deltas.items():
        rows[label.replace("_", "-")] = {
            "lines": base + delta,
            "copies": 1590,
            "delta_lines": delta,
            "delta_copies": 0,
        }
    return rows


def codegen_functions(rows):
    """One monomorphization per point, sized so its delta explains the row."""
    return {
        label: {DESCRIBE: (918 + values["delta_lines"], 1)}
        for label, values in rows.items()
    }


def written(directory, name, rows, names, header):
    """A baseline written by `write_tsv` and read back by `read_recorded`.

    Through the file rather than around it, so the round-trip crosses the same
    prose header, the same tab separator and the same integer parse the
    committed baselines do.
    """
    path = Path(directory) / name
    cost.write_tsv(path, header, names, rows)
    return cost.read_recorded(path)


def recorded_binary(directory, rows):
    """`binary.tsv` as this run's baseline, recorded by `RECORDED_TOOLCHAIN`."""
    return written(
        directory, cost.BINARY_TSV, rows, ["text", "delta"], binary_header(865004)
    )


def recorded_codegen(directory, rows):
    """`codegen.tsv` as this run's baseline, recorded by the same toolchain."""
    return written(
        directory,
        cost.CODEGEN_TSV,
        rows,
        ["lines", "copies", "delta_lines", "delta_copies"],
        cost.CODEGEN_HEADER.format(
            toolchain=RECORDED_TOOLCHAIN,
            host=RECORDED_HOST,
            cc=RECORDED_CC,
            baseline=50217,
        ),
    )


def codec_rows(**deltas):
    """`{codec: {text, delta}}` over the mounting fixture, floor row first."""
    floor = 883900
    rows = {cost.CODEC_BASELINE: {"text": floor, "delta": 0}}
    for label, delta in deltas.items():
        rows[label.replace("_", "-")] = {"text": floor + delta, "delta": delta}
    return rows


def recorded_codec(directory, rows):
    """`codec.tsv` as this run's baseline, recorded by the same toolchain."""
    return written(
        directory,
        cost.CODEC_TSV,
        rows,
        ["text", "delta"],
        cost.CODEC_HEADER.format(
            toolchain=RECORDED_TOOLCHAIN,
            host=RECORDED_HOST,
            cc=RECORDED_CC,
            baseline=883900,
        ),
    )


def artifact_line(target, executable="/tmp/cost/target"):
    """One `compiler-artifact` message, as `--message-format=json` emits it."""
    return (
        '{"reason":"compiler-artifact","executable":"%s",'
        '"target":{"name":"%s"}}\n' % (executable, target)
    )


class ParseLlvmLines(unittest.TestCase):
    """`parse_llvm_lines` over what the tool actually prints."""

    def test_the_total_is_the_bare_integer_pair(self):
        total, _ = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        self.assertEqual(total, (50217, 1590))

    def test_the_total_is_not_also_a_function(self):
        _, functions = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        self.assertNotIn("(TOTAL)", functions)

    def test_the_column_headers_are_not_rows(self):
        _, functions = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        self.assertEqual(len(functions), 4)

    def test_a_share_is_not_taken_for_a_count(self):
        _, functions = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        self.assertEqual(functions["<matchit::tree::Node<usize>>::insert"], (1608, 1))

    def test_a_name_keeps_its_spaces_commas_and_angle_brackets(self):
        _, functions = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        self.assertEqual(functions[DESCRIBE], (918, 1))

    def test_output_with_no_total_is_reported_rather_than_guessed(self):
        total, functions = cost.parse_llvm_lines(
            "  Lines                Copies              Function name\n"
            "   407 (0.8%, 11.6%)     1 (0.1%,  0.5%)  core::str::pattern::x\n"
        )
        self.assertIsNone(total)
        self.assertEqual(len(functions), 1)


class Disambiguator(unittest.TestCase):
    """The crate-id stripping, and the two bounds that keep it off a slice."""

    def test_a_sixteen_digit_crate_id_goes(self):
        _, functions = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        self.assertIn("core::str::pattern::simd_contains", functions)

    def test_a_fifteen_digit_crate_id_goes_too(self):
        _, functions = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        self.assertIn("hashbrown::util::cold_path", functions)

    def test_one_function_keys_the_same_at_two_points_of_the_sweep(self):
        _, here = cost.parse_llvm_lines(LLVM_LINES_SAMPLE)
        _, there = cost.parse_llvm_lines(DESCRIBE_AT_ANOTHER_POINT)
        self.assertEqual(set(there), {DESCRIBE})
        self.assertEqual(here[DESCRIBE], there[DESCRIBE])

    def test_a_float_slice_is_not_a_crate_id(self):
        _, functions = cost.parse_llvm_lines(FLOAT_SLICES)
        self.assertEqual(
            sorted(functions),
            [
                "<[f32] as core::fmt::Debug>::fmt",
                "<[f64] as core::fmt::Debug>::fmt",
            ],
        )


class ReadRecorded(unittest.TestCase):
    """`write_tsv` out, `read_recorded` back, and the header in between."""

    def test_every_number_survives_the_round_trip(self):
        rows = binary_rows(openapi32=75920, uuid=-32, cookie=0)
        with tempfile.TemporaryDirectory() as directory:
            back = recorded_binary(directory, rows)
        self.assertEqual(back.rows, rows)

    def test_the_four_codegen_columns_survive_it_too(self):
        rows = codegen_rows(openapi32=101, test_util=-3982)
        with tempfile.TemporaryDirectory() as directory:
            back = recorded_codegen(directory, rows)
        self.assertEqual(back.rows, rows)

    def test_the_recording_toolchain_survives_the_round_trip(self):
        with tempfile.TemporaryDirectory() as directory:
            back = recorded_binary(directory, binary_rows(openapi32=75920))
        self.assertEqual(back.toolchain, RECORDED_TOOLCHAIN)
        self.assertEqual(back.host, RECORDED_HOST)

    def test_the_recording_c_compiler_survives_the_round_trip(self):
        with tempfile.TemporaryDirectory() as directory:
            back = recorded_binary(directory, binary_rows(openapi32=75920))
        self.assertEqual(back.cc, RECORDED_CC)

    def test_a_missing_file_is_no_baseline(self):
        with tempfile.TemporaryDirectory() as directory:
            self.assertIsNone(cost.read_recorded(Path(directory) / "absent.tsv"))

    def test_prose_alone_is_no_baseline(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "baseline.tsv"
            path.write_text(binary_header(865004))
            self.assertIsNone(cost.read_recorded(path))

    def test_a_column_header_with_no_row_under_it_is_no_baseline(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "baseline.tsv"
            path.write_text(binary_header(865004) + "feature\ttext\tdelta\n")
            self.assertIsNone(cost.read_recorded(path))

    def test_a_conflicted_file_is_no_baseline(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "baseline.tsv"
            cost.write_tsv(
                path,
                binary_header(865004),
                ["text", "delta"],
                binary_rows(openapi32=75920),
            )
            path.write_text(
                path.read_text().replace(
                    f"{cost.BASELINE}\t", f"<<<<<<< HEAD\n{cost.BASELINE}\t", 1
                )
            )
            self.assertIsNone(cost.read_recorded(path))


class Ranking(unittest.TestCase):
    """What the report ranks, and against what."""

    def binary(self, measured, recorded):
        """The report for a binary-only run, against `recorded` or nothing."""
        with tempfile.TemporaryDirectory() as directory:
            was = None if recorded is None else recorded_binary(directory, recorded)
        return cost.report(
            measured,
            None,
            None,
            None,
            {cost.BINARY_TSV: was, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            LIVE,
        )

    def codegen(self, measured, recorded):
        """The report for a codegen-only run, which is the attributed half."""
        with tempfile.TemporaryDirectory() as directory:
            was = None if recorded is None else recorded_codegen(directory, recorded)
        return cost.report(
            None,
            measured,
            codegen_functions(measured),
            None,
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: was, cost.CODEC_TSV: None},
            LIVE,
        )

    def test_a_point_that_did_not_move_is_not_ranked(self):
        rows = binary_rows(openapi32=75920, uuid=-32)
        text = self.binary(rows, rows)
        self.assertIn("- none", text)
        self.assertNotIn("- `openapi32`", text)

    def test_a_point_that_moved_is_ranked_by_how_far(self):
        text = self.binary(
            binary_rows(openapi32=76000, uuid=-40),
            binary_rows(openapi32=75920, uuid=-32),
        )
        self.assertIn("- `openapi32` +80", text)
        self.assertIn("- `uuid` -8", text)
        self.assertLess(text.index("- `openapi32`"), text.index("- `uuid`"))

    def test_the_baseline_point_is_not_ranked_while_its_floor_holds(self):
        text = self.binary(binary_rows(openapi32=76000), binary_rows(openapi32=75920))
        self.assertNotIn(f"- `{cost.BASELINE}`", text)

    def test_a_first_run_ranks_by_cost_instead(self):
        text = self.binary(binary_rows(openapi32=75920, uuid=-32), None)
        self.assertIn("Largest cost", text)
        self.assertIn("- `openapi32` +75920", text)

    def test_a_feature_the_baseline_never_recorded_is_ranked(self):
        text = self.binary(
            binary_rows(openapi32=75920, brand_new=4096),
            binary_rows(openapi32=75920),
        )
        self.assertIn("- `brand-new` +4096", text)

    def test_a_feature_the_baseline_never_recorded_is_not_ranked_as_drift(self):
        text = self.binary(
            binary_rows(openapi32=75920, brand_new=4096),
            binary_rows(openapi32=75920),
        )
        listed = text.index("- `brand-new` +4096")
        self.assertLess(text.index("Largest drift"), listed)
        self.assertLess(
            text.index("no drift to rank", 0, listed), listed
        )

    def test_a_feature_the_baseline_never_recorded_is_attributed(self):
        measured = codegen_rows(openapi32=101, brand_new=640)
        text = self.codegen(measured, codegen_rows(openapi32=101))
        self.assertIn(
            f"##### `brand-new`\n\n- `{DESCRIBE}` +640 lines, 1 copy\n", text
        )

    def test_a_new_feature_that_costs_nothing_is_still_listed(self):
        text = self.binary(
            binary_rows(openapi32=75920, brand_new=0), binary_rows(openapi32=75920)
        )
        self.assertIn("- `brand-new` +0", text)


class Provenance(unittest.TestCase):
    """Which compiler the drift column is a difference across."""

    def report(self, versions):
        """One drifting run, against a baseline recorded by `RECORDED_TOOLCHAIN`."""
        with tempfile.TemporaryDirectory() as directory:
            was = recorded_binary(directory, binary_rows(openapi32=75920))
        return cost.report(
            binary_rows(openapi32=76000),
            None,
            None,
            None,
            {cost.BINARY_TSV: was, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            versions,
        )

    def test_the_recording_toolchain_is_stated_beside_the_live_one(self):
        text = self.report(OTHER_TOOLCHAIN)
        self.assertIn(RECORDED_TOOLCHAIN, text)
        self.assertIn(OTHER_TOOLCHAIN[0], text)

    def test_a_drift_across_toolchains_is_flagged(self):
        self.assertIn("mixes toolchains", self.report(OTHER_TOOLCHAIN))

    def test_a_drift_within_one_toolchain_is_not_flagged(self):
        self.assertNotIn("mixes toolchains", self.report(LIVE))

    def test_a_drift_across_c_compilers_is_flagged_and_names_both(self):
        """A runner image's new system compiler rebuilds `zstd-sys`."""
        text = self.report(OTHER_CC)
        self.assertIn("mixes toolchains", text)
        self.assertIn(RECORDED_CC, text)
        self.assertIn(OTHER_CC[2], text)

    def test_a_baseline_naming_no_toolchain_is_said_to_maybe_mix_them(self):
        """A baseline older than its provenance lines, or one edited by hand."""
        with tempfile.TemporaryDirectory() as directory:
            was = written(
                directory,
                cost.BINARY_TSV,
                binary_rows(openapi32=75920),
                ["text", "delta"],
                "# Binary delta.\n",
            )
        self.assertEqual((was.toolchain, was.host, was.cc), (None, None, None))
        text = cost.report(
            binary_rows(openapi32=76000),
            None,
            None,
            None,
            {cost.BINARY_TSV: was, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            LIVE,
        )
        self.assertIn(
            "The recorded baseline does not name the whole toolchain that "
            "measured it, so the drift column may mix toolchains: this run is "
            f"`{RECORDED_TOOLCHAIN}` on `{RECORDED_HOST}` with `{RECORDED_CC}`.\n",
            text,
        )
        self.assertNotIn("as here", text)


class CCompiler(unittest.TestCase):
    """`c_compiler`: which compiler a baseline names, picked as `cc-rs` picks it."""

    def compiler(self, directory, name):
        """A stand-in compiler whose `--version` names it `name`."""
        path = Path(directory) / f"{name}.py"
        path.write_text(f"print('{name} 1.0')\nprint('Copyright')\n")
        return f"{sys.executable} -I {path}"

    def test_the_first_line_of_its_version_is_what_is_named(self):
        with tempfile.TemporaryDirectory() as directory:
            environ = {"CC": self.compiler(directory, "plain")}
            self.assertEqual(cost.c_compiler(RECORDED_HOST, environ), "plain 1.0")

    def test_the_triple_s_own_variable_outranks_cc(self):
        with tempfile.TemporaryDirectory() as directory:
            environ = {
                "CC": self.compiler(directory, "plain"),
                "TARGET_CC": self.compiler(directory, "target"),
                "CC_x86_64_unknown_linux_gnu": self.compiler(directory, "triple"),
            }
            self.assertEqual(cost.c_compiler(RECORDED_HOST, environ), "triple 1.0")

    def test_target_cc_outranks_cc(self):
        with tempfile.TemporaryDirectory() as directory:
            environ = {
                "CC": self.compiler(directory, "plain"),
                "TARGET_CC": self.compiler(directory, "target"),
            }
            self.assertEqual(cost.c_compiler(RECORDED_HOST, environ), "target 1.0")

    def test_no_compiler_stops_the_sweep_as_a_missing_instrument(self):
        environ = {"CC": "kynos-no-such-compiler"}
        with contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit) as stopped:
                cost.c_compiler(RECORDED_HOST, environ)
        self.assertEqual(stopped.exception.code, 2)


class Attribution(unittest.TestCase):
    """`attribute`: one point's monomorphizations against the baseline's."""

    def test_each_moved_function_is_listed_by_size_with_its_copies(self):
        functions = {
            cost.BASELINE: {
                "grown": (100, 1),
                "removed": (50, 2),
                "steady": (10, 1),
                "tied_b": (5, 1),
            },
            "openapi32": {
                "grown": (130, 1),
                "added": (20, 3),
                "steady": (10, 1),
                "tied_a": (5, 1),
                "tied_b": (10, 1),
            },
        }
        self.assertEqual(
            cost.attribute("openapi32", functions),
            [
                "##### `openapi32`",
                "",
                "- `removed` -50 lines, not instantiated here",
                "- `grown` +30 lines, 1 copy",
                "- `added` +20 lines, 3 copies",
                "- `tied_a` +5 lines, 1 copy",
                "- `tied_b` +5 lines, 1 copy",
                "",
            ],
        )

    def test_only_the_largest_movers_are_listed(self):
        base = {f"f{index}": (1, 1) for index in range(cost.TOP + 1)}
        here = {name: (2 + int(name[1:]), 1) for name in base}
        listed = cost.attribute("openapi32", {cost.BASELINE: base, "openapi32": here})
        self.assertEqual(len(listed), cost.TOP + 3)
        self.assertNotIn("- `f0` +1 lines, 1 copy", listed)

    def test_a_point_that_instantiates_what_the_baseline_does_says_so(self):
        functions = {cost.BASELINE: {"steady": (10, 1)}, "uuid": {"steady": (10, 2)}}
        self.assertEqual(
            cost.attribute("uuid", functions),
            ["##### `uuid`", "", "- no monomorphization moved", ""],
        )


def grown(rows, value, by):
    """`rows` with every point's absolute grown by `by`, and no delta moved."""
    return {
        label: {**values, value: values[value] + by} for label, values in rows.items()
    }


class Floor(unittest.TestCase):
    """The baseline row's absolute: the one number no delta moves with.

    Each sweep takes every delta against its baseline point, so a change that
    costs every program alike moves no delta and, until this, moved nothing
    the report compared. It is compared only under the recording toolchain,
    where an absolute is a fact about Kynos rather than about rustc.
    """

    def binary(self, measured, recorded, versions=LIVE):
        with tempfile.TemporaryDirectory() as directory:
            was = recorded_binary(directory, recorded)
        return cost.report(
            measured,
            None,
            None,
            None,
            {cost.BINARY_TSV: was, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            versions,
        )

    def test_a_grown_floor_is_ranked_and_named_as_the_floor(self):
        rows = binary_rows(openapi32=75920)
        text = self.binary(grown(rows, "text", 50160), rows)
        self.assertIn(f"- `{cost.BASELINE}` floor +50160", text)
        self.assertIn(f"| `{cost.BASELINE}` | 915164 | +0 | 865004 | +50160 |", text)

    def test_a_grown_floor_outranks_a_moved_delta_by_size(self):
        recorded = binary_rows(openapi32=75920)
        measured = grown(binary_rows(openapi32=76000), "text", 50160)
        text = self.binary(measured, recorded)
        self.assertLess(
            text.index(f"- `{cost.BASELINE}` floor"), text.index("- `openapi32` +80")
        )

    def test_under_another_toolchain_the_floor_is_not_compared(self):
        rows = binary_rows(openapi32=75920)
        text = self.binary(grown(rows, "text", 50160), rows, OTHER_TOOLCHAIN)
        self.assertNotIn("floor +", text)
        self.assertIn(f"| `{cost.BASELINE}` | 915164 | +0 | — | — |", text)

    def test_the_codegen_floor_is_its_line_count(self):
        rows = codegen_rows(openapi32=101)
        measured = grown(rows, "lines", 1200)
        with tempfile.TemporaryDirectory() as directory:
            was = recorded_codegen(directory, rows)
        text = cost.report(
            None,
            measured,
            codegen_functions(rows),
            None,
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: was, cost.CODEC_TSV: None},
            LIVE,
        )
        self.assertIn(f"- `{cost.BASELINE}` floor +1200", text)
        # Ranked, but not attributed: its composition against itself is empty.
        self.assertNotIn(f"##### `{cost.BASELINE}`", text)

    def test_the_codec_floor_is_the_fixture_with_no_codec(self):
        rows = codec_rows(json=63936)
        with tempfile.TemporaryDirectory() as directory:
            was = recorded_codec(directory, rows)
        text = cost.report(
            None,
            None,
            None,
            grown(rows, "text", 512),
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: None, cost.CODEC_TSV: was},
            LIVE,
        )
        self.assertIn(f"- `{cost.CODEC_BASELINE}` floor +512", text)

    def test_a_first_run_has_no_floor_to_compare(self):
        text = cost.report(
            binary_rows(openapi32=75920),
            None,
            None,
            None,
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            LIVE,
        )
        self.assertNotIn("floor", text)


class SinceRelease(unittest.TestCase):
    """The cost a release adds, against the baselines the last one shipped.

    The release gate is what makes a tag's baselines that release's numbers,
    so reading them back is how the report compares two releases without
    rebuilding the older one.
    """

    def binary(self, measured, shipped, tag="kynos-v0.2.0", versions=LIVE):
        with tempfile.TemporaryDirectory() as directory:
            was = None if shipped is None else recorded_binary(directory, shipped)
        return cost.report(
            measured,
            None,
            None,
            None,
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            versions,
            release=(tag, {cost.BINARY_TSV: was}),
        )

    def test_every_mover_is_listed_not_only_the_first_five(self):
        shipped = binary_rows(a=1, b=1, c=1, d=1, e=1, f=1)
        text = self.binary(binary_rows(a=2, b=2, c=2, d=2, e=2, f=2), shipped)
        since = text[text.index("#### Since `kynos-v0.2.0`"):]
        for label in "abcdef":
            self.assertIn(f"- `{label}` +1", since)

    def test_the_floor_and_a_feature_the_release_lacked_are_listed(self):
        shipped = binary_rows(openapi32=75920)
        measured = grown(binary_rows(openapi32=75920, brand_new=64), "text", 50160)
        text = self.binary(measured, shipped)
        since = text[text.index("#### Since `kynos-v0.2.0`"):]
        self.assertIn(f"- `{cost.BASELINE}` floor +50160", since)
        self.assertIn("- `brand-new` not in `kynos-v0.2.0`, costs +64", since)
        self.assertNotIn("- `openapi32`", since)

    def test_a_release_that_cost_nothing_says_so(self):
        rows = binary_rows(openapi32=75920)
        self.assertIn("- nothing moved", self.binary(rows, rows))

    def test_a_release_measured_by_another_toolchain_says_so(self):
        rows = binary_rows(openapi32=75920)
        text = self.binary(grown(rows, "text", 8), rows, versions=OTHER_TOOLCHAIN)
        since = text[text.index("#### Since `kynos-v0.2.0`"):]
        self.assertIn("mixes toolchains", since)
        self.assertNotIn("floor", since)

    def test_a_release_that_shipped_no_baseline_says_so(self):
        text = self.binary(binary_rows(), None, tag="kynos-v0.1.0")
        self.assertIn("`kynos-v0.1.0` shipped no baseline for this table", text)

    def test_no_reachable_release_says_so(self):
        text = self.binary(binary_rows(), None, tag=None)
        self.assertIn("No `kynos-v*` tag is reachable", text)

    # `commits_test.py`'s isolation, for its reason: under a git hook the
    # inherited `GIT_*` names would point the fixture's `git init`, and
    # `released` itself, at the repository being pushed.
    HERMETIC = {
        **{k: v for k, v in os.environ.items() if not k.startswith("GIT_")},
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_SYSTEM": os.devnull,
        "GIT_AUTHOR_NAME": "Cost Sweep Tests",
        "GIT_AUTHOR_EMAIL": "cost-sweep-tests@invalid",
        "GIT_COMMITTER_NAME": "Cost Sweep Tests",
        "GIT_COMMITTER_EMAIL": "cost-sweep-tests@invalid",
    }

    def git(self, root, *args):
        subprocess.run(
            ["git", *args],
            cwd=root, env=self.HERMETIC, check=True, capture_output=True,
        )

    def released(self, root):
        """`cost.released` over the fixture repository at `root`, and only it."""
        with contextlib.ExitStack() as stack:
            stack.enter_context(mock.patch.object(cost, "ROOT", root))
            stack.enter_context(
                mock.patch.object(cost, "COST", root / "crates/kynos/cost")
            )
            stack.enter_context(mock.patch.dict(os.environ, self.HERMETIC, clear=True))
            return cost.released()

    def test_released_reads_the_baselines_the_last_tag_shipped(self):
        """Through a real repository, since `git describe`'s match is the claim."""
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            cost_dir = root / "crates/kynos/cost"
            cost_dir.mkdir(parents=True)
            shipped = binary_rows(openapi32=75920)
            cost.write_tsv(
                cost_dir / cost.BINARY_TSV,
                binary_header(865004),
                ["text", "delta"],
                shipped,
            )
            self.git(root, "init", "-q")
            self.git(root, "add", ".")
            self.git(root, "commit", "-q", "-m", "release")
            self.git(root, "tag", "kynos-v0.2.0")
            # A later re-record and an unrelated tag, neither of which is the
            # release: the tag's baseline is what shipped.
            cost.write_tsv(
                cost_dir / cost.BINARY_TSV,
                binary_header(865004),
                ["text", "delta"],
                binary_rows(openapi32=1),
            )
            self.git(root, "commit", "-q", "-am", "re-record")
            self.git(root, "tag", "other-v9")
            tag, tables = self.released(root)
        self.assertEqual(tag, "kynos-v0.2.0")
        self.assertEqual(tables[cost.BINARY_TSV].rows, shipped)
        self.assertIsNone(tables[cost.CODEC_TSV])

    def test_released_without_a_release_tag_is_no_release(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "file").write_text("x")
            self.git(root, "init", "-q")
            self.git(root, "add", ".")
            self.git(root, "commit", "-q", "-m", "first")
            # The two sibling crates' tags are the ones a real history carries,
            # and neither names a `kynos` release.
            self.git(root, "tag", "kynos-macros-v0.2.0")
            self.git(root, "tag", "kynos-openapi-v0.2.0")
            self.assertEqual(self.released(root), (None, {}))

    def test_released_without_git_is_no_release_rather_than_a_crash(self):
        """It runs after every build, so a missing tool must not waste them."""
        with tempfile.TemporaryDirectory() as root:
            with mock.patch.object(
                cost.subprocess, "run", side_effect=FileNotFoundError("git")
            ):
                self.assertEqual(self.released(Path(root)), (None, {}))


#: Per `--kind`: the sweep `main` runs for it -- the kind, and for a `.text`
#: kind the example it builds and the point its deltas are taken against -- the
#: baseline it reads and records, the table every run writes beside the report,
#: the section that reports it, and how this file records a baseline of that
#: kind.
Kind = namedtuple("Kind", ("sweep", "baseline", "table", "title", "record"))
KINDS = {
    "binary": Kind(
        ("binary", "cost_fixture", "openapi31"),
        cost.BINARY_TSV, "cost-binary.tsv", "### Binary delta", recorded_binary,
    ),
    "codegen": Kind(
        ("codegen", None, None),
        cost.CODEGEN_TSV, "cost-codegen.tsv", "### Codegen delta", recorded_codegen,
    ),
    "codec": Kind(
        ("codec", "cost_codec", "(no codec)"),
        cost.CODEC_TSV, "cost-codec.tsv", "### Codec delta", recorded_codec,
    ),
}

#: What `main` did, and what it left behind under `ROOT` and `COST`. `sweeps`
#: is each sweep `main` ran, in order, as `Kind.sweep` spells one.
Ran = namedtuple("Ran", ("code", "said", "report", "sweeps", "tables", "baselines"))


def run_main(kind, mode, measured, recorded=None):
    """`main --kind kind` under `KYNOS_COST=mode`, with every sweep stubbed out.

    `measured` is the rows this kind's sweep returns, and `recorded` the rows
    its committed baseline holds before the run, or `None` for none. Under
    `--kind all` both are keyed by kind instead, a kind missing from `recorded`
    having no baseline. Each table and baseline `main` wrote is read back by
    the real `read_recorded` once `main` is done, keyed by file name, `None`
    for one it did not write.
    """
    if kind != "all":
        measured, recorded = {kind: measured}, {kind: recorded}
    recorded = recorded or {}

    # Each call is recorded with what it was asked to build. An unselected
    # kind's sweep returns nothing usable: `main` must not call it.
    calls = []

    def sweep_text(name, _points, example, baseline, _env, _host):
        calls.append((name, example, baseline))
        return measured.get(name)

    def sweep_codegen(_env):
        calls.append(("codegen", None, None))
        rows = measured.get("codegen")
        return (rows, codegen_functions(rows)) if rows is not None else None

    sweeps = (("sweep_text", sweep_text), ("sweep_codegen", sweep_codegen))
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        was = {
            KINDS[name].baseline: KINDS[name].record(directory, rows)
            for name, rows in recorded.items()
            if rows is not None
        }
        environ = {"KYNOS_COST": mode} if mode else {}
        argv = ["cost_features.py", "--kind", kind]
        with contextlib.ExitStack() as stack:
            for name, value in (
                ("ROOT", root),
                ("COST", root / "cost"),
                ("sweep_env", mock.Mock(return_value={})),
                ("toolchain", mock.Mock(return_value=LIVE)),
                ("released", mock.Mock(return_value=(None, {}))),
                ("read_recorded", mock.Mock(side_effect=lambda path: (
                    was.get(path.name)
                ))),
                *sweeps,
            ):
                stack.enter_context(mock.patch.object(cost, name, value))
            stack.enter_context(mock.patch.object(sys, "argv", argv))
            stack.enter_context(mock.patch.dict(os.environ, environ, clear=True))
            stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
            said = stack.enter_context(contextlib.redirect_stderr(io.StringIO()))
            try:
                cost.main()
                code = 0
            except SystemExit as stopped:
                code = stopped.code
        report = root / "cost-report.md"
        return Ran(
            code,
            said.getvalue(),
            report.read_text() if report.is_file() else None,
            calls,
            {k.table: cost.read_recorded(root / k.table) for k in KINDS.values()},
            {
                k.baseline: cost.read_recorded(root / "cost" / k.baseline)
                for k in KINDS.values()
            },
        )


class ReleaseGate(unittest.TestCase):
    """`KYNOS_COST=check`: whether the committed baselines are what was measured.

    The gate's one question is whether `cost:record` would write anything new,
    so each test states a way the answer is yes and asserts the reason names
    it. A reason that named the wrong table or the wrong row would send the
    reviewer of the re-record to the wrong line of the diff.
    """

    def verdict(self, measured, recorded, versions=LIVE):
        """The gate's reasons for a binary table, against `recorded` or none."""
        with tempfile.TemporaryDirectory() as directory:
            was = None if recorded is None else recorded_binary(directory, recorded)
        return cost.unrecorded(cost.BINARY_TSV, measured, was, versions)

    def test_the_numbers_that_were_recorded_pass(self):
        rows = binary_rows(openapi32=75920, uuid=-32)
        self.assertEqual(self.verdict(rows, rows), [])

    def test_a_moved_delta_is_named_by_table_row_and_column(self):
        (reason,) = [
            reason
            for reason in self.verdict(
                binary_rows(openapi32=76000), binary_rows(openapi32=75920)
            )
            if "delta" in reason
        ]
        self.assertIn("`binary.tsv` `openapi32` delta", reason)
        self.assertIn("recorded 75920, measured 76000", reason)

    def test_a_moved_floor_fails_though_no_delta_moved(self):
        """The growth every feature pays, which no delta shows."""
        recorded = binary_rows(openapi32=75920)
        reasons = self.verdict(grown(recorded, "text", 50160), recorded)
        self.assertIn(
            f"`binary.tsv` `{cost.BASELINE}` text: recorded 865004, measured 915164",
            reasons,
        )
        self.assertFalse([reason for reason in reasons if "delta" in reason])

    def test_a_feature_nobody_recorded_fails(self):
        reasons = self.verdict(
            binary_rows(openapi32=75920, brand_new=0), binary_rows(openapi32=75920)
        )
        self.assertEqual(reasons, ["`binary.tsv` has no row for `brand-new`"])

    def test_a_recorded_feature_this_run_did_not_measure_fails(self):
        reasons = self.verdict(
            binary_rows(openapi32=75920), binary_rows(openapi32=75920, retired=64)
        )
        self.assertEqual(
            reasons, ["`binary.tsv` records `retired`, which this run did not measure"]
        )

    def test_a_missing_baseline_fails(self):
        self.assertEqual(
            self.verdict(binary_rows(), None),
            ["`binary.tsv` has no recorded baseline"],
        )

    def test_another_toolchain_fails_rather_than_comparing(self):
        rows = binary_rows(openapi32=75920)
        (reason,) = self.verdict(rows, rows, OTHER_TOOLCHAIN)
        self.assertIn(RECORDED_TOOLCHAIN, reason)
        self.assertIn(OTHER_TOOLCHAIN[0], reason)

    def test_another_c_compiler_fails_rather_than_comparing(self):
        rows = binary_rows(openapi32=75920)
        (reason,) = self.verdict(rows, rows, OTHER_CC)
        self.assertIn(RECORDED_CC, reason)
        self.assertIn(OTHER_CC[2], reason)

    def test_a_baseline_naming_no_c_compiler_fails(self):
        """Every baseline recorded before the compiler joined its provenance."""
        rows = binary_rows(openapi32=75920)
        with tempfile.TemporaryDirectory() as directory:
            was = written(
                directory,
                cost.BINARY_TSV,
                rows,
                ["text", "delta"],
                f"# toolchain: {RECORDED_TOOLCHAIN}\n# host: {RECORDED_HOST}\n",
            )
        (reason,) = cost.unrecorded(cost.BINARY_TSV, rows, was, LIVE)
        self.assertIn(RECORDED_CC, reason)

    def test_every_codegen_column_is_compared(self):
        recorded = codegen_rows(openapi32=101)
        measured = codegen_rows(openapi32=101)
        measured["openapi32"]["delta_copies"] = 2
        with tempfile.TemporaryDirectory() as directory:
            was = recorded_codegen(directory, recorded)
        self.assertEqual(
            cost.unrecorded(cost.CODEGEN_TSV, measured, was, LIVE),
            ["`codegen.tsv` `openapi32` delta_copies: recorded 0, measured 2"],
        )

    def test_the_report_leads_with_the_verdict_and_the_way_to_clear_it(self):
        text = cost.report(
            binary_rows(),
            None,
            None,
            None,
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            LIVE,
            ["`binary.tsv` has no recorded baseline"],
        )
        self.assertIn("### Release gate: not recorded", text)
        self.assertIn("**Accept cost** workflow", text)
        self.assertIn("mise run cost:record", text)
        self.assertLess(text.index("Release gate"), text.index("Binary delta"))

    def test_a_report_outside_the_gate_passes_no_verdict(self):
        text = cost.report(
            binary_rows(),
            None,
            None,
            None,
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: None, cost.CODEC_TSV: None},
            LIVE,
        )
        self.assertNotIn("Release gate", text)

    def run_main(self, mode, measured, recorded):
        """`main` over a binary-only run, with the sweep itself stubbed out."""
        ran = run_main("binary", mode, measured, recorded)
        return ran.code, ran.said, ran.report is not None

    def test_unrecorded_numbers_stop_the_gate_with_their_own_code(self):
        code, said, _ = self.run_main(
            "check", binary_rows(openapi32=76000), binary_rows(openapi32=75920)
        )
        self.assertEqual(code, cost.UNRECORDED)
        self.assertIn("`openapi32` delta", said)

    def test_a_refused_release_still_leaves_its_report(self):
        _, _, left = self.run_main(
            "check", binary_rows(openapi32=76000), binary_rows(openapi32=75920)
        )
        self.assertTrue(left)

    def test_recorded_numbers_pass_the_gate(self):
        rows = binary_rows(openapi32=75920)
        code, _, _ = self.run_main("check", rows, rows)
        self.assertEqual(code, 0)

    def test_outside_the_gate_a_drift_still_exits_zero(self):
        code, _, _ = self.run_main(
            None, binary_rows(openapi32=76000), binary_rows(openapi32=75920)
        )
        self.assertEqual(code, 0)


class Main(unittest.TestCase):
    """What `--kind` runs and what each run writes, `KYNOS_COST=overwrite` too."""

    MEASURED = {
        "binary": binary_rows(openapi32=75920, uuid=-32),
        "codegen": codegen_rows(openapi32=101, uuid=-4),
        "codec": codec_rows(json=4096, protobuf=-12),
    }

    def test_each_kind_runs_its_own_sweep_and_reports_it_alone(self):
        for kind, own in KINDS.items():
            with self.subTest(kind=kind):
                ran = run_main(kind, None, self.MEASURED[kind])
                self.assertEqual(ran.code, 0)
                self.assertEqual(ran.sweeps, [own.sweep])
                for other in KINDS.values():
                    if other is own:
                        self.assertIn(other.title, ran.report)
                    else:
                        self.assertNotIn(other.title, ran.report)

    def test_each_kind_writes_its_own_table_beside_the_report(self):
        for kind, own in KINDS.items():
            with self.subTest(kind=kind):
                ran = run_main(kind, None, self.MEASURED[kind])
                self.assertEqual(
                    ran.tables,
                    {
                        other.table: cost.Recorded(*LIVE, self.MEASURED[kind])
                        if other is own
                        else None
                        for other in KINDS.values()
                    },
                )

    def test_a_compared_run_records_no_baseline(self):
        for kind in KINDS:
            with self.subTest(kind=kind):
                ran = run_main(kind, None, self.MEASURED[kind], self.MEASURED[kind])
                self.assertEqual(set(ran.baselines.values()), {None})

    def test_overwrite_records_what_was_measured_as_the_baseline(self):
        for kind, own in KINDS.items():
            with self.subTest(kind=kind):
                measured = self.MEASURED[kind]
                ran = run_main(kind, "overwrite", measured, None)
                self.assertEqual(ran.code, 0)
                self.assertEqual(
                    ran.baselines,
                    {
                        other.baseline: cost.Recorded(*LIVE, measured)
                        if other is own
                        else None
                        for other in KINDS.values()
                    },
                )
                self.assertRegex(
                    ran.said, rf"(?m)^cost: recorded \S+/cost/{own.baseline}$"
                )
                # What overwrite wrote is what the release gate then accepts.
                self.assertEqual(
                    cost.unrecorded(
                        own.baseline, measured, ran.baselines[own.baseline], LIVE
                    ),
                    [],
                )

    def test_a_kind_with_no_baseline_says_how_to_record_one(self):
        ran = run_main("codec", None, self.MEASURED["codec"])
        self.assertIn(
            f"cost: no baseline recorded for {cost.CODEC_TSV}; "
            "run `mise run cost:record`\n",
            ran.said,
        )

    def test_overwrite_does_not_ask_for_the_baseline_it_just_recorded(self):
        ran = run_main("codegen", "overwrite", self.MEASURED["codegen"])
        self.assertNotIn("no baseline recorded", ran.said)

    # `--kind all` is the default, and the run `cost:features`, `cost:record`
    # and the release gate make: every kind in one `main`.

    def test_all_runs_every_sweep_and_reports_every_kind(self):
        ran = run_main("all", None, self.MEASURED, self.MEASURED)
        self.assertEqual(ran.code, 0)
        self.assertEqual(ran.sweeps, [k.sweep for k in KINDS.values()])
        for k in KINDS.values():
            self.assertIn(k.title, ran.report)

    def test_all_writes_every_table_and_records_no_baseline(self):
        ran = run_main("all", None, self.MEASURED, self.MEASURED)
        self.assertEqual(
            ran.tables,
            {
                k.table: cost.Recorded(*LIVE, self.MEASURED[name])
                for name, k in KINDS.items()
            },
        )
        self.assertEqual(set(ran.baselines.values()), {None})

    def test_all_under_overwrite_records_every_baseline(self):
        ran = run_main("all", "overwrite", self.MEASURED)
        self.assertEqual(ran.code, 0)
        self.assertEqual(
            ran.baselines,
            {
                k.baseline: cost.Recorded(*LIVE, self.MEASURED[name])
                for name, k in KINDS.items()
            },
        )
        for name, k in KINDS.items():
            with self.subTest(kind=name):
                self.assertRegex(
                    ran.said, rf"(?m)^cost: recorded \S+/cost/{k.baseline}$"
                )
                self.assertEqual(
                    cost.unrecorded(
                        k.baseline, self.MEASURED[name], ran.baselines[k.baseline], LIVE
                    ),
                    [],
                )
        self.assertNotIn("no baseline recorded", ran.said)


def task_run(name):
    """The `run` body `mise.toml` declares for task `name`, as mise parses it."""
    return tomllib.loads((cost.ROOT / "mise.toml").read_text())["tasks"][name]["run"]


class Exclusions(unittest.TestCase):
    """One feature-exclusion set, written down in three places.

    `EXCLUDED` transcribes it a third time, after `mise.toml`'s
    `features:check` and `features:targets` already spell it out, and
    `docs/testing.md#cross-cutting` holds that a set with names is asserted
    against those names rather than intended. The three are not identical and
    this states exactly how they differ, so that a feature added to one of
    them cannot quietly go missing from another: `features:check` keeps
    `full`, so its powerset lints `--features full` (`--exclude-all-features`
    drops only the build naming every feature, which `full` is not), while
    `features:targets` excludes it, since `full` gates no target of its own
    and is only the union of the features that run already visits, and the
    sweep excludes
    `openapi31` on top because it is the pinned baseline every other point is
    measured against rather than a point of its own.
    """

    def excluded_by(self, task):
        """Every `--exclude-features` list `mise.toml`'s `task` spells."""
        return [
            frozenset(names.split(","))
            for names in re.findall(r"--exclude-features ([\w,-]+)", task_run(task))
        ]

    def test_the_sweep_excludes_the_target_matrix_set_and_its_baseline(self):
        (matrix,) = self.excluded_by("features:targets")
        self.assertEqual(cost.EXCLUDED, matrix | {cost.BASELINE})

    def test_the_powerset_excludes_the_same_set_but_for_full(self):
        powerset, _with_server = self.excluded_by("features:check")
        (matrix,) = self.excluded_by("features:targets")
        self.assertEqual(powerset | {"full"}, matrix)


class Codecs(unittest.TestCase):
    """The third sweep: the fixture that mounts a codec, and its point list.

    The question here is not the one `binary.tsv` answers, and the tests are
    about keeping the two apart. A codec point is a *different program* from the
    baseline point on purpose -- it mounts two operations the floor does not --
    which is the opposite of what `fixture.rs` holds fixed, so the label the
    deltas are taken against is a different one and every path that hardcoded
    `openapi31` had to learn that.
    """

    def linted_sets(self):
        """The feature sets `mise.toml`'s `lint:codecs` builds every target at."""
        return set(re.findall(r"openapi31,macros(?:,[\w-]+)?", task_run("lint:codecs")))

    def test_the_swept_sets_are_the_sets_lint_codecs_builds(self):
        swept = {flags[-1] for _, flags in cost.codec_points()}
        self.assertEqual(swept, self.linted_sets())

    def test_every_codec_is_swept_at_the_macros_baseline(self):
        points = dict(cost.codec_points())
        self.assertEqual(set(points) - {cost.CODEC_BASELINE}, set(cost.CODECS))
        for codec in cost.CODECS:
            self.assertEqual(
                points[codec][-1], f"{cost.CODEC_BASELINE_FEATURES},{codec}"
            )

    def test_the_floor_point_names_no_codec(self):
        floor = dict(cost.codec_points())[cost.CODEC_BASELINE]
        self.assertEqual(floor[-1], cost.CODEC_BASELINE_FEATURES)
        self.assertNotIn(cost.CODEC_BASELINE, cost.CODECS)

    def report(self, measured, recorded):
        """The report for a codec-only run, against `recorded` or nothing."""
        with tempfile.TemporaryDirectory() as directory:
            was = None if recorded is None else recorded_codec(directory, recorded)
        return cost.report(
            None,
            None,
            None,
            measured,
            {cost.BINARY_TSV: None, cost.CODEGEN_TSV: None, cost.CODEC_TSV: was},
            LIVE,
        )

    def test_every_number_survives_the_round_trip(self):
        rows = codec_rows(json=63936, protobuf=0)
        with tempfile.TemporaryDirectory() as directory:
            back = recorded_codec(directory, rows)
        self.assertEqual(back.rows, rows)
        self.assertEqual(back.toolchain, RECORDED_TOOLCHAIN)

    def test_a_first_run_ranks_each_codec_against_the_floor(self):
        text = self.report(codec_rows(json=63936, form=46256), None)
        self.assertIn("Codec delta", text)
        self.assertIn(f"Largest cost, against the `{cost.CODEC_BASELINE}`", text)
        self.assertIn("- `json` +63936", text)

    def test_the_floor_point_is_not_ranked_while_it_holds(self):
        text = self.report(
            codec_rows(json=63968), codec_rows(json=63936)
        )
        self.assertIn("- `json` +32", text)
        self.assertNotIn(f"- `{cost.CODEC_BASELINE}`", text)

    def test_the_openapi31_label_is_not_what_a_codec_row_is_taken_against(self):
        """The regression a shared module-level `BASELINE` would reintroduce."""
        text = self.report(codec_rows(json=63936), None)
        self.assertNotIn(f"`{cost.BASELINE}` baseline", text)

    def test_the_section_says_the_dependency_is_in_the_delta(self):
        text = self.report(codec_rows(json=63936), None)
        self.assertIn("serde_json", text)
        self.assertIn("not attributable to Kynos alone", text)


class MeasureBinary(unittest.TestCase):
    """The measuring direction of `measure_binary`, over captured tool output."""

    def measure(self, built):
        """`.text` for a build that printed `built`, and the commands it ran."""
        with mock.patch.object(
            cost, "capture", side_effect=[built, LLVM_SIZE_SAMPLE]
        ) as capture:
            text = cost.measure_binary(
                "/size", ["--features", "openapi31"], {"K": "v"}, cost.FIXTURE
            )
        return text, capture.call_args_list

    def test_the_measurement_is_the_text_section_llvm_size_prints(self):
        text, _ = self.measure(artifact_line(cost.FIXTURE))
        self.assertEqual(text, 1052028)

    def test_the_point_s_flags_build_the_fixture_under_the_sweep_env(self):
        _, (build, _) = self.measure(artifact_line(cost.FIXTURE))
        self.assertEqual(
            build,
            mock.call(
                [
                    "cargo", "build", "-p", "kynos", "--release",
                    "--example", cost.FIXTURE,
                    "--message-format=json-render-diagnostics",
                    "--features", "openapi31",
                ],
                {"K": "v"},
            ),
        )

    def test_llvm_size_reads_the_executable_cargo_named_for_the_fixture(self):
        built = (
            "Compiling kynos\n"
            '{"reason":"compiler-artifact","executable":null,'
            '"target":{"name":"kynos"}}\n'
            + artifact_line("other", "/tmp/cost/other")
            + artifact_line(cost.FIXTURE, "/tmp/cost/cost_fixture")
            + '{"reason":"build-finished","success":true}\n'
        )
        _, (_, size) = self.measure(built)
        self.assertEqual(size, mock.call(["/size", "-A", "/tmp/cost/cost_fixture"]))


class Failures(unittest.TestCase):
    """The refusing half of the exit-code contract.

    `cost:features` exits zero whenever it measured something, whatever the
    number says, and non-zero only when it could not measure at all -- which
    is the distinction the `cost` CI job leans on instead of parsing a verdict
    out of YAML. The release gate's own code, `UNRECORDED`, is asserted in
    `ReleaseGate`. Every other test here asserts the measuring direction. These
    assert the refusing one, and each asserts the *code*, because a path that
    stopped with the wrong one reports a defect in Kynos as a broken runner.
    """

    def refused(self, call):
        """`call`'s exit code and what it said, once it has stopped the run.

        The diagnosis is captured rather than printed: it is the half of a
        refusal a reader acts on, so it is asserted, and a test suite that
        also emitted it would bury its own failures in it.
        """
        with contextlib.redirect_stderr(io.StringIO()) as said:
            with self.assertRaises(SystemExit) as stopped:
                call()
        return stopped.exception.code, said.getvalue()

    def test_an_ambient_rustflags_stops_the_sweep(self):
        with mock.patch.dict(os.environ, {"RUSTFLAGS": "-Cstrip=symbols"}, clear=True):
            code, said = self.refused(cost.sweep_env)
        self.assertEqual(code, 1)
        self.assertIn("RUSTFLAGS", said)

    def test_an_ambient_cargo_build_rustflags_stops_it_too(self):
        with mock.patch.dict(
            os.environ, {"CARGO_BUILD_RUSTFLAGS": "-Cstrip=symbols"}, clear=True
        ):
            code, said = self.refused(cost.sweep_env)
        self.assertEqual(code, 1)
        self.assertIn("CARGO_BUILD_RUSTFLAGS", said)

    def test_an_ambient_cargo_build_target_stops_it_too(self):
        with mock.patch.dict(
            os.environ, {"CARGO_BUILD_TARGET": "x86_64-unknown-linux-musl"}, clear=True
        ):
            code, said = self.refused(cost.sweep_env)
        self.assertEqual(code, 1)
        self.assertIn("CARGO_BUILD_TARGET", said)

    def test_a_missing_llvm_size_stops_the_sweep_with_its_own_code(self):
        with tempfile.TemporaryDirectory() as sysroot:
            with mock.patch.object(cost, "capture", return_value=f"{sysroot}\n"):
                code, said = self.refused(lambda: cost.llvm_size(RECORDED_HOST))
        self.assertEqual(code, 2)
        self.assertIn("`llvm-tools` component", said)

    def test_output_with_no_total_stops_the_codegen_half(self):
        headers = "\n".join(LLVM_LINES_SAMPLE.splitlines()[:2]) + "\n"
        with mock.patch.object(cost, "capture", return_value=headers):
            code, said = self.refused(lambda: cost.measure_codegen([], {}))
        self.assertEqual(code, 1)
        self.assertIn("(TOTAL)", said)

    def test_a_build_that_produced_no_executable_stops_the_binary_half(self):
        """The other half of the guess `measure_binary` refuses to make.

        It takes the artifact path from cargo rather than from
        `target/release/examples/`, and the docstring there says why: a guess
        would read one stale binary at every point and report a table of zeroes
        with an exit status of zero. Nothing asserted what happens when cargo
        names no artifact at all -- the case a `required-features` typo produces,
        where the build succeeds and simply skips the target.
        """
        with mock.patch.object(cost, "capture", return_value=artifact_line("other")):
            code, said = self.refused(
                lambda: cost.measure_binary("/size", [], {}, cost.FIXTURE)
            )
        self.assertEqual(code, 1)
        self.assertIn(cost.FIXTURE, said)

    def test_the_codec_half_names_its_own_fixture_when_that_one_is_missing(self):
        """Which fixture failed, not which fixture the message was written for."""
        with mock.patch.object(cost, "capture", return_value=artifact_line("other")):
            code, said = self.refused(
                lambda: cost.measure_binary("/size", [], {}, cost.CODEC_FIXTURE)
            )
        self.assertEqual(code, 1)
        self.assertIn(cost.CODEC_FIXTURE, said)
        self.assertNotIn(cost.FIXTURE, said)

    def test_a_binary_with_no_text_section_stops_the_sweep(self):
        """`llvm-size` that printed sections and none of them `.text`.

        A missing tool is already refused above. This is the tool present and
        its output unusable, which is the shape a stripped or foreign artifact
        takes -- and the shape that, unrefused, would make `.text` default to
        nothing and every delta read as a saving.
        """
        with mock.patch.object(
            cost,
            "capture",
            side_effect=[
                artifact_line(cost.CODEC_FIXTURE),
                "section        size   addr\n.rodata       1024      0\n",
            ],
        ):
            code, said = self.refused(
                lambda: cost.measure_binary("/size", [], {}, cost.CODEC_FIXTURE)
            )
        self.assertEqual(code, 1)
        self.assertIn(".text", said)

    def test_a_command_that_exits_non_zero_stops_the_sweep(self):
        code, said = self.refused(
            lambda: cost.capture([sys.executable, "-c", "raise SystemExit(3)"])
        )
        self.assertEqual(code, 1)
        self.assertIn("exited 3", said)


if __name__ == "__main__":
    unittest.main()
