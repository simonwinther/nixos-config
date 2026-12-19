"""Exercise Home Manager's batch adapter with a private home and synthetic store."""
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/home-links.py"
spec = importlib.util.spec_from_file_location("home_links", SCRIPT)
links = importlib.util.module_from_spec(spec)
spec.loader.exec_module(links)


class HomeLinksTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.store = root / "store"
        self.home = root / "home"
        self.old = self.store / "old-home-manager-files"
        self.new = self.store / "new-home-manager-files"
        self.generation = self.store / "generation"
        for directory in (self.home, self.old, self.new, self.generation):
            directory.mkdir(parents=True)
        (self.generation / "home-files").symlink_to(self.old)
        self.helper = root / "stock.py"
        self.helper.write_text("import json, sys\nprint(json.dumps(sys.argv[1:]))\n")
        self.name = "file with spaces"
        self.target = self.home / self.name
        self.target.symlink_to(self.old / self.name)
        for directory in (self.old, self.new):
            (directory / self.name).touch()

    def invoke(self, mode, *names, **env):
        result = subprocess.run(
            [sys.executable, "-I", "-S", SCRIPT, mode, self.store, self.generation,
             sys.executable, self.helper, self.new, *(self.new / n for n in names)],
            env={"HOME": str(self.home), **env}, text=True, capture_output=True, timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        return json.loads(result.stdout) if result.stdout else []

    def test_check_is_read_only_and_link_is_idempotent(self):
        inode = self.target.lstat().st_ino
        self.assertEqual(self.invoke("check", self.name), [])
        self.assertEqual(self.target.lstat().st_ino, inode)
        self.assertEqual(self.target.readlink(), self.old / self.name)
        self.assertEqual(self.invoke("link", self.name), [])
        self.assertEqual(self.target.readlink(), self.new / self.name)
        inode = self.target.lstat().st_ino
        self.assertEqual(self.invoke("link", self.name), [])
        self.assertEqual(self.target.lstat().st_ino, inode)

    def test_non_owned_files_and_new_targets_reach_the_original_helper(self):
        names = ["missing", "foreign", "different target", "regular", "directory"]
        for name in names:
            (self.new / name).touch()
        (self.home / "foreign").symlink_to("elsewhere")
        (self.home / "different target").symlink_to(self.old / self.name)
        (self.home / "regular").write_text("private")
        (self.home / "directory").mkdir()
        for mode in ("check", "link"):
            self.assertEqual(self.invoke(mode, self.name, *names),
                             [str(self.new), *(str(self.new / n) for n in names)])
        self.assertFalse((self.home / "missing").is_symlink())
        self.assertEqual((self.home / "regular").read_text(), "private")
        self.assertEqual((self.home / "foreign").readlink(), Path("elsewhere"))
        self.assertEqual((self.home / "different target").readlink(), self.old / self.name)
        self.assertTrue((self.home / "directory").is_dir())

    def test_dry_runs_verbose_and_first_install_pass_through(self):
        args = [str(self.new), str(self.new / self.name)]
        for env in ({"DRY_RUN": ""}, {"DRY_RUN_CMD": "echo"}, {"VERBOSE": "1"}):
            self.assertEqual(self.invoke("link", self.name, **env), args)
        self.generation = ""
        self.assertEqual(self.invoke("link", self.name), args)
        self.assertEqual(self.target.readlink(), self.old / self.name)

    def test_failure_leaves_the_original_link_and_no_temporary_files(self):
        with patch.object(links.os, "replace", side_effect=PermissionError):
            with self.assertRaises(PermissionError):
                links.refresh(self.target, self.old / self.name, self.new / self.name)
        self.assertEqual(self.target.readlink(), self.old / self.name)
        self.assertEqual(list(self.home.iterdir()), [self.target])

    def test_concurrent_edit_is_preserved(self):
        self.target.unlink()
        self.target.write_text("keep")
        with self.assertRaises(OSError):
            links.refresh(self.target, self.old / self.name, self.new / self.name)
        self.assertEqual(self.target.read_text(), "keep")
        self.assertEqual(list(self.home.iterdir()), [self.target])


if __name__ == "__main__":
    unittest.main()
