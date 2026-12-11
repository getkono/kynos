"""Per-feature cost sweep: what each feature costs a linked artifact and in IR.

The driver for [`performance.md`](../docs/performance.md)'s binary delta (over
`.text`) and codegen delta (over monomorphized IR), both built from
`crates/kynos/cost/fixture.rs`. That fixture uses no optional feature, so each
row answers: what does merely enabling F cost a program that does not use F? A
zero row means nothing survived into `.text`, or was instantiated, because
nothing called it.

`--kind codec` answers the other question over `crates/kynos/cost/codec.rs`,
which mounts each codec behind its flag over a transport floor; its baseline is
that floor. A codec row includes the codec's dependency and derives, so it is
what a program mounting the codec pays, not Kynos code alone.

The binary half builds `--release` (the shipped artifact, fat LTO); the codegen
half the dev profile, since `cargo llvm-lines` reads pre-link IR that fat LTO
deletes. It sees only the example crate's instantiations, and rustc shares
generics out of upstream rlibs, so **a negative codegen row is a relocation, not
a saving**.

The loop is driven here rather than by `cargo hack`, which has no hook between
builds to attribute each overwritten artifact to its feature.

Exit zero whenever a measurement was made, whatever it says (no threshold, per
[`nfr.md`](../docs/nfr.md#thresholds)); non-zero only when one could not be
made. `KYNOS_COST=check` is the release gate: it exits `UNRECORDED` when the
committed baselines are not what this run measured, so every release tag
carries its own baselines and the diff re-recording them is where a cost is
reviewed. `released` reads the baselines the last `kynos-v*` tag shipped.
"""

import argparse
import json
import os
import re
import shlex
import subprocess
import sys
from collections import namedtuple
from pathlib import Path

# From the script's location, so it sweeps the same tree from any directory.
ROOT = Path(__file__).resolve().parent.parent
COST = ROOT / "crates/kynos/cost"

# `features:targets`' exclusions, plus `openapi31`, which is the baseline row.
EXCLUDED = frozenset(
    {"default", "server", "tls", "time", "decimal", "full", "openapi31"}
)
BASELINE = "openapi31"
# Parenthesised like `(TOTAL)`, so it cannot be mistaken for a feature name.
ALL_FEATURES = "(all-features)"
TOP = 5

FIXTURE = "cost_fixture"
CODEC_FIXTURE = "cost_codec"

# The environment that builds something other than what a measurement
# describes, refused by this sweep and by `profile_report.py` alike. Four names,
# not the two that are obviously flags: cargo reads a profile's flags from
# `CARGO_BUILD_RUSTFLAGS` when neither `RUSTFLAGS` nor its encoded form is set,
# and `CARGO_BUILD_TARGET` moves the build off the host a measurement records.
AMBIENT_FLAGS = (
    "RUSTFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_BUILD_TARGET",
)

# The opt-in payload codecs. Stated, since no `[features]` entry marks a codec;
# `mise.toml`'s `lint:codecs` and `tests/alloc_codecs.rs` list the same five,
# and `cost_features_test.py` holds this set against that task's.
CODECS = frozenset({"json", "form", "multipart", "protobuf", "compression"})
# The codec fixture declares operations with an attribute macro.
CODEC_BASELINE_FEATURES = "openapi31,macros"
# The transport floor with no codec mounted.
CODEC_BASELINE = "(no codec)"

# Both share parentheses are optional: the total row has none. A name may hold
# spaces, commas and angle brackets, so it is the rest of the line.
LLVM_LINES_ROW = re.compile(
    r"^\s*(\d+)(?:\s*\([^)]*\))?\s+(\d+)(?:\s*\([^)]*\))?\s+(\S.*?)\s*$"
)
# The stable crate id in `kynos[a28856ce07048254]::router::describe`, which
# hashes the enabled features and so differs between points. The lookbehind
# spares `[f64]`, which follows `<`, never a name; a `StableCrateId` prints
# without zero padding, so up to sixteen digits.
DISAMBIGUATOR = re.compile(r"(?<=\w)\[[0-9a-f]{8,16}\]")

# The header lines `write_tsv` emits that are read back: which compilers
# produced the rows.
PROVENANCE = re.compile(r"^#\s*(toolchain|host|cc):\s*(\S.*?)\s*$")

# A drift is only about Kynos when both sides came from the same rustc, on the
# same host, beside the same system C compiler. The last is the one a runner
# image changes under a pinned rustc: `cc-rs` builds `zstd-sys` with it, so
# `codec.tsv`'s `compression` row moved by +227485 on a commit that touched
# only documentation when `ubuntu-latest` moved from 24.04 to 26.04.
Recorded = namedtuple("Recorded", ("toolchain", "host", "cc", "rows"))

# `KYNOS_COST=check` found numbers nobody recorded. Distinct from 1 and 2, which
# say no measurement was made.
UNRECORDED = 3

