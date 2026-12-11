"""Prepares the pull request that accepts what a release costs.

`cost-accept.yml` runs it from its checkout of `master` once it has downloaded
the `cost-report` artifact of the release pull request's refused `Cost trend`
run. It reads the three `cost-*.tsv` tables that run measured, renders each as
`mise run cost:record` would write it under `crates/kynos/cost/`, and where
that changes a committed baseline writes two files the next steps send: the
body of a `createCommitOnBranch` request, and the pull request's description.

The description is the digest of the gate's report: why the gate refused, each
number that moved, and what merging decides. It stands alone, so whoever reads
it next has no need of the full report or of this repository's history.

Nothing from the artifact is executed or committed as it arrived. Its tables
are parsed into integers and the three compiler names `write_tsv` records, and
each baseline is rendered again from those under `master`'s own header, so a
table this script cannot read is refused rather than copied.

Run as `mise run cost:accept`, with `REPORT` (the artifact's directory),
`RUN_ID`, `RUN_URL`, `RELEASE_PR`, `RELEASE_TITLE`, `RELEASE_HEAD`, `HEAD` (the
`master` commit the branch is created at), `GITHUB_REPOSITORY`, `RUNNER_TEMP`
and `GITHUB_OUTPUT` as the workflow step has them. Where the compiler changed
since the record, `BRIDGE`, `BRIDGE_URL` and `BRIDGE_SHA` name the artifact of
`master`'s last run on the recorded compilers, which splits each move into
Kynos's and the compiler's. It sets the outputs
`branch`, `title`, `request` and `body`, and none where every baseline already
holds what the run measured.
"""

import base64
import json
import os
import re
import sys
from pathlib import Path

import cost_features as cost

ROOT = cost.ROOT
COST = cost.COST

MUTATION = (
    "mutation($input: CreateCommitOnBranchInput!) "
    "{ createCommitOnBranch(input: $input) { commit { oid } } }"
)
# Release-plz's title, `chore: release v0.7.0`.
VERSION = re.compile(r"\bv(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\b")
# What each table weighs, as the digest names it.
UNITS = {"binary": "bytes", "codegen": "IR lines", "codec": "bytes"}
WHAT = {
    "binary": "`.text` of a `--release` program that enables the feature and "
    "uses none of it",
    "codegen": "LLVM IR the same program instantiates, at the dev profile",
    "codec": "`.text` of a `--release` program that mounts one operation each "
    "way through the codec, its implementing crate included",
}


class Refused(Exception):
    """Why no pull request could be prepared."""


def measured(directory):
    """The artifact's tables, as `{kind: Recorded}`, refusing one it cannot read.

    A table is refused when it is absent, a link, unparseable, silent about a
    compiler, missing its floor row, or holding other columns than `master`'s
    `cost:record` writes: committing any of those would record a baseline the
    gate then compares against blind.
    """
    tables = {}
    for name, kind in cost.KINDS.items():
        path = Path(directory) / kind.generated
        if path.is_symlink() or not path.is_file():
            raise Refused(f"the artifact holds no `{kind.generated}`")
        table = cost.parse_recorded(path.read_text())
        if table is None:
            raise Refused(f"`{kind.generated}` holds no table")
        if None in cost.recorded_versions(table):
            raise Refused(f"`{kind.generated}` does not name its compilers")
        if kind.baseline not in table.rows:
            raise Refused(f"`{kind.generated}` has no `{kind.baseline}` row")
        for label, values in table.rows.items():
            if set(values) != set(kind.columns):
                raise Refused(
                    f"`{kind.generated}` `{label}` has columns {sorted(values)}, "
                    f"not {sorted(kind.columns)}"
                )
        tables[name] = table
    return tables


def rendered(kind, table):
    """`table` as `cost:record` writes `kind`'s baseline."""
    header = kind.header.format(
        toolchain=table.toolchain,
        host=table.host,
        cc=table.cc,
        baseline=table.rows[kind.baseline][kind.value],
    )
    return cost.render_tsv(header, list(kind.columns), table.rows)


