"""Prepares the commit that brings `fuzz/Cargo.lock` to a release's version.

Release-plz updates the root `Cargo.lock` only, and `fuzz/` is a workspace of
its own that records the same crates. `release-plz.yml` runs this from its
checkout of `master` after release-plz has written the release branch. It
resolves the branch's `fuzz/Cargo.lock`, and where that changes the file writes
the body of a `createCommitOnBranch` request, which the next step sends. It
needs no token, and withholds the one the setup step exports for mise from
the `git` and `cargo` it runs. The request names the head it read, so GitHub refuses it
if the branch has moved.

Nothing from the branch is executed. Its tree is unpacked outside the checkout
and Cargo runs from the checkout over its manifests, so Cargo's configuration
and the toolchain are `master`'s, and `cargo update` runs no build script.

Run as `mise run fuzz:lock:release`, with `BRANCH` and `GITHUB_REPOSITORY`, and
`RUNNER_TEMP` and `GITHUB_OUTPUT` as a workflow step has them. It sets the
output `request` to the body's path, and sets none where the file is already
right.
"""

import base64
import io
import json
import os
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

LOCKFILE = "fuzz/Cargo.lock"
# `release-plz.toml` does not override release-plz's default prefix, which
# `full.yml` also recognises a release by.
PREFIX = "release-plz-"
HEADLINE = "chore(fuzz): record the release's versions in fuzz/Cargo.lock"
MUTATION = (
    "mutation($input: CreateCommitOnBranchInput!) "
    "{ createCommitOnBranch(input: $input) { commit { oid } } }"
)


class Refused(Exception):
    """Why no request could be prepared."""


def tokenless():
    """This process's environment without any variable holding a token."""
    return {name: value for name, value in os.environ.items() if "TOKEN" not in name}


def git(checkout, *arguments):
    """What `git` prints, as bytes."""
    return subprocess.run(
        ["git", *arguments],
        cwd=checkout,
        env=tokenless(),
        check=True,
        stdout=subprocess.PIPE,
    ).stdout


def released_head(checkout, branch):
    """The commit at the head of `branch`, which must be release-plz's own.

    Release-plz rebuilds the branch as one commit over the checkout it ran in,
    so any other parent is a stale read or somebody else's commit.
    """
    if not branch.startswith(PREFIX):
        raise Refused(f"`{branch}` is not a {PREFIX} branch")
    git(checkout, "fetch", "--quiet", "--no-tags", "origin", f"refs/heads/{branch}")
    head, *parents = git(
        checkout, "rev-list", "--parents", "--max-count=1", "FETCH_HEAD"
    ).decode().split()
    base = git(checkout, "rev-parse", "HEAD").decode().strip()
    if parents != [base]:
        raise Refused(
            f"`{branch}` is at {head}, which is not one commit over {base}, "
            "the commit release-plz ran at"
        )
    return head


def resolved(checkout, head):
    """`head`'s lockfile as committed, and as Cargo resolves it, both as bytes."""
    with tempfile.TemporaryDirectory() as directory:
        with tarfile.open(
            fileobj=io.BytesIO(git(checkout, "archive", "--format=tar", head))
        ) as tree:
            tree.extractall(directory, filter="data")
        lockfile = Path(directory) / LOCKFILE
        if lockfile.is_symlink():
            raise Refused(f"{LOCKFILE} is a symbolic link at {head}")
        committed = lockfile.read_bytes()
        # As `fuzz:lock`, and from `checkout`: Cargo reads its configuration,
        # and rustup its toolchain, from the working directory.
        subprocess.run(
            [
                "cargo",
                "update",
                "--workspace",
                "--manifest-path",
                str(Path(directory) / "fuzz/Cargo.toml"),
            ],
            cwd=checkout,
            env=tokenless(),
            check=True,
        )
        return committed, lockfile.read_bytes()


def request(repository, branch, head, lockfile):
    """The body that commits `lockfile`, and no other file, over `head`."""
    return {
        "query": MUTATION,
        "variables": {
            "input": {
                "branch": {
                    "repositoryNameWithOwner": repository,
                    "branchName": branch,
                },
                "expectedHeadOid": head,
                "message": {"headline": HEADLINE},
                "fileChanges": {
                    "additions": [
                        {
                            "path": LOCKFILE,
                            "contents": base64.b64encode(lockfile).decode(),
                        }
                    ]
                },
            }
        },
    }


def main(environment, checkout=ROOT):
    """Prepare the request for the branch `environment` names."""
    branch = environment["BRANCH"]
    try:
        head = released_head(checkout, branch)
        committed, updated = resolved(checkout, head)
    except (Refused, OSError, subprocess.CalledProcessError) as error:
        print(f"fuzz:lock:release: {error}", file=sys.stderr)
        return 1
    if updated == committed:
        print(f"fuzz:lock:release: {LOCKFILE} is already right at {head}")
        return 0
    body = Path(environment["RUNNER_TEMP"]) / "fuzz-lock-request.json"
    body.write_text(
        json.dumps(request(environment["GITHUB_REPOSITORY"], branch, head, updated))
    )
    with open(environment["GITHUB_OUTPUT"], "a") as output:
        print(f"request={body}", file=output)
    print(f"fuzz:lock:release: {LOCKFILE} is stale at {head}")
    return 0


if __name__ == "__main__":
    sys.exit(main(os.environ))