BINARY_TSV = "binary.tsv"
BINARY_HEADER = """\
# Binary delta. `.text` of the `cost_fixture` example, built as
#   cargo build -p kynos --release --example cost_fixture \\
#     --no-default-features --features openapi31[,<feature>]
# Written by `mise run cost:record`; compared by `mise run cost:features`.
#
# The fixture uses none of these features -- it mounts no codec and calls no
# optional API -- so a zero row says the linker stripped what nothing called,
# not that the feature is free to a program that uses it. What each row does
# establish is the cost of merely enabling F to a program that does not use F.
#
# The compared column is `delta`: the difference against the openapi31 build in
# the same run. `performance.md#thresholds` is the reason -- relations outlive
# absolutes, and an absolute moves on a toolchain bump that changed nothing
# about Kynos. `text` is compared on the openapi31 row alone, and only under the
# toolchain named below: that floor is what every program pays, and no delta
# moves when it grows. The toolchain is rustc, its host and the system C
# compiler `cc-rs` builds C dependencies with, since a runner image that ships
# a newer one moves an absolute under the same rustc.
#
# No ceiling is set here or anywhere else. `nfr.md#thresholds` sets one from a
# first recorded measurement, reviewed as a change to that document; this file
# is that first measurement, not the ceiling.
#
# toolchain: {toolchain}
# host: {host}
# cc: {cc}
# baseline: {baseline} bytes
"""

CODEC_TSV = "codec.tsv"
CODEC_HEADER = """\
# Codec delta. `.text` of the `cost_codec` example, built as
#   cargo build -p kynos --release --example cost_codec \\
#     --no-default-features --features openapi31,macros[,<codec>]
# Written by `mise run cost:record`; compared by `mise run cost:features`.
#
# A different question from `binary.tsv`, over a different fixture, and neither
# subsumes the other. That file measures a program that mounts no codec, so its
# codec rows read zero and say the linker stripped what nothing called. This one
# measures a program that mounts one: `performance.md`'s shape table bills an
# opt-in payload codec a binary delta "on a route that mounts it", and that
# route cannot exist in a fixture that also builds with the flag off.
#
# The baseline row is the fixture with its transport floor mounted -- one
# operation reading octets as `Binary<OctetStream>` and dropping them, one
# writing octets back -- and no codec. So a delta is decoding and encoding
# rather than reading a body at all, which is the same floor
# `tests/alloc_codecs.rs` takes its allocation counts against.
#
# WHAT A DELTA INCLUDES, stated because attributing it all to Kynos would be
# wrong: mounting a codec pulls in the crate that implements it -- `serde_json`
# for `json`, `serde_html_form` for `form`, `multer` for `multipart`, `prost`
# for `protobuf`, `async-compression` and its gzip, brotli and zstd encoders for
# `compression` -- and each mounted operation declares a payload type carrying a
# `Schema` derive and the codec's own serialization derive. Every row below is
# the whole arrangement. It is what a program mounting the codec pays, and for
# several rows most of it is the dependency's rather than the framework's.
#
# `compression` is the row where that is not a caveat but the finding. It stands
# an order of magnitude above every other, and what is in it is three whole
# compression libraries -- the gzip, brotli and zstd backends `async-compression`
# pulls -- rather than anything Kynos wrote. Read it as the price of the
# encoders, and read `binary.tsv`'s `compression` row beside it for what the flag
# costs a program that does not mount the interceptor.
#
# The compared column is `delta`, for `binary.tsv`'s reason: relations outlive
# absolutes, and an absolute moves on a toolchain bump that changed nothing
# about Kynos. `text` is compared on the `(no codec)` floor row alone, and only
# under the toolchain named below, for `binary.tsv`'s reason too. That
# toolchain names the system C compiler because this file needs it most:
# `zstd-sys` is C, so the `compression` delta moves with the compiler.
#
# No ceiling is set here or anywhere else. `nfr.md#thresholds` sets one from a
# first recorded measurement, reviewed as a change to that document; this file
# is that first measurement, not the ceiling.
#
# toolchain: {toolchain}
# host: {host}
# cc: {cc}
# baseline: {baseline} bytes
"""

CODEGEN_TSV = "codegen.tsv"
CODEGEN_HEADER = """\
# Codegen delta. Monomorphized LLVM IR for the `cost_fixture` example, counted
# as
#   cargo llvm-lines --package kynos --example cost_fixture --color never \\
#     --sort lines --no-default-features --features openapi31[,<feature>]
# Written by `mise run cost:record`; compared by `mise run cost:features`.
#
# The fixture uses none of these features -- it mounts no codec and calls no
# optional API -- so a zero row says the collector instantiated nothing because
# nothing called it, not that the feature is free to a program that uses it.
# What each row does establish is the cost of merely enabling F to a program
# that does not use F.
#
# The dev profile, not `--release`, and that is not an oversight: `llvm-lines`
# reads pre-link IR, and a fat-LTO release build deletes the monomorphizations
# this exists to count.
#
# The compared columns are the two deltas, for `binary.tsv`'s reason, and the
# openapi31 row's `lines` under the toolchain named below.
#
# Per-function attribution is deliberately not recorded here: monomorphized
# names churn with every generic signature and a file of them would be a diff
# generator rather than a baseline. Attribution is report-only, in
# `cost-report.md`.
#
# No ceiling is set here or anywhere else -- see `nfr.md#thresholds`.
#
# toolchain: {toolchain}
# host: {host}
# cc: {cc}
# baseline: {baseline} lines
"""

