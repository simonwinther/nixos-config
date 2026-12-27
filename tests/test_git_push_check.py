"""Push with the shared Git configuration to see what its check lets out."""
import os
from pathlib import Path
import random
import shutil
import string
import subprocess
import tempfile
import unittest

CONFIG = Path(
    os.environ.get("GIT_CONFIG_DIR", Path(__file__).resolve().parents[1] / "dotfiles/git/.config/git")
)


def made_up(length, letters):
    """Put together here, so that this file does not look like it holds a secret."""
    return "".join(random.Random(4).choices(letters, k=length))


class PushCheckTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.work = self.root / "work"
        (self.root / "home/.config").mkdir(parents=True)
        (self.root / "home/.config/git").symlink_to(CONFIG)
        self.environment = {
            "HOME": str(self.root / "home"),
            "PATH": os.environ["PATH"],
            "GIT_CONFIG_NOSYSTEM": "1",
        }
        self.git("init", "--quiet", "--bare", "remote", where=self.root)
        self.git("init", "--quiet", "work", where=self.root)
        self.git("remote", "add", "origin", "../remote")
        self.commit("notes.txt", "hello\n")

    def git(self, *arguments, where=None, fails=False):
        result = subprocess.run(
            ["git", *arguments], cwd=where or self.work, env=self.environment,
            capture_output=True, text=True, timeout=30,
        )
        self.assertEqual(result.returncode != 0, fails, result.stderr)
        return result.stdout + result.stderr

    def commit(self, name, text):
        (self.work / name).write_text(text)
        self.git("add", name)
        self.git("commit", "--quiet", "--message", f"Change {name}")

    def published(self):
        return [line.split("refs/heads/")[1] for line in self.git("ls-remote", "--heads", "origin").splitlines()]

    def test_clean_commits_and_branch_changes_go_out(self):
        self.git("push", "origin", "master")
        self.git("push", "origin", "master:copy")
        self.assertEqual(self.published(), ["copy", "master"])
        self.git("push", "origin", "--delete", "copy")
        self.assertEqual(self.published(), ["master"])

    def test_a_secret_stays_even_when_a_later_commit_removes_it(self):
        key = "gh" + "p_" + made_up(36, string.ascii_letters + string.digits)
        self.commit("settings.py", f'import os\nTOKEN = "{key}"\n')
        self.commit("settings.py", "import os\n")
        told = self.git("push", "origin", "master", fails=True)
        self.assertIn("settings.py:2  github-pat  in ", told)
        self.assertNotIn(key, told)
        self.assertEqual(self.published(), [])

        self.git("push", "--no-verify", "origin", "master")
        self.commit("notes.txt", "what is published is not reported again\n")
        self.git("push", "origin", "master")
        self.git("push", "origin", "master:copy")

    def test_passwords_in_addresses_stay_but_placeholders_go_out(self):
        self.commit("compose.yaml", "url: postgres://postgres:postgres@localhost/test\n")
        self.git("push", "origin", "master")
        password = made_up(16, string.ascii_lowercase)
        self.commit("accounts.conf", f"source = imaps://name:{password}@mail.example.org:993\n")
        told = self.git("push", "origin", "master", fails=True)
        self.assertIn("accounts.conf:1  password-in-address  in ", told)
        self.assertNotIn(password, told)

        (self.work / ".gitleaks.toml").write_text("[extend]\nuseDefault = true\n")
        self.git("push", "origin", "master")

    def test_a_repository_keeps_its_own_hook(self):
        own = self.work / ".git/hooks/pre-push"
        own.write_text(f"#!{shutil.which('sh')}\ncat > '{self.root}/seen'\n")
        own.chmod(0o755)
        self.git("push", "origin", "master")
        self.assertIn("refs/heads/master", (self.root / "seen").read_text())

    def test_nothing_goes_out_unchecked(self):
        tools = self.root / "tools"
        tools.mkdir()
        for tool in ("bash", "cat", "dirname", "env", "git", "mktemp", "rm", "sh"):
            (tools / tool).symlink_to(shutil.which(tool))
        self.environment["PATH"] = str(tools)
        self.assertIn("not installed", self.git("push", "origin", "master", fails=True))

        scanner = tools / "gitleaks"
        scanner.write_text(f"#!{shutil.which('sh')}\necho 'cannot read the commits' >&2\n")
        scanner.chmod(0o755)
        self.assertIn("cannot read the commits", self.git("push", "origin", "master", fails=True))
        self.assertEqual(self.published(), [])


if __name__ == "__main__":
    unittest.main()
