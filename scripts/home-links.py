"""Batch only existing Home Manager links. Delegate every other target to its original helper."""

import os
from pathlib import Path
import secrets
import sys


def managed_root(store, directory):
    root = Path(directory).resolve()
    return root.parent == store and root.name.endswith("-home-manager-files")


def refresh(target, previous, source):
    # Publish atomically in the same directory. Check ownership again after
    # preparing the replacement, in case the user edited the destination.
    pending = target.with_name(".hm-link-" + secrets.token_hex(12))
    pending.symlink_to(source)
    try:
        if target.readlink() != previous:
            raise RuntimeError(f"Home link changed during update: {target}")
        os.replace(pending, target)
    except BaseException:
        pending.unlink(missing_ok=True)
        raise


def batch(mode, store, old_generation, new_root, sources):
    """Return paths that still need the standard collision or linking logic."""
    if not old_generation or "DRY_RUN" in os.environ or os.environ.get("DRY_RUN_CMD") or "VERBOSE" in os.environ:
        return sources
    store = Path(store).resolve()
    previous_root = (Path(old_generation) / "home-files").resolve()
    new_root = Path(new_root)
    if not managed_root(store, previous_root) or not managed_root(store, new_root):
        return sources

    home = Path(os.environ["HOME"])
    remaining = []
    for source in sources:
        source_path = Path(source)
        relative = source_path.relative_to(new_root)
        if ".." in relative.parts:
            raise ValueError(f"Unexpected path outside home-files: {source}")
        target = home / relative
        try:
            current = target.readlink()
        except OSError:
            remaining.append(source)
            continue
        if current == source_path:
            continue
        if current != previous_root / relative:
            remaining.append(source)
            continue
        if mode == "link":
            refresh(target, current, source)
    return remaining


def main():
    mode, store, old_generation, bash, helper, new_root, *sources = sys.argv[1:]
    if mode not in ("check", "link"):
        sys.exit("Unknown Home Manager link operation")
    remaining = batch(mode, store, old_generation, new_root, sources)
    if remaining:
        os.execv(bash, [bash, helper, new_root, *remaining])


if __name__ == "__main__":
    main()