# One measured kind: the baseline it is recorded to and the copy every run
# writes beside the report, that file's prose and columns, the point its
# deltas are taken against, the columns its report ranks, and its section.
Kind = namedtuple(
    "Kind",
    (
        "baseline_tsv",
        "generated",
        "header",
        "columns",
        "baseline",
        "value",
        "delta",
        "unit",
        "title",
        "note",
    ),
)
# In report order, which is also the order `main` sweeps and writes them.
KINDS = {
    "binary": Kind(
        BINARY_TSV,
        "cost-binary.tsv",
        BINARY_HEADER,
        ("text", "delta"),
        BASELINE,
        "text",
        "delta",
        "`.text` bytes",
        "Binary delta",
        "`.text` of the linked fixture, built at `--release`.",
    ),
    "codegen": Kind(
        CODEGEN_TSV,
        "cost-codegen.tsv",
        CODEGEN_HEADER,
        ("lines", "copies", "delta_lines", "delta_copies"),
        BASELINE,
        "lines",
        "delta_lines",
        "IR lines",
        "Codegen delta",
        "Monomorphized LLVM IR for the fixture, counted at the dev profile "
        "because a fat-LTO build deletes what this counts. The attributed "
        "functions below need not sum to the total: `cargo llvm-lines` "
        "counts more into `(TOTAL)` than it lists as rows.",
    ),
    "codec": Kind(
        CODEC_TSV,
        "cost-codec.tsv",
        CODEC_HEADER,
        ("text", "delta"),
        CODEC_BASELINE,
        "text",
        "delta",
        "`.text` bytes",
        "Codec delta",
        "`.text` of the *mounting* fixture, built at `--release`. The "
        "baseline is that fixture with its transport floor and no codec, "
        "so a delta is decoding and encoding rather than reading a body at "
        "all. Each delta is the codec, the crate that implements it -- "
        "`serde_json`, `serde_html_form`, `multer`, `prost`, "
        "`async-compression` -- and the payload type its operations "
        "declare, so it is not attributable to Kynos alone.",
    ),
}


def fail(message, code=1):
    """Report why the run stops, and stop with `code`."""
    print(f"cost: {message}", file=sys.stderr)
    sys.exit(code)


def capture(command, env=None):
    """Run `command`, returning its stdout; a non-zero exit is a failure."""
    printed = " ".join(str(part) for part in command)
    try:
        result = subprocess.run(
            command, cwd=ROOT, env=env, capture_output=True, text=True, check=False
        )
    except FileNotFoundError:
        return fail(f"`{command[0]}` is not on PATH; run this through mise")
    if result.returncode != 0:
        sys.stderr.write(result.stdout)
        sys.stderr.write(result.stderr)
        return fail(f"`{printed}` exited {result.returncode}")
    return result.stdout


def sweep_env():
    """The environment every build in the sweep runs under.

    An ambient flag silently changes every number recorded here, and a trend
    built on that is noise rather than a trend, so each of `AMBIENT_FLAGS` is
    refused rather than overridden -- overriding one would discard a flag the
    caller meant. A sweep under one is measuring a program the provenance
    header does not describe.
    """
    for name in AMBIENT_FLAGS:
        if os.environ.get(name):
            fail(
                f"{name} is set. It changes every number this sweep records "
                "without appearing in any of them. Unset it and run again."
            )
    return {**os.environ, "CARGO_INCREMENTAL": "0", "CARGO_TERM_COLOR": "never"}


def toolchain():
    """The rustc version, host triple and C compiler the numbers belong to."""
    report = capture(["rustc", "-vV"])
    host = next(
        line.removeprefix("host: ")
        for line in report.splitlines()
        if line.startswith("host: ")
    )
    return report.splitlines()[0].removeprefix("rustc "), host, c_compiler(host)


def c_compiler(host, environ=None):
    """The first line of `--version` from the C compiler `cc-rs` would pick.

    Picked as `cc-rs` picks it for a build whose target is the host, which is
    every build this sweep makes: the triple's own variables, then
    `TARGET_CC`, then `CC`, then `cc`. Absent is a failure rather than a
    blank, for `llvm_size`'s reason: a trend that silently stops naming an
    instrument cannot say when the instrument changed.
    """
    environ = os.environ if environ is None else environ
    names = (f"CC_{host}", f"CC_{host.replace('-', '_')}", "TARGET_CC", "CC")
    command = next(
        (shlex.split(environ[name]) for name in names if environ.get(name)), ["cc"]
    )
    try:
        result = subprocess.run(
            [*command, "--version"], capture_output=True, text=True, check=False
        )
    except FileNotFoundError:
        result = None
    if result is None or result.returncode != 0 or not result.stdout.strip():
        return fail(
            f"`{shlex.join(command)} --version` named no C compiler. `cc-rs` "
            "builds `zstd-sys` with it, so a baseline records which one; "
            "install one or point `CC` at it.",
            2,
        )
    return result.stdout.strip().splitlines()[0]


def llvm_size(host):
    """`llvm-size` from the active toolchain, never the runner's binutils.

    Deliberately no fallback to GNU `size`. The two disagree about what they
    print, and switching instruments partway through a trend is exactly the
    noise a trend must not have, so an absent tool is a failure that names what
    to install.
    """
    sysroot = capture(["rustc", "--print", "sysroot"]).strip()
    path = Path(sysroot) / "lib" / "rustlib" / host / "bin" / "llvm-size"
    if not path.is_file():
        fail(
            f"{path} is missing. It ships with the `llvm-tools` "
            "component, which `mise.toml` pins; `mise install` restores it. "
            "This sweep does not fall back to binutils `size`.",
            2,
        )
    return path


