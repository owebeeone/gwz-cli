# `gwz materialize`

Materialize workspace members to an explicit target.

```text
gwz materialize [OPTIONS]
```

Materialization makes local member repositories match a workspace target. With
no target flag, GWZ uses the workspace lock.

## Targets

| Option | Meaning |
| --- | --- |
| `--lock` | Materialize `gwz.conf/gwz.lock.yml`. This is the default. |
| `--head` | Materialize repository heads. |
| `--snapshot <name>` | Materialize a workspace snapshot. |
| `--tag <name>` | Materialize a Git tag across selected members. |
| `--switch <branch>` | Switch selected members to an existing local branch. |

Only one target flag may be supplied.

## Options

| Option | Meaning |
| --- | --- |
| `--url-scheme <manifest\|ssh\|https>` | URL form for members this run clones on github.com, gitlab.com or bitbucket.org; members already checked out keep their remotes. Without it, a preference recorded in `.gwz/url-scheme.yml` by an earlier `ssh` or `https` run applies, then `manifest`. `GWZ_URL_SCHEME` is the environment equivalent; an explicit `manifest` clears the record. |

## Examples

Materialize the lock:

```sh
gwz materialize
```

Materialize a snapshot:

```sh
gwz materialize --snapshot before-refactor
```

Materialize a tag:

```sh
gwz materialize --tag v0.9.0
```

Switch selected members to an existing local branch:

```sh
gwz materialize --switch feature/refactor
```

Allow required destructive behavior explicitly:

```sh
gwz --force materialize --tag v0.9.0
```

## Notes

- This is not a raw `git pull`; GWZ plans the workspace operation first.
- `--switch` does not create branches, fetch, detach, or move branch refs. It
  requires the branch to exist locally in every selected member and rewrites the
  lock from observed post-switch state.
- `--switch` preserves staged, unstaged, and untracked changes when the target
  branch is at the member's current `HEAD`. A dirty switch to another commit is
  rejected, even with global `--force`, and every selected member is checked
  before any switch occurs.
- Use `gwz status` before other materialize targets when you have local changes.
- Use `--dry-run` to preview planned member changes.
- Use `--partial` only when it is acceptable for some selected members to move
  while others fail.
- After Ctrl-C the finished members stay, but a target that updates the lock, such
  as a snapshot, may not have recorded them yet. Delete the directory of each
  member that was still being cloned, then run the same command again. See
  [Ctrl-C while working with remotes](../MachineOutput.md#ctrl-c-while-working-with-remotes).
