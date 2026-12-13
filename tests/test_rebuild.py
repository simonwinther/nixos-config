"""Exercise rebuild safety with disposable Git repos and mocked Nix commands."""
import fcntl
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import time
import unittest


SCRIPT = Path(os.environ.get(
    "REBUILD_SCRIPT",
    Path(__file__).resolve().parents[1] / "scripts/nixos-rebuild-desktop.sh",
))


class RebuildTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="rebuild-test-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.repo = self.root / "checkout with spaces"
        self.tools = self.root / "tools"
        self.runtime = self.root / "runtime"
        self.state = self.root / "state"
        self.home = self.root / "home"
        for folder in (self.tools, self.runtime, self.home):
            folder.mkdir()
        self.env = os.environ | {
            "HOME": str(self.home),
            "XDG_STATE_HOME": str(self.state),
            "XDG_RUNTIME_DIR": str(self.runtime),
            "PATH": str(self.tools) + os.pathsep + os.environ["PATH"],
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_ALLOW_PROTOCOL": "file",
            "GIT_TERMINAL_PROMPT": "0",
            "repo": str(self.repo),
            "target": "desktop",
            "activation_action": "switch",
            "FAKE_COMMANDS": str(self.root / "commands.jsonl"),
            "FAKE_CLOSURE": str(self.root / "closure"),
        }
        self.init_repo(self.repo)
        (self.repo / "flake.nix").write_text("{}\n")
        (self.repo / "flake.lock").write_text("{}\n")
        self.commit(self.repo)
        self.origin = self.root / "submodule-origin"
        self.init_repo(self.origin)
        (self.origin / "config").write_text("first\n")
        self.commit(self.origin)
        self.pinned = self.git(self.origin, "rev-parse", "HEAD")
        self.git(self.repo, "submodule", "add", "--quiet", str(self.origin), "dotfiles")
        self.commit(self.repo)
        self.submodule = self.repo / "dotfiles"
        (self.origin / "config").write_text("second\n")
        self.commit(self.origin)
        self.newer = self.git(self.origin, "rev-parse", "HEAD")
        self.git(self.submodule, "fetch", "--quiet")

        # Neither stub executes a closure or contacts the Nix daemon.
        stub = f"#!{sys.executable}\n" + '''import json, os, pathlib, subprocess, sys
name = pathlib.Path(sys.argv[0]).name
args = sys.argv[1:]
with open(os.environ["FAKE_COMMANDS"], "a") as log:
    log.write(json.dumps([name, *args]) + "\\n")
print(name + " fixture output", flush=True)
if name == "nix":
    if os.environ.get("FAKE_BUILD_EXIT"):
        sys.exit(int(os.environ["FAKE_BUILD_EXIT"]))
    closure = pathlib.Path(os.environ["FAKE_CLOSURE"])
    closure.mkdir(exist_ok=True)
    result = pathlib.Path(args[args.index("--out-link") + 1])
    result.unlink(missing_ok=True)
    result.symlink_to(closure)
    if os.environ.get("FAKE_SOURCE_CHANGE"):
        repo = pathlib.Path(os.environ["repo"])
        (repo / "flake.lock").write_text("changed during build\\n")
        if os.environ["FAKE_SOURCE_CHANGE"] == "commit":
            subprocess.run(["git", "-C", str(repo), "-c", "user.name=Fixture",
                "-c", "user.email=fixture@example.invalid", "commit", "-qam", "concurrent change"], check=True)
else:
    sys.exit(int(os.environ.get("FAKE_ACTIVATE_EXIT", "0")))
'''
        for name in ("nix", "nixos-rebuild"):
            path = self.tools / name
            path.write_text(stub)
            path.chmod(0o755)

    def git(self, repo, *args):
        return subprocess.run(
            ["git", "-C", str(repo), "-c", "user.name=Fixture",
             "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false",
             *args], env=self.env, check=True, text=True, capture_output=True,
        ).stdout.strip()

    def init_repo(self, repo):
        repo.mkdir()
        self.git(repo, "init", "--quiet")

    def commit(self, repo):
        self.git(repo, "add", "--all")
        self.git(repo, "commit", "--quiet", "-m", "fixture")

    def run_helper(self, *args, ok=True, **env):
        result = subprocess.run(
            ["bash", str(SCRIPT), *args], env=self.env | env,
            text=True, capture_output=True, stdin=subprocess.DEVNULL, timeout=30,
        )
        if ok:
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        else:
            self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
        return result

    def commands(self):
        path = Path(self.env["FAKE_COMMANDS"])
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def log(self):
        pointer = self.state / "nixos-rebuild/last-log"
        return Path(pointer.read_text().strip()).read_text()

    def test_update_pulls_pinned_sources_and_switches(self):
        self.git(self.repo, "branch", "-M", "main")
        upstream = self.root / "upstream"
        self.git(self.repo, "clone", "--quiet", str(self.repo), str(upstream))
        self.git(self.repo, "remote", "add", "origin", str(upstream))
        self.git(upstream, "update-index", "--cacheinfo", f"160000,{self.newer},dotfiles")
        self.git(upstream, "commit", "-qm", "update dotfiles pin")
        self.run_helper("update")
        self.assertEqual(self.git(self.repo, "rev-parse", "HEAD"), self.git(upstream, "rev-parse", "HEAD"))
        self.assertEqual(self.git(self.submodule, "rev-parse", "HEAD"), self.newer)
        self.assertEqual([cmd[:2] for cmd in self.commands()], [["nix", "build"], ["nixos-rebuild", "switch"]])

    def test_update_stops_before_switch_on_build_failure(self):
        self.git(self.repo, "branch", "-M", "main")
        self.git(self.repo, "remote", "add", "origin", str(self.repo))
        self.run_helper("update", ok=False, FAKE_BUILD_EXIT="1")
        self.assertEqual([cmd[0] for cmd in self.commands()], ["nix"])

    def test_update_refuses_unpublished_local_commits(self):
        self.git(self.repo, "branch", "-M", "main")
        upstream = self.root / "upstream"
        self.git(self.repo, "clone", "--quiet", str(self.repo), str(upstream))
        self.git(self.repo, "remote", "add", "origin", str(upstream))
        (self.repo / "flake.lock").write_text("local only\n")
        self.commit(self.repo)
        local = self.git(self.repo, "rev-parse", "HEAD")
        result = self.run_helper("update", ok=False)
        self.assertIn("Local main has unpublished commits", result.stdout + result.stderr)
        self.assertEqual(self.git(self.repo, "rev-parse", "HEAD"), local)
        self.assertEqual(self.commands(), [])

    def test_update_requires_main_and_an_installed_host(self):
        self.git(self.repo, "branch", "-M", "feature")
        self.git(self.repo, "remote", "add", "origin", str(self.repo))
        result = self.run_helper("update", ok=False)
        self.assertIn("Update requires an installed host and a checkout on main", result.stdout)
        self.git(self.repo, "branch", "-M", "main")
        result = self.run_helper("update", ok=False, target="desktop-live", activation_action="test")
        self.assertIn("Update requires an installed host and a checkout on main", result.stdout)
        self.assertEqual(self.commands(), [])

    def test_default_build_only_reports_revisions_and_locks_inputs(self):
        head = self.git(self.repo, "rev-parse", "HEAD")
        self.run_helper()
        commands = self.commands()
        self.assertEqual(len(commands), 1)
        self.assertEqual(commands[0][:3], [
            "nix", "build", f"{self.repo}#nixosConfigurations.desktop.config.system.build.toplevel",
        ])
        self.assertIn("--no-update-lock-file", commands[0])
        self.assertIn("--no-write-lock-file", commands[0])
        self.assertNotIn("--sudo", commands[0])
        self.assertIn(head, self.log())
        self.assertIn(self.pinned, self.log())
        self.assertIn("Lock SHA256:", self.log())
        self.assertNotIn("applied", self.log())
        self.assertEqual(self.git(self.repo, "status", "--porcelain"), "")
        self.assertEqual((self.state / "nixos-rebuild/last-exit-code").read_text(), "0\n")
        self.assertEqual(Path((self.state / "nixos-rebuild/last-log").read_text().strip()).stat().st_mode & 0o777, 0o600)

    def test_dirty_parent_blocks_all_actions_and_is_logged(self):
        for kind in ("tracked", "staged", "untracked"):
            for action in ("sync", "build", "activate", "update"):
                with self.subTest(kind=kind, action=action):
                    path = self.repo / ("new-file" if kind == "untracked" else "flake.nix")
                    path.write_text("local edit\n")
                    if kind == "staged":
                        self.git(self.repo, "add", str(path))
                    result = self.run_helper(action, ok=False)
                    self.assertIn("Dirty repository", result.stdout)
                    self.assertIn("local edit", path.read_text())
                    self.assertIn("Dirty repository", self.log())
                    self.git(self.repo, "reset", "--quiet", "HEAD", "--", str(path))
                    if kind == "untracked":
                        path.unlink()
                    else:
                        self.git(self.repo, "checkout", "--", str(path))
        self.assertEqual(self.commands(), [])

    def test_dirty_submodule_blocks_all_actions_even_if_git_ignores_it(self):
        self.git(self.repo, "config", "submodule.dotfiles.ignore", "all")
        for kind in ("tracked", "staged", "untracked"):
            for action in ("sync", "build", "activate", "update"):
                with self.subTest(kind=kind, action=action):
                    path = self.submodule / ("new-file" if kind == "untracked" else "config")
                    path.write_text("submodule edit\n")
                    if kind == "staged":
                        self.git(self.submodule, "add", str(path))
                    result = self.run_helper(action, ok=False)
                    self.assertIn("Dirty submodule dotfiles", result.stdout)
                    self.assertIn("submodule edit", path.read_text())
                    self.git(self.submodule, "reset", "--quiet", "HEAD", "--", str(path))
                    if kind == "untracked":
                        path.unlink()
                    else:
                        self.git(self.submodule, "checkout", "--", str(path))
        self.assertEqual(self.commands(), [])

    def test_staged_submodule_pointer_is_never_synchronized(self):
        self.git(self.submodule, "checkout", "--quiet", self.newer)
        self.git(self.repo, "add", "dotfiles")
        result = self.run_helper("sync", ok=False)
        self.assertIn("Staged changes", result.stdout)
        self.assertEqual(self.git(self.submodule, "rev-parse", "HEAD"), self.newer)
        self.assertEqual(self.commands(), [])

    def test_build_refuses_clean_revision_mismatch_and_sync_restores_pin(self):
        self.git(self.submodule, "checkout", "--quiet", self.newer)
        result = self.run_helper("build", ok=False)
        self.assertIn("sync separately", result.stdout)
        self.assertEqual(self.git(self.submodule, "rev-parse", "HEAD"), self.newer)
        self.assertEqual(self.commands(), [])
        self.git(self.repo, "config", "submodule.dotfiles.update", "rebase")
        self.run_helper("sync")
        self.assertEqual(self.git(self.submodule, "rev-parse", "HEAD"), self.pinned)
        self.assertIn(self.newer, self.log())
        self.assertIn(self.pinned, self.log())
        self.assertEqual(self.commands(), [])

    def test_missing_submodule_requires_explicit_sync(self):
        self.git(self.repo, "submodule", "deinit", "--quiet", "dotfiles")
        self.run_helper("build", ok=False)
        self.assertFalse((self.submodule / "config").exists())
        self.assertEqual(self.commands(), [])
        self.run_helper("sync")
        self.assertEqual(self.git(self.submodule, "rev-parse", "HEAD"), self.pinned)
        self.assertEqual(self.commands(), [])

    def add_nested_submodule(self):
        self.git(self.submodule, "submodule", "add", "--quiet", str(self.origin), "nested")
        self.commit(self.submodule)
        self.commit(self.repo)
        return self.submodule / "nested"

    def test_nested_submodule_dirt_is_refused(self):
        nested = self.add_nested_submodule()
        (nested / "untracked").write_text("preserve me\n")
        self.git(self.submodule, "config", "submodule.nested.ignore", "all")
        self.run_helper("sync", ok=False)
        self.assertEqual((nested / "untracked").read_text(), "preserve me\n")
        self.assertIn("dotfiles/nested", self.log())
        self.assertEqual(self.commands(), [])

    def test_staged_nested_pointer_is_refused(self):
        nested = self.add_nested_submodule()
        self.git(nested, "checkout", "--quiet", self.pinned)
        self.git(self.submodule, "add", "nested")
        self.run_helper("sync", ok=False)
        self.assertIn("Staged changes in submodule", self.log())
        self.assertEqual(self.git(nested, "rev-parse", "HEAD"), self.pinned)

    def test_activation_uses_recorded_closure_without_building(self):
        self.run_helper("build")
        self.run_helper("activate")
        self.assertEqual(self.commands()[1], [
            "nixos-rebuild", "switch", "--store-path", self.env["FAKE_CLOSURE"], "--sudo", "--no-reexec",
        ])
        self.assertEqual(len(self.commands()), 2)

    def test_live_activation_is_separate_and_uses_test(self):
        env = {"target": "desktop-live", "activation_action": "test"}
        self.run_helper("build", **env)
        self.assertEqual(len(self.commands()), 1)
        self.run_helper("activate", **env)
        self.assertEqual(self.commands()[1][1], "test")
        self.assertIn("Live session only", self.log())

    def test_activation_requires_a_successful_build(self):
        self.run_helper("activate", ok=False)
        self.assertEqual(self.commands(), [])

    def test_changed_revision_refuses_activation(self):
        self.run_helper("build")
        (self.repo / "flake.lock").write_text('{"new": true}\n')
        self.commit(self.repo)
        result = self.run_helper("activate", ok=False)
        self.assertIn("differ from the recorded build", result.stdout)
        self.assertEqual(len(self.commands()), 1)

    def test_changed_output_refuses_activation(self):
        self.run_helper("build")
        other = self.root / "different-closure"
        other.mkdir()
        result = self.state / "nixos-rebuild/desktop-result"
        result.unlink()
        result.symlink_to(other)
        self.run_helper("activate", ok=False)
        self.assertEqual(len(self.commands()), 1)

    def test_failed_build_invalidates_previous_build_and_preserves_exit_code(self):
        self.run_helper("build")
        failed = self.run_helper("build", ok=False, FAKE_BUILD_EXIT="23")
        self.assertEqual(failed.returncode, 23)
        self.assertIn("nix fixture output", self.log())
        self.assertIn("build failed (exit 23)", self.log())
        self.assertEqual((self.state / "nixos-rebuild/last-exit-code").read_text(), "23\n")
        self.run_helper("activate", ok=False)
        self.assertEqual([command[0] for command in self.commands()], ["nix", "nix"])

    def test_every_run_appends_its_duration_and_exit_code(self):
        self.run_helper("build")
        self.run_helper("build", ok=False, FAKE_BUILD_EXIT="23")
        rows = [line.split(",") for line in (self.state / "nixos-rebuild/times.csv").read_text().splitlines()]
        self.assertEqual([(row[1], row[3]) for row in rows], [("build", "0"), ("build", "23")])
        self.assertRegex(rows[0][0], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$")
        self.assertTrue(rows[0][2].isdigit())

    def test_times_lists_successful_builds_with_activation_and_summary(self):
        log = self.state / "nixos-rebuild/times.csv"
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text(
            "2026-11-02T16:29:46Z,build,622,0\n"
            "2026-11-02T16:40:21Z,activate,122,0\n"
            "2026-11-02T17:00:00Z,build,5,1\n"
            "2026-11-03T22:45:34Z,build,45,0\n"
        )
        result = self.run_helper("times")
        self.assertIn("2 successful builds", result.stdout)
        self.assertIn("10m 22s", result.stdout)
        self.assertIn("2m 02s", result.stdout)
        self.assertIn("median 5m 33s", result.stdout)
        self.assertNotIn("\033[", result.stdout)

    def test_times_includes_builds_recorded_by_nh(self):
        log = self.state / "nixos-rebuild/times.csv"
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text(
            "2026-11-02T16:29:46Z,build,622,0\n"
            "2026-11-04T10:00:00Z,build,90,0,nh\n"
            "2026-11-04T10:01:30Z,activate,20,0,nh\n"
        )
        result = self.run_helper("times")
        self.assertIn("2 successful builds", result.stdout)
        self.assertIn("1m 30s", result.stdout)
        self.assertIn("20s", result.stdout)

    def test_times_charts_builds_recorded_only_by_nh(self):
        log = self.state / "nixos-rebuild/times.csv"
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text(
            "2026-11-04T10:00:00Z,build,90,0,nh\n"
            "2026-11-04T10:01:30Z,activate,20,0,nh\n"
        )
        result = self.run_helper("times")
        self.assertIn("1 successful build,", result.stdout)
        self.assertIn("1m 30s", result.stdout)

    def test_times_passes_options_to_build_times(self):
        log = self.state / "nixos-rebuild/times.csv"
        log.parent.mkdir(parents=True, exist_ok=True)
        log.write_text(
            "2026-11-02T16:29:46Z,build,622,0\n"
            "2026-11-04T10:00:00Z,build,90,0,nh\n"
        )
        result = self.run_helper("times", "--tool", "nh")
        self.assertIn("1 successful build (nh)", result.stdout)
        self.assertNotIn("10m 22s", result.stdout)
        self.assertEqual(self.run_helper("times", "--bogus", ok=False).returncode, 2)
        self.run_helper("build", "--tool", "nh", ok=False)

    def test_times_without_successful_builds_explains_where_data_lives(self):
        result = self.run_helper("times", ok=False)
        self.assertIn("No successful timed builds yet", result.stderr)
        self.assertEqual(self.commands(), [])

    def test_failed_preflight_also_invalidates_previous_build(self):
        self.run_helper("build")
        (self.repo / "flake.nix").write_text("dirty\n")
        self.run_helper("build", ok=False)
        self.git(self.repo, "checkout", "--", "flake.nix")
        self.run_helper("activate", ok=False)
        self.assertEqual(len(self.commands()), 1)

    def test_source_changes_during_build_prevent_activation(self):
        for kind in ("dirty", "commit"):
            with self.subTest(kind=kind):
                self.run_helper("build", ok=False, FAKE_SOURCE_CHANGE=kind)
                if kind == "dirty":
                    self.git(self.repo, "checkout", "--", "flake.lock")
                self.run_helper("activate", ok=False)
        self.assertTrue(all(command[0] == "nix" for command in self.commands()))

    def test_activation_failure_is_reported(self):
        self.run_helper("build")
        failed = self.run_helper("activate", ok=False, FAKE_ACTIVATE_EXIT="42")
        self.assertEqual(failed.returncode, 42)
        self.assertIn("activate failed (exit 42)", self.log())

    def test_lock_blocks_concurrent_actions(self):
        with (self.runtime / "nixos-rebuild-desktop.lock").open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.run_helper("sync", ok=False)
        self.assertEqual(self.commands(), [])

    def test_lock_is_released_while_the_window_waits_for_enter(self):
        # Only stdin is a terminal; read -p writes its prompt to the merged pipe.
        primary, replica = os.openpty()
        first = subprocess.Popen(
            ["bash", str(SCRIPT), "sync"], env=self.env,
            stdin=replica, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        prompt = b"Press Enter to close."
        try:
            output = b""
            deadline = time.monotonic() + 20
            while prompt not in output:
                remaining = deadline - time.monotonic()
                self.assertGreater(remaining, 0, f"No prompt within 20 s: {output!r}")
                if select.select([first.stdout], [], [], remaining)[0]:
                    chunk = os.read(first.stdout.fileno(), 4096)
                    self.assertTrue(chunk, f"Exited before the prompt: {output!r}")
                    output += chunk
            self.assertIn(b"sync completed", output.split(prompt)[0])
            self.run_helper("sync")
            os.write(primary, b"\n")
            self.assertEqual(first.wait(timeout=30), 0)
        finally:
            os.write(primary, b"\n")
            if first.poll() is None:
                first.kill()
            first.wait()
            first.stdout.close()
            os.close(primary)
            os.close(replica)

    def test_help_and_invalid_arguments_never_run_commands(self):
        self.run_helper("--help")
        self.run_helper("switch", ok=False)
        self.run_helper("build", "--impure", ok=False)
        self.assertEqual(self.commands(), [])


if __name__ == "__main__":
    unittest.main()