def points():
    """The feature sets swept, baseline first and `--all-features` last.

    Read off disk rather than restated here, for `publish:check`'s reason: a
    feature added to `Cargo.toml` is swept the day it is added rather than the
    day someone remembers this list.
    """
    metadata = json.loads(
        capture(["cargo", "metadata", "--no-deps", "--format-version", "1"])
    )
    package = next(p for p in metadata["packages"] if p["name"] == "kynos")
    yield BASELINE, ["--no-default-features", "--features", BASELINE]
    for feature in sorted(set(package["features"]) - EXCLUDED):
        yield feature, ["--no-default-features", "--features", f"{BASELINE},{feature}"]
    yield ALL_FEATURES, ["--all-features"]


def codec_points():
    """The feature sets the codec sweep visits, its floor-only baseline first.

    Written from `CODECS` rather than read off the manifest, which is the one
    place this file departs from `points()`. A codec is not something
    `[features]` marks: `json` and `cookie` are the same shape of entry there,
    and only `performance.md`'s shape table distinguishes them. Deriving the
    list would mean deriving it from a guess.
    """
    yield (
        CODEC_BASELINE,
        ["--no-default-features", "--features", CODEC_BASELINE_FEATURES],
    )
    for codec in sorted(CODECS):
        yield (
            codec,
            [
                "--no-default-features",
                "--features",
                f"{CODEC_BASELINE_FEATURES},{codec}",
            ],
        )


def measure_binary(size, flags, env, example=FIXTURE):
    """`.text` of the fixture built at one point.

    `.text` rather than the file size because it excludes the two sections that
    move without the code moving: symbol names, and the panic-message paths in
    `.rodata` that change when a file is renamed.
    The path comes from cargo rather than from `target/release/examples/`,
    because that guess is wrong wherever `CARGO_TARGET_DIR` or a
    `.cargo/config.toml` moves the build. Guessing it is the one way this
    sweep could report a wrong number as a right one: every build would land
    elsewhere, `llvm-size` would read one stale binary twenty-five times, and
    a table of zeroes would exit 0 saying nothing had drifted.
    """
    built = capture(
        [
            "cargo", "build", "-p", "kynos", "--release",
            "--example", example,
            "--message-format=json-render-diagnostics", *flags,
        ],
        env,
    )
    artifact = None
    for line in built.splitlines():
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (
            message.get("reason") == "compiler-artifact"
            and message.get("executable")
            and message.get("target", {}).get("name") == example
        ):
            artifact = message["executable"]
    if artifact is None:
        return fail(f"cargo reported no `{example}` executable")
    for line in capture([str(size), "-A", artifact]).splitlines():
        fields = line.split()
        if len(fields) >= 2 and fields[0] == ".text":
            return int(fields[1])
    return fail(f"llvm-size printed no `.text` section for {artifact}")


def parse_llvm_lines(output):
    """`cargo llvm-lines` output as its `(TOTAL)` pair and its function rows.

    Separate from the call that produces it so the two patterns above are
    reachable from a test: this is the step that turns a tool's text into every
    number the codegen half reports, and a silent regression in it yields a
    plausible wrong attribution rather than a failure. `total` is `None` when
    the output held no `(TOTAL)` row, which the caller reports as a
    measurement that could not be made.
    """
    total, functions = None, {}
    for line in output.splitlines():
        row = LLVM_LINES_ROW.match(line)
        if row is None:
            continue
        lines, copies = int(row[1]), int(row[2])
        name = DISAMBIGUATOR.sub("", row[3])
        if name == "(TOTAL)":
            total = (lines, copies)
        else:
            functions[name] = (lines, copies)
    return total, functions


def measure_codegen(flags, env):
    """The fixture's `(TOTAL)` IR lines and copies, and its per-function rows."""
    output = capture(
        [
            "cargo", "llvm-lines", "--package", "kynos",
            "--example", FIXTURE, "--color", "never", "--sort", "lines",
            *flags,
        ],
        env,
    )
    total, functions = parse_llvm_lines(output)
    if total is None:
        return fail("cargo llvm-lines printed no `(TOTAL)` row")
    return total, functions


def sweep_text(kind, points, example, baseline, env, host):
    """`.text` of `example` at every one of `points`, and each delta against
    `baseline`'s.

    `kind` names the sweep in progress lines. What a delta means is the
    kind's: the binary kind holds the program fixed and varies only the
    features, while the codec kind varies the *program* on purpose -- a codec
    point mounts two operations its floor does not -- so `baseline` is always
    that kind's own floor.
    """
    size = llvm_size(host)
    text = {}
    for label, flags in points:
        print(f"cost: {kind} {label}", file=sys.stderr, flush=True)
        text[label] = measure_binary(size, flags, env, example)
    base = text[baseline]
    return {
        label: {"text": value, "delta": value - base}
        for label, value in text.items()
    }


