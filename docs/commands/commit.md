# `gwz commit`

Commit staged changes across the selected targets.

```text
gwz commit [OPTIONS] --message <message>
```

The commit message is applied to every repository that receives a commit.

## Selection Semantics

The default selection is the workspace root plus every active member, so a plain
`gwz commit` commits both. A narrowed selection commits only what it names: with
`gwz --member <id> commit`, the root is **not** committed — its index (including
the refreshed `gwz.conf` lock) is left staged for a later commit. The root is
committed only when the selection includes it (default, `--target @root`, or
`--all`), and it is always committed last so it records the post-commit
composition.

Every commit produced by one `gwz commit` carries the same
`GWZ-Commit-ID`/`GWZ-Workspace-ID` message trailers, which is what `gwz log`
coalesces on. The marker artifact under `gwz.conf/markers/` is written only when
the root is committed, so a marker is never left pending; pass
`--no-commit-marker` to skip both the trailers and the marker for one commit.

## With And Without Git

`gwz` makes a commit itself where the result is exactly what `git commit` makes, and starts `git`
where only that will do: a hook has to run, a signature is asked for, the command has `-a`, or the
configuration has something else that only Git follows. So on a computer without Git an ordinary
commit works, and the others fail with the reason. `gwz` looks at every selected repository first, so
none has changed then. The same holds if the `git` on your computer does not work, and if another
command has locked one of the repositories. `git.commits = program` in
[your settings](../Settings.md) gives every commit and tag to `git`.

## Interruption And Failure

`git commit`, its hooks and its signer may use the terminal, for a passphrase
for example. They have it to themselves while they run:

- `ssh-keygen` asks for its passphrase there even if `SSH_ASKPASS` is set, as
  under plain `git commit`. Set `SSH_ASKPASS_REQUIRE=prefer` if nobody is at
  the keyboard.
- A program in the same pipeline that reads the keyboard meanwhile is stopped,
  and `gwz` with it.
- If a hook or signer asks something after Ctrl-Z and `bg`, the commit fails.

In the background of a script (`gwz commit ... &`) the terminal stays with the
script. A hook or signer that asks something there fails the commit, so use a
signer that does not need to, such as one with an agent. `gwz` takes itself to
be there when Ctrl-C is ignored and its input is not the terminal. So the same
holds after `trap '' INT` with redirected input, and not for a background job
given `</dev/tty`, which takes the terminal from the script.

Ctrl-C ends the running `git commit` with its hook or signer, which have a
second to put back what they changed. During that second another Ctrl-C may go
unnoticed, or end `gwz` and leave a hook running that ignores it. That
repository gets no commit, and the ones after it are not started. A failure in one repository, such as a hook that
refuses, also stops the command there.

A commit that `gwz` makes itself takes a moment, and is finished before Ctrl-C, a closed terminal or
`kill` ends `gwz`: in the middle of it, Git's lock files would be left behind. The repositories after it
are not started.

Repositories committed before that stay committed, and the error names them. If
it says that the workspace lock was not updated, run `gwz capture`: it records
the new commits in `gwz.conf` and stages the change for the next root commit.
Running the same `gwz commit` again commits the rest and updates the lock too.

A Ctrl-C at another moment of a commit ends `gwz` at once, without that report. If it came
while the lock was written, `gwz capture` can then refuse with "hand edits
detected"; `gwz init --update --force` repairs that. See
[Exit Codes](../MachineOutput.md#exit-codes) for the exit status.

## Options

| Option | Meaning |
| --- | --- |
| `-m`, `--message <message>` | Commit message applied to every committed repository. Required. |
| `-a` | Stage tracked modifications first, like `git commit -a`. |
| `--all` | The global target selector (`@all`), not the staging flag. |
| `--commit-marker` | Force GWZ commit marker creation (the default when the root is committed). |
| `--no-commit-marker` | Disable the marker and the message trailers for this commit. |

## Examples

Commit staged changes:

```sh
gwz commit -m "Update workspace docs"
```

Stage tracked modifications and commit:

```sh
gwz commit -a -m "Refresh generated files"
```

Commit only selected members:

```sh
gwz --member gwz-cli commit -m "Update CLI docs"
```

## Notes

- Use `gwz add` before `gwz commit` when you need to stage new files or
  selected pathspecs.
- `-a` stages tracked modifications only; it does not stage new untracked
  files.
- A member-scoped commit leaves whatever else is staged in the root index
  staged; it never sweeps it into a commit.
- `--dry-run` plans the commit and mutates nothing.
- Run `gwz status` before and after commit to confirm what changed.