def release_version(title):
    """The version a release pull request's title names, or `None`."""
    found = VERSION.search(title or "")
    return None if found is None else found[1]


def title(version):
    """The pull request's title, which is also its commit's headline."""
    head = "release head" if version is None else f"v{version} release head"
    return f"chore(cost): re-record the baselines for the {head}"


def compilers(name, was, now):
    """How the compilers changed between `was` and `now`, as digest lines."""
    parts = []
    for label, before, after in zip(
        ("rustc", "host", "C compiler"),
        cost.recorded_versions(was),
        cost.recorded_versions(now),
    ):
        if before != after:
            parts.append(f"{label} `{before}` → `{after}`")
    return parts


def changes(name, kind, was, now):
    """One table's moves: `(moved, new, gone, quiet)`.

    `moved` holds `(label, recorded, measured)` for the floor's absolute and for
    every other row's delta that changed; `quiet` counts rows whose delta held
    while another delta, a copy count, moved. A row's own absolute is not
    counted: it is the floor plus the delta, so it moves whenever the floor does.
    """
    secondary = [
        column
        for column in kind.columns
        if column.startswith("delta_") and column != kind.delta
    ]
    moved, new, gone, quiet = [], [], [], 0
    for label, values in now.rows.items():
        before = None if was is None else was.rows.get(label)
        if before is None:
            if was is not None:
                new.append((label, values[kind.delta]))
            continue
        column = kind.value if label == kind.baseline else kind.delta
        if before[column] != values[column]:
            moved.append((label, before[column], values[column]))
        elif any(before[column] != values[column] for column in secondary):
            quiet += 1
    if was is not None:
        gone = [label for label in was.rows if label not in now.rows]
    moved.sort(key=lambda row: (-abs(row[2] - row[1]), row[0]))
    return moved, new, gone, quiet


def share(by, floor):
    """`by` as a share of `floor`, for a reader with no feel for the units."""
    return "—" if not floor else f"{by / floor:+.2%}"


def bridged(committed, bridge):
    """The tables of `bridge` measured by the compilers `committed` names.

    `bridge` is `measured`'s result for `master`'s last run on the recorded
    compilers, or `None`. Only a table measured under the committed baseline's
    own compilers splits a move: its difference from that baseline is Kynos's
    alone, and the rest of the move is the compiler's and what merged after.
    """
    if bridge is None:
        return {}
    return {
        name: table
        for name, table in bridge.items()
        if committed.get(name) is not None
        and cost.recorded_versions(table) == cost.recorded_versions(committed[name])
    }