def sweep_codegen(env):
    """IR lines and copies at every point, plus per-point function tables."""
    totals, functions = {}, {}
    for label, flags in points():
        print(f"cost: codegen {label}", file=sys.stderr, flush=True)
        totals[label], functions[label] = measure_codegen(flags, env)
    base_lines, base_copies = totals[BASELINE]
    rows = {
        label: {
            "lines": lines,
            "copies": copies,
            "delta_lines": lines - base_lines,
            "delta_copies": copies - base_copies,
        }
        for label, (lines, copies) in totals.items()
    }
    return rows, functions


def read_recorded(path):
    """A committed baseline: its rows and the toolchain that measured them.

    `None` when nothing is recorded. The two header lines `write_tsv` emits for
    provenance are kept rather than dropped with the rest of the `#` prose. A
    drift is a difference against these rows, and a difference measured by a
    different rustc is not the same claim as one measured by this one, so the
    report has to be able to tell a reader which it is holding.

    `None` also when the file parses but holds nothing to compare against. A
    baseline is unusable two ways short of being absent: a column header with
    no row under it, and a row whose cells do not line up with that header --
    which is what a conflicted file looks like, since `<<<<<<< HEAD` splits
    into a single cell and lands beside the real rows. Either would be worse
    than no baseline: the report would stop saying it has nothing to compare
    against and print a drift verdict for a comparison it never made.
    """
    if not path.is_file():
        return None
    return parse_recorded(path.read_text())


def parse_recorded(text):
    """`read_recorded` over a baseline's text, wherever it was read from."""
    stated, rows = {}, []
    for line in text.splitlines():
        if not line:
            continue
        if line.startswith("#"):
            header = PROVENANCE.match(line)
            if header is not None:
                stated[header[1]] = header[2]
            continue
        rows.append(line.split("\t"))
    if len(rows) < 2:
        return None
    names, *body = rows
    if any(len(cells) != len(names) for cells in body):
        return None
    return Recorded(
        stated.get("toolchain"),
        stated.get("host"),
        stated.get("cc"),
        {
            cells[0]: dict(zip(names[1:], (int(cell) for cell in cells[1:])))
            for cells in body
        },
    )


def released():
    """The last release reachable from HEAD, and the baselines it shipped with.

    `(tag, {name: Recorded or None})`, or `(None, {})` when no `kynos-v*` tag
    is reachable. Read from the tag rather than from the working tree: the
    release gate makes the baselines a release carries the numbers that release
    measured, so this is the cost of the last release without rebuilding it --
    which an older tag could not be relied on to do against today's fixtures.

    A tag that predates the baselines, as `kynos-v0.1.0` does, reads as `None`
    for each table rather than as a failure. Git's own failures, an absent
    `git` among them, are the same absence: this is context for the report and
    never a measurement, and it runs after every build has already been paid
    for.
    """

    def git(*args):
        try:
            done = subprocess.run(
                ["git", *args], cwd=ROOT, capture_output=True, text=True, check=False
            )
        except FileNotFoundError:
            return None
        return done.stdout if done.returncode == 0 else None

    tag = git("describe", "--tags", "--abbrev=0", "--match", "kynos-v*")
    if tag is None:
        return None, {}
    tag = tag.strip()
    tables = {}
    for name in (kind.baseline_tsv for kind in KINDS.values()):
        shown = git("show", f"{tag}:{COST.relative_to(ROOT).as_posix()}/{name}")
        tables[name] = None if shown is None else parse_recorded(shown)
    return tag, tables


def render_tsv(header, names, rows):
    """A baseline file's text: `#` prose, one header line, one line per point."""
    lines = ["\t".join(["feature", *names])]
    lines += [
        "\t".join([label, *(str(values[name]) for name in names)])
        for label, values in rows.items()
    ]
    return header + "\n".join(lines) + "\n"


def write_tsv(path, header, names, rows):
    """`render_tsv`, written to `path`."""
    path.write_text(render_tsv(header, names, rows))


def recorded_versions(recorded):
    """What measured `recorded`, in `toolchain()`'s order."""
    return recorded.toolchain, recorded.host, recorded.cc


def named(versions):
    """A toolchain as the report states it; an unnamed part says so."""
    rustc, host, cc = (
        "an unnamed one" if part is None else f"`{part}`" for part in versions
    )
    return f"{rustc} on {host} with {cc}"


def same_toolchain(recorded, versions):
    """Whether `recorded` was measured by the compilers this run uses."""
    return recorded is not None and recorded_versions(recorded) == tuple(versions)


