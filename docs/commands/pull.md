# `gwz pull`

Move workspace members forward to an explicit target.

```text
gwz pull [OPTIONS]
```

The default target is repository heads. The default sync policy is
fast-forward only.

## Targets

| Option | Meaning |
| --- | --- |
| `--head` | Pull repository heads. This is the default. |
| `--snapshot <name>` | Pull a workspace snapshot. |

Only one target flag may be supplied.

## Examples

Pull heads:

```sh
gwz pull --head
```

Pull a snapshot:

```sh
gwz pull --snapshot integration-baseline
```

Fetch without updating worktrees:

```sh
gwz --sync fetch-only pull --head
```

Merge diverged repository heads:

```sh
gwz --sync merge pull --head
```

Allow partial completion:

```sh
gwz --sync merge --partial pull --head
```

Select a remote:

```sh
gwz --remote origin pull --head
```

Naming another working copy of this workspace on the same machine — a member
of the [local clone family](local.md) — is the intended form:

```sh
gwz --sync ff-only pull --head --remote C
```

**This build does not serve it.** The family name is looked up and the flag
then falls through to ordinary Git remote resolution, so a family name that
is not also a Git remote answers `MissingRemote: missing remote 'C'`
(`MissingRemote` in this build's machine output).
`--remote origin` keeps its usual meaning. Integrate from the receiving side
with `gwz merge --remote <name>` instead; see [`gwz merge`](merge.md) and
[Local Clones](../LocalClones.md).

## Notes

- With `--sync merge`, GWZ fetches and then predicts true-merge conflicts
  before changing any selected local branch, index, worktree, or workspace
  lock. It freezes the exact fetched source commit and prepared clean result
  for every changing repository, then revalidates the complete selection
  immediately before the first local mutation. A predicted conflict or
  pre-execution drift rejects a non-partial pull before local mutation.
- Fetch may update remote-tracking refs during preflight. If one changes again
  before the final barrier, GWZ rejects the pull. If it changes after that
  barrier, checked execution still integrates only the exact commit that was
  fetched, predicted, and prepared.
- With `--sync merge --partial`, a predicted-conflict member is reported as
  skipped while clean selected members may proceed. Fetch updates to
  remote-tracking refs can already have occurred during either preflight.
- Pull uses this prediction to avoid beginning a conflict; it does not open the
  coordinated `gwz merge` state machine. Use `gwz merge` when you need
  workspace-wide status, continue, abort, and preservation.
- Other sync policies retain their existing behavior. In particular, rebase
  can still stop in native Git conflict state.
- Once repositories have started to move, a member that fails does not stop
  the others. It is reported as `Failed` with its error, the workspace lock
  records the commit every member is really on, and the result is `Partial`,
  or `Failed` when nothing moved; both exit with code 1. If the root moved but
  finishing it or writing the lock failed, the root has a `Failed` row of its
  own. A root that cannot be updated still stops the pull before any member
  moves.
- After a partial pull in which the root moved, repair the member that failed,
  commit the workspace lock with `gwz commit`, and pull again. Until then the
  root counts as changed, and a pull is refused.
- Except with `--sync reset`, pull refuses to start when a file that Git does
  not track is in its way. A file that appears while the pull is running, in a
  tracked directory that the update turns into a file, makes that repository
  fail and stays where it is. Tracked files the update had already removed can
  then be restored with `git restore .`.
- An update that turns a tracked directory into a file writes over the other
  files it changes instead of replacing them. On macOS and Windows it therefore
  fails when one of them is read-only; make that file writable, run
  `git restore .` and pull again.
- Use `--dry-run` before large pulls.
- Use `--jobs`, `--max-per-host`, `--progress-interval`, and `--ssh-timeout`
  to tune network behavior.
