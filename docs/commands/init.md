# `gwz init`

Create a workspace or initialize one from source URLs.

```text
gwz init [OPTIONS] [url]...
```

With no URLs, `gwz init` creates an empty GWZ workspace. With one or more URLs,
it creates the workspace, adds those repositories as initial members, and
materializes them from their heads.

GWZ writes workspace metadata under `gwz.conf/`, including the manifest
`gwz.conf/gwz.yml` and lock `gwz.conf/gwz.lock.yml`. It also writes the
root-only `AGENTS_GWZ.md` bootstrap file and an `AGENTS.md` instruction to read
it.

Use `gwz init --update` in an existing workspace root to refresh GWZ-managed
bootstrap files. GWZ overwrites `AGENTS_GWZ.md` automatically only when its
managed SHA-256 header still matches the file body; use global `--force` to
replace a locally edited file. Existing `AGENTS.md` instructions are preserved;
the reference is appended when absent.

## Options

| Option | Meaning |
| --- | --- |
| `--update` | Refresh root-only GWZ-managed bootstrap files, including `AGENTS_GWZ.md`. |
| `--path <path-prefix>` | Workspace-relative prefix for initialized source repositories. Defaults to an empty prefix. |

Global options such as `--dry-run`, `--partial`, `--force`, `--sync`,
`--remote`, `--jobs`, `--max-per-host`, `--json`, and `--jsonl` are also
available.

## Examples

Create an empty workspace:

```sh
gwz init
```

Initialize from two sources:

```sh
gwz init git@github.com:org/app.git git@github.com:org/lib.git
```

Place initialized repositories under a prefix:

```sh
gwz init --path repos git@github.com:org/app.git
```

Refresh the root bootstrap file:

```sh
gwz init --update
```

## Notes

- `--path` affects paths assigned to source repositories during initialization.
- If you already have a GWZ root repository cloned, use
  `gwz materialize --lock` instead of `gwz init`.
- Use `gwz repo add` to register an existing local repository after workspace
  creation.
- An init with sources that fails or is stopped removes the clones it finished,
  and leaves the `.git` and `.gwz` that it made. Delete the new directory before
  you run the command again, or only those two if other files are in it. Else the
  second run either fails with "member path is not empty", or, for a directory
  such as `sub/new`, takes it for a source and makes the workspace in the current
  directory.
