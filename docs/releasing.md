# Releasing

Release-plz does the release. This records the parts it cannot: the loop a human
drives, and the Trusted Publishing config that lives on crates.io rather than in
this repository.

Its binary is pinned in `mise.toml`'s `[tools]` and locked by digest in
`mise.lock`, rather than taken through `release-plz/action`, which downloads
cargo-binstall unchecked. `release-plz.yml` runs it through the `release:publish`
and `release:pr` tasks. Dependabot does not reach the pin, so moving it is a
human's edit.

This is a runbook, plus the [versioning policy](#versioning-stays-0x) it
releases under. Nothing else here is normative for implementation work.

## The loop

1. **Commits land on `master`.** `release-plz-pr` recomputes the release pull
   request from the Conventional Commits since the last tag: the version bump in
   `[workspace.package]`, and a changelog entry per crate.
2. **Ask that pull request for its CI.** It arrives with no checks. GitHub does
   not let a pull request opened with `secrets.GITHUB_TOKEN` start workflow runs
   unattended, so a human has to either approve the held runs or close and
   reopen the pull request, which re-attributes the event to a person. Do this
   before reading the changelog, not after: this is the one merge here that
   publishes to crates.io, and it is the one whose CI does not start itself.
   That CI is the whole of `full.yml`, which an ordinary pull request skips:
   the release is where the other platforms, the feature matrix, coverage, the
   MSRV, packaging and the API's compatibility at every feature are held,
   behind its `Comprehensive` check.

   Its `Dependency currency` job warns of every crate the published packages
   depend on, transitive ones included, that is not on its latest release, and
   its job summary sorts them by what clearing each takes. A compatible
   release the lockfile does not hold is a `cargo update` on a branch from
   `master`, which refreshes this pull request as step 3's re-record does. A
   release that needs a newer Rust or a raised requirement is a
   [dependency bump](#dependency-bumps) to schedule, not a reason to hold the
   release, and so is a compatible one a requirement in the graph holds back.
   Only a run with no verdict fails it.
3. **Record what the release costs.** `Cost trend` fails on the release pull
   request unless the baselines under `crates/kynos/cost/` are exactly what
   this release measures, including the floor every feature's delta is taken
   over. To clear it, once that run has finished:

   1. Run **Accept cost** from the Actions tab (`cost-accept.yml`), on
      `master`, with no input. It takes the release pull request's newest
      `Comprehensive` run, and opens a pull request recording the three
      `cost-*.tsv` tables that run measured.
   2. Close and reopen that pull request so its CI runs, for the reason step 2
      gives.
   3. Read its description, which is the whole review: why the gate refused,
      every number that moved and against what, and what merging decides.
      Merge it to accept the cost; close it to send the cost back, which makes
      an increase nobody meant a fix on `master`.
   4. Merging refreshes the release pull request, whose CI then has to be
      asked for again.

   A release that moved nothing passes as it is. The job summary of
   `Cost trend` is the full report behind that digest, with per-function
   attribution for codegen; it is for when the digest raises a question, not
   for every release.

   Reading the numbers: each table is a fixture built once per feature. A
   feature's row is what enabling it adds over the floor row (`openapi31`, or
   `(no codec)` for codecs), and the floor is what every program pays. A
   change of compiler (rustc, or the runner's C compiler) moves every number
   with no change in Kynos, so across one the digest splits each move by
   `master`'s last run on the old compiler: *Kynos* is what merged under the
   old compiler, *compiler + later* the rest. Without such a run, whose
   artifact may have expired, it says no split was possible. Under one
   compiler, a move is a change on `master` since the last record.

   The run's numbers are the ones to record because they were measured on the
   release's own merge, after the version bump; recording them locally with
   `mise run cost:record` on a branch from `master` is the same by hand, but
   only on the runner, since a different compiler records different numbers.
   A merge to `master` that moves a cost before the re-record lands refuses
   the release again, and so does a runner image that changes rustc or the
   system C compiler: run **Accept cost** again against the new run. It
   refuses a run that is not on the release pull request's current head.

   This is what makes a tag's baselines that release's own numbers, which is
   how the next release is compared against it without rebuilding it. The gate
   sets no ceiling: it refuses a cost nobody recorded, not a cost too large.
4. **The fuzz lockfile follows by itself.** Release-plz updates the root
   `Cargo.lock` and not `fuzz/Cargo.lock`, a separate workspace's, which records
   the three crates' versions too. The `Release PR` job commits that file to the
   release branch after each refresh, as `github-actions[bot]`: release-plz
   rewrites a branch only bots have added commits to, and closes one a person
   has, opening another. Where the job cannot commit it, the job fails, the pull
   request stays as release-plz left it, and `Fuzz corpus replay` refuses it.
   Re-run the job, which rebuilds the branch. If it fails again, push what
   `mise run fuzz:lock` writes to the branch as the last step before merging,
   since a later push to `master` discards it with the pull request.

   A check belongs to one commit, and neither release-plz's refresh nor this
   commit starts any, so each leaves the pull request without the checks the
   ruleset requires until a human asks again, as in step 2. A stale head is
   therefore held twice: it has no checks, and asking for them fails
   `Comprehensive`. Only an administrator's bypass merges it. The next release
   pull request then brings the file up to date, and until then `fuzz:check`
   fails on `master`.
5. **Merging it publishes.** `release-plz-release` publishes `kynos-openapi`,
   then `kynos-macros`, then `kynos` — an order release-plz derives from the
   dependency graph, waiting for each to appear in the index before starting the
   next — then tags all three and cuts one GitHub release, `Kynos vX.Y.Z`.

`release_always = false`, so a push that is not a release-PR merge releases
nothing. Release-plz recognises the merge by the `release-plz-` branch prefix, so
a hand-made pull request meant to trigger a release has to use that prefix.

All three crates always carry the same version. They inherit
`version.workspace`, and release-plz gives every inheriting member the highest
next version it computed for any of them. `kynos` re-exports the other two, so a
`kynos` pinning an older `kynos-openapi` would re-export a document model it does
not ship.

Publishing happens before tagging. A failed publish therefore leaves no tag
behind, and the run is safe to retry once the cause is fixed.

## Versioning stays 0.x

Kynos stays on `0.x` permanently, however settled its API becomes: there is no
1.0 to wait for. Under Cargo's semver a `0.x` minor is the breaking release and
a patch is the compatible one, so a breaking change is declared by a minor bump,
now and later.

The reason is security. A severe vulnerability can need a public API change to
fix properly, and under a guaranteed 1.x surface that fix would be a major
version. At `0.x` it ships as the next minor, which is also the only supported
release ([`SECURITY.md`](../.github/SECURITY.md)), so nobody is left choosing
between a known hole and a migration.

Stability therefore shows in the release history rather than the version
number: a run of patch and minor releases whose public API change is
negligible. The README's [stability grades](../README.md#how-settled-each-part-is)
say where change is still expected. A `frozen` row is settled: it is not
reshaped for convenience, and when it must break, as a security fix may make
it, the break is a `!` commit the changelog lists.

## Before handing off

Any change touching a manifest, a feature or a shipped file:

```bash
mise run publish:check
```

It packages every published crate and rebuilds each from its own tarball, which
is what `cargo publish` will do. CI runs the same task in `full.yml`'s
`Package` job, on the release pull request and on master once merges stop.

## What the pipeline does not check

- **cargo-semver-checks compares default features only**, and treats any failure
  it cannot parse as "compatible". The verdict in the release pull request body
  is evidence for a reviewer, not a gate. [`nfr.md`](nfr.md) records it as
  `partial` for this reason. `full.yml`'s `API compatibility` job is the gate:
  `mise run semver:check` at `--all-features`, which fails the release pull
  request on a break its version does not declare. Clearing it means a `!`
  commit on `master`, so release-plz bumps the minor, or removing the break.
- **The changelog skips `refactor`, `test`, `style`, `build`, `ci` and `chore`.**
  A breaking commit of any of those types is still listed: the `!` parser in
  `release-plz.toml` matches it before any skip rule does, and it has to, because
  breaking changes in this history are routinely `refactor!:`.
- **Nothing holds [`migrating.md`](migrating.md) to the changelog.** Before
  merging the release pull request, read each `feat` entry it lists: either it
  has a row in the guide's section for this release, or no downstream code it
  makes unnecessary still compiles. A feature filed without a **Replaces**
  field is the one that slips.

## Dependency bumps

An incompatible bump of a [public API
dependency](architecture.md#what-an-upstream-fix-may-change) is a breaking
release: its commit is a `!` commit, whatever its type. Any other incompatible
bump is `chore(deps)` and stays under the paths its row of [the
graph](architecture.md#the-graph) names. The Impact options of the
[dependency issue template](../.github/ISSUE_TEMPLATE/dependency.yml) are these
tiers: "breaking but contained under the path the table gives it" is an
auxiliary or core crate, and "breaking and it reaches Kynos's public API" is a
public API one.

Dependabot never raises a requirement, so a new major arrives through the
nightly `outdated.yml` report instead: its job summary lists every direct
dependency with a newer incompatible version. Each line is one of the bumps
above for someone to schedule; the report files nothing itself.

Neither reaches a transitive crate, or a compatible release Dependabot has not
locked yet. The release pull request's `Dependency currency` job does: it is
the last look at what the release ships against, step 2 of [the
loop](#the-loop).

## Trusted Publishing

Release-plz authenticates to crates.io with a short-lived registry token it
mints through Trusted Publishing, so no registry credential is stored in this
repository. The config lives on crates.io rather than here, one entry per crate
— `kynos`, `kynos-macros` and `kynos-openapi` — under **Settings → Trusted
Publishing → Add**, platform GitHub:

| Field | Value |
| --- | --- |
| Repository owner | `getkono` |
| Repository name | `kynos` |
| Workflow filename | `release-plz.yml` |
| Environment | *(leave empty)* |

A missing or misconfigured entry fails in one of two ways, depending on whether
any crate still matches:

- **No crate matches.** Release-plz logs `Failed to use trusted publishing: …
  Proceeding without it.` and `cargo publish` fails with `no token found`.
- **Some crate matches.** The exchange succeeds — the log says `Retrieved trusted
  publishing token … successfully` — but crates.io scopes that token to the
  crates whose entry matched, so `cargo publish` fails with `` 403 Forbidden: The
  provided access token is not valid for crate `<name>` ``. The entry for the
  named crate is the one to fix; v0.2.0 failed this way on `kynos-openapi`.

Publishing precedes tagging, so either run leaves no tag behind. Retry by
re-running the failed `Release` job of the release-PR merge's run, not by
pushing: a later push is not a release-PR merge and releases nothing. Crates the
failed run already published are skipped, since release-plz checks the registry
first.

A fourth crate would need this done again before its first release, and cannot
have it done in advance: crates.io does not accept a *new* crate through Trusted
Publishing, so a name that does not exist on the registry yet has to be published
once from a workstation. That is a crates.io limitation, not a release-plz one;
the three crates here were published that way for 0.1.0. Do not wire a registry
token into CI for the occasion — see below. Instead:

1. **Merge the release pull request first**, so the changelogs are on `master`
   and ship inside the tarballs, and so the already-published crates the new one
   depends on are on the index for it to resolve against. The `Release` job that
   merge triggers fails at `cargo publish`; that is expected, and publishing
   precedes tagging, so it leaves nothing to undo.
2. From a clean checkout of that merge commit, with a crates.io token scoped to
   `publish-new` and `publish-update`:

   ```bash
   CARGO_REGISTRY_TOKEN=… cargo publish --workspace --all-features
   ```

   `--workspace` handles the ordering and the intra-workspace dependencies, for
   the same reason `mise run publish:check` uses it. It is not atomic: if the
   server rejects one crate, the ones already accepted stay published.
3. Revoke the token, and add the new crate's Trusted Publishing entry.
4. Push the tags by hand — release-plz filters out already-published packages
   before tagging, so it creates none of them:

   ```bash
   git tag kynos-vX.Y.Z && git push origin kynos-vX.Y.Z   # and one per crate
   ```

   The tags are not cosmetic. Each changelog is generated from the commits since
   the previous tag, so a missing one replays the entire history into the next
   release's notes.
5. Cut the release page, which release-plz also skipped:

   ```bash
   gh release create kynos-vX.Y.Z --title 'Kynos vX.Y.Z' \
     --notes-file <(sed -n '/^## \[X.Y.Z\]/,/^## \[/p' crates/kynos/CHANGELOG.md)
   ```

   Then append the migration-guide line `git_release_body` in
   `release-plz.toml` adds to every other release page.

`release-plz.yml` reads no `CARGO_REGISTRY_TOKEN` and must not be given one.
Release-plz skips the OIDC exchange whenever a registry token is present in the
environment, so a secret wired in for an occasion like the one above — or left
empty, or forgotten afterwards — could silently disable trusted publishing for
every release after it.

No other secret is part of this pipeline either. `release-plz.yml` authenticates
with `secrets.GITHUB_TOKEN`, which every run already has, so there is no App to
create, no key to rotate and no repository secret this pipeline reads. What that
costs is step 2 of [the loop](#the-loop), where a human asks the release pull
request for its CI. Closing *that* gap later means a GitHub App or a fine-grained
personal access token in place of `secrets.GITHUB_TOKEN` in both jobs.
Repository-wide Actions permission to create pull requests does not close it:
that setting grants the right to open the pull request, not the ability of the
pull request to trigger runs — release PR #17 sat with zero checks while the
setting was on.