def digest(tables, committed, context, bridge=None):
    """The pull request's description.

    `tables` is `measured`'s result, `committed` the baselines on `master` as
    `{kind: Recorded or None}`, and `context` the run's `RUN_URL`,
    `RELEASE_PR`, `RELEASE_HEAD` and `version`. `bridge` is `bridged`'s
    result, with `BRIDGE_URL` and `BRIDGE_SHA` in `context` naming its run.
    """
    version = context.get("version")
    release = "this release" if version is None else f"v{version}"
    out = [
        f"Accepts what {release} costs, so the release pull request's "
        "`Cost trend` gate passes. The numbers are the ones "
        f"[the gate's run]({context['RUN_URL']}) measured on "
        f"#{context['RELEASE_PR']} at `{context['RELEASE_HEAD'][:12]}`, copied "
        "into `crates/kynos/cost/` unchanged.",
        "",
        "**Merging accepts the cost. Closing sends it back**: an increase "
        "nobody meant is then a fix on `master`, and the gate asks again.",
        "",
        "> Opened by `github-actions[bot]`, so no check starts by itself: "
        "close and reopen this pull request to run CI.",
        "",
        "## Why the gate refused",
        "",
    ]

    split = bridged(committed, bridge)
    reasons, sections, drifted = [], [], False
    changed_compilers = {}
    for name, kind in cost.KINDS.items():
        now, was = tables[name], committed.get(name)
        if was is None:
            reasons.append(f"- `{kind.baseline_tsv}` had no baseline at all.")
            continue
        moved_compilers = compilers(name, was, now)
        if moved_compilers:
            changed_compilers.setdefault(tuple(moved_compilers), []).append(
                kind.baseline_tsv
            )
        moved, new, gone, quiet = changes(name, kind, was, now)
        if moved and not moved_compilers:
            drifted = True
        if new:
            listed = ", ".join(f"`{label}` ({by:+})" for label, by in new)
            reasons.append(
                f"- `{kind.baseline_tsv}` gains rows nothing was recorded "
                f"for: {listed}. Recording them is what gives them a drift "
                "next time."
            )
        if gone:
            listed = ", ".join(f"`{label}`" for label in gone)
            reasons.append(f"- `{kind.baseline_tsv}` loses rows: {listed}.")
        sections.append(
            (name, kind, now, moved, len(new), quiet, bool(moved_compilers))
        )

    for moved_compilers, names in changed_compilers.items():
        whole = all(
            name in split
            for name, kind in cost.KINDS.items()
            if kind.baseline_tsv in names
        )
        if whole:
            then = (
                f"[`master`'s last run]({context['BRIDGE_URL']}) on the old "
                f"compiler, at `{context['BRIDGE_SHA'][:12]}`, splits each move "
                "below: *Kynos* is what changed under the old compiler, and "
                "*compiler + later* is the rest."
            )
        else:
            then = (
                "No run of `master` on the old compiler is left to split the "
                "moves by, so every number in those tables may have moved for "
                "that reason alone, and none of their moves is evidence about "
                "Kynos by itself."
            )
        reasons.insert(
            0,
            "- **The compiler changed** for "
            + ", ".join(f"`{n}`" for n in names)
            + ": "
            + "; ".join(moved_compilers)
            + ". "
            + then,
        )
    if drifted:
        reasons.append(
            "- **Numbers moved under the same compiler.** Those moves are "
            "Kynos's own, or for a codec row its implementing crate's."
        )
    out += reasons or ["- Only a copy count moved; see below."]
    out += [
        "",
        "## What you are accepting",
        "",
        "Every number that moved, largest first. A feature's number is what "
        "enabling it adds over the floor; the floor is what every program "
        "pays, and its row compares the absolute. *vs floor* puts each move "
        "against the floor measured now.",
        "",
    ]
    for name, kind, now, moved, fresh, quiet, across in sections:
        floor = now.rows[kind.baseline][kind.value]
        out += [
            f"### {kind.title} — {UNITS[name]}",
            "",
            f"{WHAT[name]}; the floor `{kind.baseline}` is "
            f"{floor} {UNITS[name]}."
            + (
                " Measured across the compiler change above."
                if across and name not in split
                else ""
            ),
            "",
        ]
        middle = split.get(name)
        if not moved:
            out += ["Nothing moved.", ""]
        else:
            if middle is None:
                out += [
                    "| row | recorded | now | change | vs floor |",
                    "| --- | ---: | ---: | ---: | ---: |",
                ]
            else:
                out += [
                    "| row | recorded | now | change | Kynos | compiler + later "
                    "| vs floor |",
                    "| --- | ---: | ---: | ---: | ---: | ---: | ---: |",
                ]
            for label, before, after in moved:
                at_floor = label == kind.baseline
                shown = (
                    f"| floor `{label}` | {before} | {after} "
                    if at_floor
                    else f"| `{label}` | {before:+} | {after:+} "
                )
                shown += f"| {after - before:+} "
                if middle is not None:
                    column = kind.value if at_floor else kind.delta
                    between = middle.rows.get(label, {}).get(column)
                    shown += (
                        "| — | — "
                        if between is None
                        else f"| {between - before:+} | {after - between:+} "
                    )
                out.append(shown + f"| {share(after - before, floor)} |")
            out.append("")
        held = len(now.rows) - len(moved) - fresh
        if held:
            out += [
                f"{held} other {'row' if held == 1 else 'rows'} held"
                + (f", {quiet} of them moving only a copy count" if quiet else "")
                + ".",
                "",
            ]

    out += [
        "## How to decide",
        "",
        "- **A move that is Kynos's** -- under the same compiler, or the "
        "*Kynos* column across a change -- is a change on `master` since the "
        "last record. Accept an increase the release means to ship; send back "
        "one nobody can name. A floor increase is paid by every program.",
        "- **Across a compiler change with no split**, a move may be the "
        "compiler's alone; the floor can move by a lot either way.",
        "- A codegen row going negative is a relocation into an upstream "
        "crate, not a saving.",
        "- There is no ceiling. The gate refuses a cost nobody recorded, "
        "never a cost too large.",
        "",
        "## After merging",
        "",
        f"1. Release-plz refreshes #{context['RELEASE_PR']}. Close and reopen "
        "it so its CI runs again.",
        "2. Its `Cost trend` passes. If a merge to `master` moved a cost "
        "meanwhile, it refuses again: run **Accept cost** again against the "
        "new run.",
        "",
        "The full report, with per-function attribution for codegen, is "
        f"[that run's summary]({context['RUN_URL']}). `docs/releasing.md` "
        "has the loop this is step 3 of.",
        "",
    ]
    return "\n".join(out)