def table(rows, recorded, value, delta, unit, versions, baseline=BASELINE):
    """The per-kind report table, and the two buckets it ranks points by.

    Two buckets rather than one, because a point the recorded baseline has no
    row for has no drift: there is nothing for it to have drifted from, and
    ranking it beside the points that did drift would put two different
    quantities in one list. It is collected as `fresh` and ranked by what it
    costs instead, so the run that first measures a new feature still ranks
    and attributes it rather than leaving it in the table alone.

    The baseline row is the exception to comparing deltas. Its delta is zero by
    construction, so its drift is its absolute instead: the floor every other
    row is a delta over, and the one number that moves when a change costs
    every program alike. It is compared only under the toolchain that recorded
    it, because across a toolchain bump an absolute is a fact about rustc.
    """
    lines = [
        f"| feature | {unit} | delta | recorded | drift |",
        "| --- | ---: | ---: | ---: | ---: |",
    ]
    drifts, fresh = {}, {}
    for label, measured in rows.items():
        if label == baseline and recorded is not None:
            floor = recorded.rows.get(label, {}).get(value)
            if floor is None or not same_toolchain(recorded, versions):
                shown, moved = "—", "—"
            else:
                drifts[label] = measured[value] - floor
                shown, moved = f"{floor}", f"{drifts[label]:+}"
            lines.append(
                f"| `{label}` | {measured[value]} | {measured[delta]:+} "
                f"| {shown} | {moved} |"
            )
            continue
        was = None if recorded is None else recorded.rows.get(label, {}).get(delta)
        if was is None:
            shown, moved = ("—", "—") if recorded is None else ("—", "new")
            # Not on a first run, which `movers` ranks, nor for the baseline.
            if recorded is not None and label != baseline:
                fresh[label] = measured[delta]
        else:
            moved_by = measured[delta] - was
            drifts[label] = moved_by
            shown, moved = f"{was:+}", f"{moved_by:+}"
        lines.append(
            f"| `{label}` | {measured[value]} | {measured[delta]:+} "
            f"| {shown} | {moved} |"
        )
    return "\n".join(lines), drifts, fresh


def movers(rows, drifts, recorded, delta, baseline=BASELINE):
    """The points to list, ranked, and what the ranking means.

    By drift once there is a recorded baseline to have drifted from, and by raw
    cost before that -- a first run has no recorded deltas to have moved away
    from, and ranking it by nothing would print an empty list.
    """
    if recorded is None:
        ranked = [
            (label, measured[delta])
            for label, measured in rows.items()
            if label != baseline
        ]
        heading = f"Largest cost, against the `{baseline}` baseline"
    else:
        ranked = list(drifts.items())
        heading = "Largest drift, against the recorded baseline"
    # Only what actually moved, so a steady state reads `- none`.
    ranked = [row for row in ranked if row[1] != 0]
    ranked.sort(key=lambda item: (-abs(item[1]), item[0]))
    return ranked[:TOP], heading


def attribute(label, functions):
    """One point's composition: how its monomorphizations differ from baseline.

    This is the feature's standing cost against `openapi31` in *this* run. It
    is deliberately not the drift the list above may have ranked by, and the
    two must not be confused: drift is measured against the recorded baseline,
    and no per-function drift can be computed because per-function counts are
    not recorded -- `codegen.tsv` says why, and it is a decision rather than an
    omission. The heading printed above these blocks says which quantity this
    is, for that reason.

    Report-only, and not recorded: these names churn with every generic
    signature, so a committed file of them would be a diff generator rather
    than a baseline.
    """
    base, here = functions[BASELINE], functions[label]
    # The union of both name sets, so a removed monomorphization is attributed.
    moved = []
    for name in set(base) | set(here):
        lines, copies = here.get(name, (0, 0))
        was = base.get(name, (0, 0))[0]
        if lines != was:
            moved.append((name, lines - was, copies))
    if not moved:
        return [f"##### `{label}`", "", "- no monomorphization moved", ""]
    moved.sort(key=lambda row: (-abs(row[1]), row[0]))
    listed = []
    for name, lines, copies in moved[:TOP]:
        if copies == 0:
            tally = "not instantiated here"
        else:
            tally = f"{copies} " + ("copy" if copies == 1 else "copies")
        listed.append(f"- `{name}` {lines:+} lines, {tally}")
    return [f"##### `{label}`", "", *listed, ""]


def newcomers(fresh):
    """The points the recorded baseline has no row for, ranked by cost.

    Zero is kept here, unlike in `movers`. There the filter drops rows that did
    not move, which are noise; here a zero is the finding -- a feature added to
    `Cargo.toml` that costs a program not using it nothing is exactly what a
    reader of this section wants told, and dropping it would leave the feature
    unmentioned in the one run that first measured it.
    """
    return sorted(fresh.items(), key=lambda item: (-abs(item[1]), item[0]))[:TOP]


def provenance(recorded, versions):
    """What compiler the drift column subtracts across, when there is one.

    A drift is a fact about Kynos only when both measurements came from the
    same rustc, host and C compiler; across a bump of any of them it is a fact
    about the compiler, and the two render identically in a table of numbers. `write_tsv` writes the recording
    toolchain into the baseline's header; this reads it back and says so.
    """
    if recorded is None:
        return []
    live = named(versions)
    if None in recorded_versions(recorded):
        return [
            "The recorded baseline does not name the whole toolchain that "
            "measured it, so the drift column may mix toolchains: this run is "
            f"{live}.",
            "",
        ]
    was = named(recorded_versions(recorded))
    if same_toolchain(recorded, versions):
        return [f"Drift is against a baseline recorded by {was}, as here.", ""]
    return [
        f"**The drift column mixes toolchains.** The baseline was recorded by "
        f"{was}; this run is {live}. A drift below need not be a change in "
        "Kynos.",
        "",
    ]


