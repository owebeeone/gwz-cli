#!/usr/bin/env bash
# Check out gwz-crates, gwz-git and git2-rs (with its libgit2 submodule) beside this
# repository, which depends on them by path, each at the commit that
# .github/NAME.commit pins. gwz-core, gwz-cli and gwz-py have the same script;
# gwz-git has one for git2-rs alone.
#
# Usage: checkout-neighbours.sh
# Refuses to touch a checkout that is already there, so that a local run never
# clobbers a real one.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
parent="$(dirname "$(dirname "$here")")"
for pin in "$here"/*.commit; do
  name="$(basename "$pin" .commit)"
  dest="$parent/$name"
  commit="$(grep -m1 -E '^[0-9a-f]{40}$' "$pin")"
  if [ -e "$dest" ]; then
    echo "checkout-neighbours: $dest already exists; not touching it" >&2
    exit 1
  fi
  git init -q "$dest"
  git -C "$dest" remote add origin "https://github.com/owebeeone/$name.git"
  git -C "$dest" fetch -q --depth 1 origin "$commit"
  git -C "$dest" checkout -q --detach FETCH_HEAD
  git -C "$dest" submodule update -q --init --depth 1
  echo "checkout-neighbours: $name $commit at $dest"
done
