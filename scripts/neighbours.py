#!/usr/bin/env python3
"""The repositories this one builds with: gwz-crates, gwz-git and git2-rs, checked out beside it.

`.github/NAME.commit` pins each to a commit, which `.github/checkout-neighbours.sh`
checks out in CI. A release depends on what crates.io holds of them instead. gwz-core,
gwz-cli and gwz-py each have this file, and `check` says when the copies differ.

    python scripts/neighbours.py check [REPOSITORY ...]   # pins against the lock of the gwz-dev root
    python scripts/neighbours.py pin                      # pin what is checked out beside this one
    python scripts/neighbours.py published [--index URL]  # is every version in Cargo.lock on crates.io?

Python 3.10 or later, and nothing else.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
NAMES = ("gwz-crates", "gwz-git", "git2-rs")
INDEX = "https://index.crates.io"
COMMIT = re.compile(r"^[0-9a-f]{40}$", re.M)
NEIGHBOUR_PATH = r'\bpath\s*=\s*"(?:\.\./)+(?:' + "|".join(NAMES) + r')(?:/[^"]*)?"'
FIELD = re.compile(r'^(name|version|source) = "([^"]*)"$', re.M)


def pins(repo: Path) -> dict[str, str]:
    """The pinned commit of each neighbour that `repo` pins."""
    return {
        file.stem: COMMIT.search(file.read_text(encoding="utf-8"))[0]
        for file in sorted((repo / ".github").glob("*.commit"))
    }


def git(repo: Path, *args: str) -> str:
    command = ["git", "-C", str(repo), *args]
    return subprocess.run(command, capture_output=True, text=True, check=True).stdout.strip()


def not_at_pins(repo: Path) -> list[str]:
    """What a build of `repo` would take from beside it that is not what it pins."""
    problems = []
    for name, commit in pins(repo).items():
        beside = repo.parent / name
        if not beside.is_dir():
            problems.append(f"{beside} is missing; .github/checkout-neighbours.sh checks it out")
        elif (head := git(beside, "rev-parse", "HEAD")) != commit:
            problems.append(f"{beside} is at {head}, and .github/{name}.commit names {commit}")
        elif git(beside, "status", "--porcelain", "--untracked-files=no"):
            problems.append(f"{beside} has changes that are not committed")
    return problems


def unlike_the_lock(root: Path, repos: list[Path]) -> list[str]:
    """Every pin of `repos` that is not the commit the lock of the workspace at `root` names."""
    lock = (root / "gwz.conf" / "gwz.lock.yml").read_text(encoding="utf-8")
    problems, copies = [], set()
    for repo in repos:
        for name, commit in pins(repo).items():
            entry = re.search(rf"^    path: {name}\n(?:    .*\n)*?    commit: (\S+)$", lock, re.M)
            locked = entry[1] if entry else "no commit"
            if commit != locked:
                problems.append(f"{repo.name} pins {name} at {commit}; the root's lock names {locked}")
        copy = repo / "scripts" / Path(__file__).name
        if copy.is_file():
            copies.add(copy.read_bytes())
    if len(copies) > 1:
        problems.append(f"the copies of scripts/{Path(__file__).name} differ")
    return problems


def own_packages(repo: Path) -> set[str]:
    manifests = [repo / "Cargo.toml", *repo.glob("crates/*/Cargo.toml")]
    text = "\n".join(manifest.read_text(encoding="utf-8") for manifest in manifests)
    return set(re.findall(r'^\[package\]\n(?:[^\[\n].*\n|\n)*?name = "([^"]+)"', text, re.M))


def versions(name: str, index: str = INDEX) -> set[str]:
    """The versions of crate `name` that the index offers; none when it has no such crate."""
    folder = f"{name[:2]}/{name[2:4]}" if len(name) > 3 else f"{len(name)}/{name[:1]}".rstrip("/")
    request = urllib.request.Request(f"{index}/{folder}/{name}", headers={"User-Agent": "gwz-release"})
    try:
        with urllib.request.urlopen(request, timeout=30) as answer:
            lines = [json.loads(line) for line in answer.read().decode().splitlines()]
    except urllib.error.HTTPError as error:
        if error.code in (404, 410, 451):
            return set()
        raise
    return {line["vers"] for line in lines if not line["yanked"]}


def unpublished(lock: str, own: set[str], index: str = INDEX) -> list[str]:
    """The packages that `lock` takes from a path and whose version the index does not offer.

    A path package is one without a source. `own` are those of the repository itself.
    """
    missing = []
    for entry in lock.split("[[package]]")[1:]:
        package = dict(FIELD.findall(entry))
        name, version = package["name"], package["version"]
        if "source" not in package and name not in own and version not in versions(name, index):
            missing.append(f"{name} {version}")
    return missing


def registry_form(manifest: str) -> str:
    """`manifest` with each neighbour taken by its version alone. Raises ValueError where it cannot."""
    lines, refused = manifest.split("\n"), []
    for number, line in enumerate(lines):
        if line.lstrip().startswith("#") or not re.search(NEIGHBOUR_PATH, line):
            continue
        if not re.search(r"\{.*\bversion\s*=.*\}", line):
            refused.append(f"line {number + 1}: `{line.strip()}`")
            continue
        line = re.sub(NEIGHBOUR_PATH + r"\s*,?\s*", "", line)
        lines[number] = re.sub(r"\s*,?\s*\}", " }", line, count=1)
    if refused:
        raise ValueError(
            "a dependency on a neighbour needs its `path` and `version` on one line:\n  "
            + "\n  ".join(refused)
        )
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("check").add_argument("repositories", nargs="*", type=Path, default=[REPO])
    commands.add_parser("pin")
    commands.add_parser("published").add_argument("--index", default=INDEX)
    args = parser.parse_args()
    if args.command == "pin":
        for name in pins(REPO):
            file = REPO / ".github" / f"{name}.commit"
            text = COMMIT.sub(git(REPO.parent / name, "rev-parse", "HEAD"), file.read_text(encoding="utf-8"))
            file.write_text(text, encoding="utf-8", newline="\n")
        problems = not_at_pins(REPO)
    elif args.command == "check":
        repos = [repo.resolve() for repo in args.repositories]
        root = repos[0].parent
        if not (root / "gwz.conf" / "gwz.lock.yml").is_file():
            print("neighbours: no gwz-dev root here, so there is no lock to compare the pins with")
            return 0
        problems = unlike_the_lock(root, repos)
    else:
        lock = (REPO / "Cargo.lock").read_text(encoding="utf-8")
        problems = [f"not on crates.io: {crate}" for crate in unpublished(lock, own_packages(REPO), args.index)]
    for problem in problems:
        print(f"neighbours: {problem}", file=sys.stderr)
    if not problems:
        print(f"neighbours: {args.command}: ok")
    return bool(problems)


if __name__ == "__main__":
    sys.exit(main())