def unrecorded(name, rows, recorded, versions):
    """Every way `rows` differs from what `cost:record` last wrote to `name`.

    Empty exactly when recording this run would leave every number in `name`
    and the toolchain it names unchanged, which is the whole of what the
    release gate asks. The prose above them is the script's rather than a
    measurement, so a change to it alone is not a reason. Every column is
    compared, the absolutes included: under one toolchain an absolute is a
    fact about Kynos, and it is the one number that moves when every feature
    pays for a change.

    A different toolchain, host or C compiler is one reason and ends the
    comparison. Its differences would be facts about the compiler, and they are
    cleared the same way -- by recording under the toolchain that now builds
    the release.
    """
    if recorded is None:
        return [f"`{name}` has no recorded baseline"]
    live = named(versions)
    if not same_toolchain(recorded, versions):
        was = named(recorded_versions(recorded))
        return [f"`{name}` was recorded by {was}; this run is {live}"]
    reasons = []
    for label, measured in rows.items():
        was = recorded.rows.get(label)
        if was is None:
            reasons.append(f"`{name}` has no row for `{label}`")
            continue
        for column, value in measured.items():
            if was.get(column) != value:
                reasons.append(
                    f"`{name}` `{label}` {column}: recorded {was.get(column)}, "
                    f"measured {value}"
                )
    reasons += [
        f"`{name}` records `{label}`, which this run did not measure"
        for label in recorded.rows
        if label not in rows
    ]
    return reasons


def gate(reasons):
    """The release gate's verdict, as the report's first section."""
    if not reasons:
        return [
            "### Release gate: recorded",
            "",
            "Every number below is the one committed under `crates/kynos/cost/`.",
            "",
        ]
    return [
        "### Release gate: not recorded",
        "",
        "These numbers are not the committed ones. To accept them, run the "
        "**Accept cost** workflow from the Actions tab: it opens a pull "
        "request recording them, described by a digest of what moved, and "
        "merging it accepts this release's cost (`docs/releasing.md`, step "
        "3). `mise run cost:record` in a pull request of its own does the "
        "same by hand.",
        "",
        *[f"- {reason}" for reason in reasons],
        "",
    ]


def since_release(rows, release, value, delta, versions, baseline):
    """What moved in one table since the last release, all of it, by how far.

    Every mover rather than the top few: this is what a release reviewer reads
    to decide whether the cost a release adds was meant, and a list cut at five
    would hide the sixth. The same subtraction as the drift column, against the
    tag's baselines rather than the working tree's, so the floor is compared
    under the same toolchain condition and a mixed toolchain is said.
    """
    tag, was = release
    if tag is None:
        return [
            "#### Since the last release",
            "",
            "No `kynos-v*` tag is reachable from this commit, so there is no "
            "release to compare against.",
            "",
        ]
    if was is None:
        return [
            f"#### Since `{tag}`",
            "",
            f"`{tag}` shipped no baseline for this table, so there is nothing "
            "to compare against until a release that records one.",
            "",
        ]
    _, drifts, fresh = table(rows, was, value, delta, "", versions, baseline)
    moved = sorted(
        ((label, by) for label, by in drifts.items() if by != 0),
        key=lambda item: (-abs(item[1]), item[0]),
    )
    listed = [
        f"- `{label}`{' floor' if label == baseline else ''} {by:+}"
        for label, by in moved
    ]
    listed += [
        f"- `{label}` not in `{tag}`, costs {cost:+}"
        for label, cost in sorted(fresh.items())
    ]
    return [
        f"#### Since `{tag}`",
        "",
        *provenance(was, versions),
        *(listed or ["- nothing moved"]),
        "",
    ]


def section(
    title,
    note,
    rows,
    recorded,
    value,
    delta,
    unit,
    versions,
    functions=None,
    baseline=BASELINE,
    release=None,
):
    """One kind's table, its ranked points, and optionally its attribution.

    `release` is `(tag, Recorded or None)` for the last release, and `None`
    when no comparison against one was asked for.
    """
    body, drifts, fresh = table(
        rows, recorded, value, delta, unit, versions, baseline
    )
    ranked, heading = movers(rows, drifts, recorded, delta, baseline)
    listed = [
        f"- `{label}`{' floor' if label == baseline else ''} {moved:+}"
        for label, moved in ranked
    ] or ["- none"]
    floor = []
    if recorded is not None:
        floor = [
            f"The `{baseline}` row's recorded and drift columns are absolute: the "
            "floor every delta is taken over, which every program pays. They "
            "are compared only when this toolchain recorded the baseline.",
            "",
        ]
    out = [
        f"### {title}",
        "",
        note,
        "",
        *provenance(recorded, versions),
        body,
        "",
        *floor,
        f"#### {heading}",
        "",
        *listed,
        "",
    ]
    if release is not None:
        out += since_release(rows, release, value, delta, versions, baseline)
    new = newcomers(fresh)
    if new:
        out += [
            "#### Not in the recorded baseline, ranked by cost against "
            f"`{baseline}`",
            "",
            "These points have no drift to rank: the recorded baseline has no "
            "row for them, so there is nothing for them to have drifted from. "
            "What is ranked is what each costs in this run. Recording the "
            "baseline is what gives them a drift.",
            "",
            *[f"- `{label}` {cost:+}" for label, cost in new],
            "",
        ]
    # Not the baseline: its floor moved, but its composition against itself is
    # empty by construction.
    attributed = [label for label, _ in ranked if label != baseline]
    attributed += [label for label, _ in new]
    if functions is not None and attributed:
        out += [
            f"#### What those features instantiate, against `{baseline}`",
            "",
            "Each block is the listed feature's own composition in this run: "
            f"the monomorphizations that differ between it and the `{baseline}` "
            "baseline. Where the ranking above is by drift, this is *not* an "
            "explanation of that drift — per-function counts are not recorded "
            "in the baseline, so no per-function drift exists to show.",
            "",
        ]
        for label in attributed:
            out += attribute(label, functions)
    return out


