# Contributing

Contributions are welcome when a human stands behind them. Kynos has had enough
generated pull requests that nobody read; a change you cannot explain line by
line in review is not ready to open. Using tools to write it is fine, handing
review to them is not.

Vulnerabilities go to a [security advisory](.github/SECURITY.md); usage
questions, design arguments and everything else go to an issue first.
Participation is under the [code of conduct](CODE_OF_CONDUCT.md).

## Setup

Prerequisites: [rustup](https://rustup.rs/) and [mise](https://mise.jdx.dev/).
rustup installs the toolchain `rust-toolchain.toml` names, the latest stable;
mise pins every other tool the gates use.

```bash
mise install
mise run hooks:install   # commit-msg, pre-commit and pre-push hooks
mise run check           # the gates a local change owes
mise run ci              # every check CI runs on master and PRs
```

CI splits them. Every pull request runs the fast ones, `commits:check` and
`msrv:check`, and `commits:gates` over each of its commits (`ci.yml`; its
`Per-commit gates` check is not a required one, so a red run does not stop a
merge). The rest, with `coverage:ci`, `publish:check`, the other platforms and
the cost sweeps, run in `full.yml`: on the release pull request, on master once
merges stop, and on a pull request labelled `ci:full`, which also mutates its
changed lines. `full.yml` repeats `msrv:check`, so the
required `Comprehensive` check, and with it the release, blocks on it. Ask for
the label when a change touches a feature flag, a `#[cfg]` or a
platform-specific path.

`mise tasks` lists the rest. The ones worth knowing by name:

| Task | Run it when |
| --- | --- |
| `mise run check` | before handing off any change |
| `mise run ci` | to answer locally what CI would, on master or a pull request |
| `mise run test` | iterating on behaviour |
| `mise run format` | before every commit; `format:check` is the gate |
| `mise run lint` | Clippy over every feature, warnings denied |
| `mise run features:check` | a feature flag or a `#[cfg]` changed; nothing else catches a broken combination |
| `mise run docs:check` | a public item changed; `missing_docs` is denied |
| `mise run commits:gates` | before pushing a series by hand; the `pre-push` hook runs it over the refs a push names, `-- range OLD NEW` over another range |
| `mise run containment:check` | a dependency or module moved; it enforces where each crate may be named |
| `mise run tooling:check` | a script, `mise.toml` or `.cargo/config.toml` changed; it holds the Python floor and the dev build profile |

## What binds a change

[`docs/`](docs/README.md) is normative: where a document there states a rule,
the change follows it or changes the document in the same pull request, with
the argument. [`AGENTS.md`](AGENTS.md) holds the code and workspace rules.
The README's [anti-patterns](README.md#anti-patterns) are refusals, not gaps;
a pull request implementing one will be closed.

[`docs/testing.md`](docs/testing.md) decides which kind of test a guarantee
owes. Tests are hermetic: nextest runs each in its own process, so never rely on
shared state or ordering, and never mask a flake with a retry.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/), checked by convco
in the `commit-msg` hook and in CI. Merge commits are exempt.

- Atomic: each commit builds, passes the gates, and does one thing. The one
  exception is a bug fix's red-test commit below, which fails by design.
- A breaking change is a `!` commit, and the changelog lists it. That applies
  to rows the README marks `frozen` too, and it ships as a 0.x minor, since
  the version stays 0.x ([`docs/releasing.md`](docs/releasing.md#versioning-stays-0x)).
- Pull requests are usually merged rather than squashed, so the series is what
  lands. Fix up history before review, not after.

The hooks split the gates by cost. `pre-commit` stays fast: formatting, Clippy,
containment and tooling, over the staged files. `pre-push` runs
`mise run commits:gates` over the refs the push names, whichever branch is
checked out, and checks each commit they publish out on its own under
`target/`, running `lint`, `docs:check`, `api:check` and `msrv:check` there,
each only on a commit that changes what it reads; CI's `Per-commit gates` job
runs it over every commit of a pull request and of a master push. hk runs the
other two hooks; `pre-push` is `scripts/commit_gates.py`'s, because hk hands
its steps none of the pushed refs. Raising hk's pin means vendoring that
release's `Config.pkl`, package metadata and licence under `.config/hk` in the
same commit; `mise run references:verify` fails until both agree. A checkout
whose hooks predate `commit_gates.py` has no `pre-push` hook; `mise run check`
starts with `hooks:check`, which warns,
without failing, wherever git would not run it, until `mise run hooks:install`
is rerun. A commit that passes `pre-commit` can still fail it: hk's stash leaves
untracked files in place whenever a tracked file has unstaged changes, so
`pre-commit` may have built a tree the commit does not record. `test` is not
one of the gates, for the red-test commit below.

## Bug fixes are red first

1. A commit adding a test that fails on the bug and asserts the correct
   behaviour. If the offending code cannot be tested, refactor adjacent code to
   expose it first.
2. A commit fixing it, after which that test passes.

Keep that order in the pushed series, so a reviewer can check out the first
commit and watch it fail.

## Features

Code-complete or not at all: no placeholder APIs, no `todo!()`. Prefer additive
changes, gate them behind a feature where one is justified, settle every
ambiguity the issue left open in the pull request, and add a minimal example to
[`crates/kynos/examples/`](crates/kynos/examples/README.md) for a new group of
features.

## Pull requests

The [template](.github/PULL_REQUEST_TEMPLATE.md) asks for what review needs.
