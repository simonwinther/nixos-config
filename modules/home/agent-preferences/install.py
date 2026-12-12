"""Share the attribution rule while keeping personal instructions and settings writable."""

import json
import os
import sys
from pathlib import Path
from tempfile import NamedTemporaryFile

home = Path.home()
shared = home / "AGENTS.md"
policy = Path(__file__).with_name("no-attribution.md").read_text().strip()


def add_policy(path):
    current = path.read_text() if path.exists() else ""
    if policy.splitlines()[0] not in current.splitlines():
        with path.open("a") as rules:
            if current:
                rules.write("\n" if current.endswith("\n") else "\n\n")
            rules.write(policy + "\n")


def share_rules(path):
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.is_symlink():
        if not path.is_file() or not path.samefile(shared):
            print(f"Leaving existing rules link unchanged at {path}", file=sys.stderr)
    elif path.exists():
        add_policy(path)
    else:
        path.symlink_to(os.path.relpath(shared, path.parent))


add_policy(shared)
for name in (".claude/CLAUDE.md", ".codex/AGENTS.md", ".gemini/GEMINI.md"):
    share_rules(home / name)

# The cx launcher selects a separate CODEX_HOME for each named login.
profiles = home / ".codex-accounts"
if not profiles.is_symlink():
    for profile in profiles.glob("*"):
        if profile.is_dir() and not profile.is_symlink():
            share_rules(profile / "AGENTS.md")

# Claude edits this file itself. Keep all other preferences outside the Nix store.
settings = home / ".claude/settings.json"
if settings.is_symlink():
    print(f"Leaving linked settings unchanged at {settings}", file=sys.stderr)
    sys.exit(0)
try:
    preferences = json.loads(settings.read_text()) if settings.exists() else {}
except json.JSONDecodeError:
    preferences = None
if not isinstance(preferences, dict):
    print(f"Cannot merge attribution preferences into invalid JSON at {settings}", file=sys.stderr)
    sys.exit(0)
disabled = {"commit": "", "pr": "", "sessionUrl": False}
if preferences.get("attribution") != disabled:
    preferences["attribution"] = disabled
    with NamedTemporaryFile("w", dir=settings.parent, delete=False) as temp:
        json.dump(preferences, temp, indent=2, ensure_ascii=False)
        temp.write("\n")
    Path(temp.name).replace(settings)