def report(
    binary,
    codegen,
    functions,
    codec,
    recorded,
    versions,
    verdict=None,
    release=None,
):
    """The trend report, as Markdown.

    A trend and nothing more: it states what moved and by how much, and passes
    no verdict on whether a number is too large. There is no ceiling to compare
    against, and `nfr.md#thresholds` holds that guessing one is worse than
    having none. `verdict` is the release gate's reasons under
    `KYNOS_COST=check`, and `None` otherwise; it says whether the numbers were
    recorded, never whether they are too large. `release` is what `released`
    returns, and `None` when no comparison against a release was asked for.
    """

    def shipped(name):
        return None if release is None else (release[0], release[1].get(name))

    out = [
        "## Per-feature cost",
        "",
        f"Measured by toolchain {named(versions)}. Each "
        "section states which toolchain recorded the baseline its drift column "
        "is taken against, which need not be this one, and which of the two "
        "fixtures it weighed.",
        "",
        "The first two sections build `crates/kynos/cost/fixture.rs` at each "
        "feature. That fixture uses none of them -- it mounts no codec and "
        "calls no optional API -- so a zero row says the linker stripped, or "
        "the collector never instantiated, what nothing called. It does not "
        "say the feature is free to a program that uses it. What a row does "
        "establish is the cost of merely enabling F to a program that does "
        "not use F.",
        "",
        "The codec section answers the other question, over "
        "`crates/kynos/cost/codec.rs`, which mounts one operation each way per "
        "codec. No program answers both: a route naming `Json<T>` cannot "
        "compile with `json` off.",
        "",
        "No ceiling is applied. This reports a trend; a threshold is set from a "
        "recorded measurement as a change to `docs/nfr.md`.",
        "",
    ]
    if verdict is not None:
        out += gate(verdict)
    measured = {"binary": binary, "codegen": codegen, "codec": codec}
    for name, kind in KINDS.items():
        if measured[name] is None:
            continue
        out += section(
            kind.title,
            kind.note,
            measured[name],
            recorded[kind.baseline_tsv],
            kind.value,
            kind.delta,
            kind.unit,
            versions,
            functions if name == "codegen" else None,
            kind.baseline,
            shipped(kind.baseline_tsv),
        )
    return "\n".join(out) + "\n"


def main():
    parsed = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parsed.add_argument(
        "--kind",
        choices=("all", "binary", "codegen", "codec"),
        default="all",
        help="which part of the sweep to run (default: all)",
    )
    kind = parsed.parse_args().kind

    env = sweep_env()
    versions = toolchain()
    recorded = {
        k.baseline_tsv: read_recorded(COST / k.baseline_tsv) for k in KINDS.values()
    }

    selected = set(KINDS) if kind == "all" else {kind}
    measured = dict.fromkeys(KINDS)
    functions = None
    if "binary" in selected:
        measured["binary"] = sweep_text(
            "binary", points(), FIXTURE, BASELINE, env, versions[1]
        )
    if "codegen" in selected:
        measured["codegen"], functions = sweep_codegen(env)
    if "codec" in selected:
        measured["codec"] = sweep_text(
            "codec", codec_points(), CODEC_FIXTURE, CODEC_BASELINE, env, versions[1]
        )

    written = [
        (
            k.baseline_tsv,
            k.generated,
            k.header.format(
                toolchain=versions[0],
                host=versions[1],
                cc=versions[2],
                baseline=measured[name][k.baseline][k.value],
            ),
            list(k.columns),
            measured[name],
        )
        for name, k in KINDS.items()
        if measured[name] is not None
    ]

    mode = os.environ.get("KYNOS_COST")
    verdict = None
    if mode == "check":
        verdict = [
            reason
            for name, _, _, _, rows in written
            for reason in unrecorded(name, rows, recorded[name], versions)
        ]

    text = report(
        measured["binary"],
        measured["codegen"],
        functions,
        measured["codec"],
        recorded,
        versions,
        verdict,
        released(),
    )
    (ROOT / "cost-report.md").write_text(text)
    print(text)

    overwrite = mode == "overwrite"
    for name, generated, header, names, rows in written:
        write_tsv(ROOT / generated, header, names, rows)
        if overwrite:
            COST.mkdir(parents=True, exist_ok=True)
            write_tsv(COST / name, header, names, rows)
            print(f"cost: recorded {COST / name}", file=sys.stderr)

    missing = [name for name, _, _, _, _ in written if recorded[name] is None]
    if missing and not overwrite:
        print(
            f"cost: no baseline recorded for {', '.join(missing)}; "
            "run `mise run cost:record`",
            file=sys.stderr,
        )

    # Last, so a refused release still leaves the report and tables behind.
    if verdict:
        for reason in verdict:
            print(f"cost: {reason}", file=sys.stderr)
        fail(
            "the release gate found numbers nobody recorded; "
            "run the Accept cost workflow, or `mise run cost:record`, and "
            "review the diff",
            UNRECORDED,
        )


# Guarded so `cost_features_test.py` can import the pure functions.
if __name__ == "__main__":
    main()
