"""Tests for what `release_fuzz_lock.py` asks GitHub to commit, and when it must
ask for nothing.

Over throwaway repositories with a real `git` and a real `cargo`, offline: the
workspaces depend on each other by path alone, so resolving one reads no
registry and compiles nothing. Sending the request is the workflow's, and is
not covered here.

Run as `mise run tooling:test`, or directly.
"""

import base64
import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import release_fuzz_lock as lock  # noqa: E402  (the path insert must come first)

BRANCH = "release-plz-2026-01-01T00-00-00Z"

# No ambient git configuration or repository, as in `commits_test.py`, and no
# network.
ENVIRONMENT = {
    **{name: value for name, value in os.environ.items() if not name.startswith("GIT_")},
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_SYSTEM": os.devnull,
    "GIT_AUTHOR_NAME": "Release Lock Tests",
    "GIT_AUTHOR_EMAIL": "release-lock-tests@invalid",
    "GIT_COMMITTER_NAME": "Release Lock Tests",
    "GIT_COMMITTER_EMAIL": "release-lock-tests@invalid",
    "CARGO_NET_OFFLINE": "true",
}


def write(root, path, text):
    (root / path).parent.mkdir(parents=True, exist_ok=True)
    (root / path).write_text(text)


class ReleaseBranch(unittest.TestCase):
    """A `master` checkout whose `origin` holds a release branch over it."""

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.temp = Path(directory.name)
        patched = mock.patch.dict(os.environ, ENVIRONMENT, clear=True)
        patched.start()
        self.addCleanup(patched.stop)

        self.master = self.temp / "master"
        self.master.mkdir()
        self.git("init", "--quiet", "--initial-branch=master")
        write(self.master, "crates/kynos/src/lib.rs", "")
        write(self.master, "fuzz/src/lib.rs", "")
        write(
            self.master,
            "crates/kynos/Cargo.toml",
            '[package]\nname = "kynos"\nversion.workspace = true\n'
            'edition.workspace = true\n',
        )
        write(
            self.master,
            "fuzz/Cargo.toml",
            '[package]\nname = "kynos-fuzz"\nversion = "0.0.0"\nedition = "2024"\n'
            '[workspace]\n[dependencies]\nkynos = { path = "../crates/kynos" }\n',
        )
        self.version("0.6.2")
        self.relock()
        self.commit("feat: base")
        self.git("init", "--quiet", "--bare", str(self.temp / "origin"))
        self.git("remote", "add", "origin", str(self.temp / "origin"))

    def git(self, *arguments):
        return subprocess.run(
            ["git", *arguments],
            cwd=self.master,
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()

    def version(self, version):
        write(
            self.master,
            "Cargo.toml",
            '[workspace]\nresolver = "3"\nmembers = ["crates/kynos"]\n'
            'exclude = ["fuzz"]\n'
            f'[workspace.package]\nversion = "{version}"\nedition = "2024"\n',
        )

    def relock(self):
        subprocess.run(
            ["cargo", "update", "--workspace", "--manifest-path", "fuzz/Cargo.toml"],
            cwd=self.master,
            check=True,
            capture_output=True,
        )

    def commit(self, message):
        self.git("add", "--all")
        self.git("commit", "--quiet", "--message", message)
        return self.git("rev-parse", "HEAD")

    def publish(self, branch=BRANCH):
        """Push what is checked out as `branch`, and return to `master`."""
        head = self.git("rev-parse", "HEAD")
        self.git("push", "--quiet", "origin", f"HEAD:refs/heads/{branch}")
        self.git("switch", "--quiet", "master")
        return head

    def release(self, *, relock=False):
        """What release-plz writes: one commit over `master` raising the version."""
        self.git("switch", "--quiet", "--detach", "master")
        self.version("0.7.0")
        if relock:
            self.relock()
        self.commit("chore: release v0.7.0")

    def run_main(self, branch=BRANCH):
        """`main`'s status, the request it left, and what it said."""
        output = self.temp / "output"
        output.touch()
        said = io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            status = lock.main(
                {
                    "BRANCH": branch,
                    "GITHUB_REPOSITORY": "getkono/kynos",
                    "RUNNER_TEMP": str(self.temp),
                    "GITHUB_OUTPUT": str(output),
                },
                self.master,
            )
        named = output.read_text()
        request = None
        if named:
            request = json.loads(Path(named.strip().removeprefix("request=")).read_text())
        self.assertEqual(self.git("status", "--porcelain"), "")
        return status, request, said.getvalue()

    def test_a_stale_lockfile_is_the_only_file_committed(self):
        self.release()
        head = self.publish()
        status, request, _ = self.run_main()
        self.assertEqual(status, 0)
        asked = request["variables"]["input"]
        self.assertEqual(
            asked["branch"],
            {"repositoryNameWithOwner": "getkono/kynos", "branchName": BRANCH},
        )
        self.assertEqual(asked["expectedHeadOid"], head)
        self.assertEqual(list(asked["fileChanges"]), ["additions"])
        [addition] = asked["fileChanges"]["additions"]
        self.assertEqual(addition["path"], "fuzz/Cargo.lock")
        stale = self.git("show", f"{head}:fuzz/Cargo.lock") + "\n"
        self.assertEqual(
            base64.b64decode(addition["contents"]).decode(),
            stale.replace('version = "0.6.2"', 'version = "0.7.0"'),
        )

    def test_a_lockfile_already_right_asks_for_nothing(self):
        self.release(relock=True)
        self.publish()
        status, request, _ = self.run_main()
        self.assertEqual((status, request), (0, None))

    def test_a_branch_that_is_not_a_release_is_refused(self):
        self.release()
        self.publish("topic")
        status, request, said = self.run_main("topic")
        self.assertEqual((status, request), (1, None))
        self.assertIn("is not a release-plz- branch", said)

    def test_a_branch_over_another_commit_is_refused(self):
        self.release()
        self.publish()
        write(self.master, "later", "")
        self.commit("feat: later")
        status, request, said = self.run_main()
        self.assertEqual((status, request), (1, None))
        self.assertIn("which is not one commit over", said)

    def test_a_commit_over_release_plzs_is_refused(self):
        self.release()
        write(self.master, "extra", "")
        self.commit("chore: extra")
        self.publish()
        status, request, said = self.run_main()
        self.assertEqual((status, request), (1, None))
        self.assertIn("which is not one commit over", said)

    def test_a_branch_that_is_gone_is_refused(self):
        status, request, _ = self.run_main()
        self.assertEqual((status, request), (1, None))

    def test_a_lockfile_cargo_cannot_resolve_is_refused(self):
        self.release()
        write(self.master, "fuzz/Cargo.lock", "not a lockfile")
        self.git("add", "--all")
        self.git("commit", "--quiet", "--amend", "--no-edit")
        self.publish()
        status, request, _ = self.run_main()
        self.assertEqual((status, request), (1, None))

    def test_a_symbolic_link_is_refused(self):
        self.release()
        (self.master / "fuzz/Cargo.lock").unlink()
        (self.master / "fuzz/Cargo.lock").symlink_to("../Cargo.toml")
        self.git("add", "--all")
        self.git("commit", "--quiet", "--amend", "--no-edit")
        self.publish()
        status, request, said = self.run_main()
        self.assertEqual((status, request), (1, None))
        self.assertIn("is a symbolic link", said)

    def test_no_token_reaches_a_command(self):
        self.release()
        self.publish()
        ran = []
        run = subprocess.run

        def recorded(command, **options):
            ran.append((command[0], options["env"]))
            return run(command, **options)

        with (
            mock.patch.dict(os.environ, {"MISE_GITHUB_TOKEN": "secret"}),
            mock.patch.object(lock.subprocess, "run", recorded),
        ):
            lock.main(
                {
                    "BRANCH": BRANCH,
                    "GITHUB_REPOSITORY": "getkono/kynos",
                    "RUNNER_TEMP": str(self.temp),
                    "GITHUB_OUTPUT": str(self.temp / "output"),
                },
                self.master,
            )
        self.assertEqual({command for command, _ in ran}, {"git", "cargo"})
        for _, environment in ran:
            self.assertNotIn("secret", environment.values())

    def test_the_branchs_cargo_configuration_and_toolchain_are_not_read(self):
        # Each would fail the resolution if it were.
        self.release()
        write(self.master, ".cargo/config.toml", '[build]\nrustc = "/nonexistent"\n')
        write(self.master, "fuzz/.cargo/config.toml", "not TOML")
        write(self.master, "rust-toolchain.toml", '[toolchain]\nchannel = "no-such"\n')
        self.git("add", "--all")
        self.git("commit", "--quiet", "--amend", "--no-edit")
        self.publish()
        status, request, _ = self.run_main()
        self.assertEqual(status, 0)
        self.assertIsNotNone(request)


if __name__ == "__main__":
    unittest.main()