def request(repository, branch, head, headline, body, files):
    """The body that commits `files`, `{path: text}`, over `head`."""
    return {
        "query": MUTATION,
        "variables": {
            "input": {
                "branch": {
                    "repositoryNameWithOwner": repository,
                    "branchName": branch,
                },
                "expectedHeadOid": head,
                "message": {"headline": headline, "body": body},
                "fileChanges": {
                    "additions": [
                        {
                            "path": path,
                            "contents": base64.b64encode(text.encode()).decode(),
                        }
                        for path, text in files.items()
                    ]
                },
            }
        },
    }


def main(environment, checkout=ROOT):
    """Prepare the request and description for the run `environment` names."""
    try:
        tables = measured(environment["REPORT"])
    except (Refused, OSError, ValueError) as error:
        print(f"cost:accept: {error}", file=sys.stderr)
        return 1
    cost_dir = checkout / COST.relative_to(ROOT)
    committed, files = {}, {}
    for name, kind in cost.KINDS.items():
        path = cost_dir / kind.baseline_tsv
        committed[name] = cost.read_recorded(path)
        text = rendered(kind, tables[name])
        if not path.is_file() or path.read_text() != text:
            files[f"{COST.relative_to(ROOT).as_posix()}/{kind.baseline_tsv}"] = text
    if not files:
        print("cost:accept: every baseline already holds what the run measured")
        return 0

    version = release_version(environment.get("RELEASE_TITLE"))
    headline = title(version)
    branch = f"chore/cost-accept-{environment['RUN_ID']}"
    context = {**environment, "version": version}
    bridge = None
    if environment.get("BRIDGE"):
        try:
            bridge = measured(environment["BRIDGE"])
        except (Refused, OSError, ValueError) as error:
            print(
                f"cost:accept: not splitting by master's run: {error}", file=sys.stderr
            )
    description = digest(tables, committed, context, bridge)
    temp = Path(environment["RUNNER_TEMP"])
    body = temp / "cost-accept-body.md"
    body.write_text(description)
    sent = temp / "cost-accept-request.json"
    sent.write_text(
        json.dumps(
            request(
                environment["GITHUB_REPOSITORY"],
                branch,
                environment["HEAD"],
                headline,
                f"Measured by {environment['RUN_URL']}.",
                files,
            )
        )
    )
    with open(environment["GITHUB_OUTPUT"], "a") as output:
        print(f"branch={branch}", file=output)
        print(f"title={headline}", file=output)
        print(f"request={sent}", file=output)
        print(f"body={body}", file=output)
    print(description)
    return 0


if __name__ == "__main__":
    sys.exit(main(os.environ))
