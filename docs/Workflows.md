# Workflows

The [Quick Start](QuickStart.md) owns the beginner create/clone path. Use
[Repository Member Lifecycle](RepoLifecycle.md) for member creation,
publish-later setup, clone/add distinctions, detach/attach verification, and
replacement. The recipes below start with an existing workspace.

## Make A Multi-Repository Change

```sh
gwz status
gwz snapshot before-change
gwz forall -- cargo test
gwz add -A
gwz commit -m "Update shared API"
gwz status
```

If the change must be backed out to the snapshot:

```sh
gwz materialize --snapshot before-change
```

## Work In An Isolated Lane

Copy the workspace as it sits — uncommitted work and build output included —
into a named local clone beside it, work there, and merge the result back by
name. For a workspace at `./demo` the default destination is `../demo-A`:

```sh
gwz local clone A
cd ../demo-A
gwz status
# ... edit, gwz add, gwz commit ...
cd ../demo
gwz --target @all merge --remote A
gwz local dispose A
```

A lane whose owner column reads `claude-code:<session id>` was made by Claude
Code's worktree hook; see [Claude Code](ClaudeCode.md).

The explicit `@all` selection brings across the lane's root and member commits
together. To integrate several lanes, merge them serially into this root, then
run one `gwz push`; see [Local Clones](LocalClones.md#integrating-several-lanes).
To keep the tree and only forget the lane:

```sh
gwz local dispose A --keep
```

See [Local Clones](LocalClones.md) for the family model, the deletion rules,
and what this build does not serve yet.

## Inspect Workspace History

Start with the compact workspace stream, then expand only the entries you need:

```sh
gwz log -n 20
gwz log --full --body -n 5
```

Compare a topic across the selected repositories or inspect only a path:

```sh
gwz log main..topic
gwz log +lock..HEAD -- services/api
```

For automation, select a machine framing before the command. JSON returns one
`gwz.log/v0` object; JSONL streams a schema header followed by entry and
degradation records:

```sh
gwz --json log -n 20
gwz --jsonl log --since 2026-08-01T00:00:00Z
```

See [`gwz log`](commands/log.md) for coalescing, filters, the default global
limit, revision operands, and exit behavior.

## Prepare A Release Tag

```sh
gwz status
gwz forall -- cargo test
gwz snapshot release-candidate
gwz tag v0.9.0 -m "GWZ v0.9.0"
gwz tag --push v0.9.0
```

Verify the tag checkout:

```sh
gwz materialize --tag v0.9.0
gwz status
```

## Pull A Workspace Forward

Learn what moved upstream first. `gwz fetch` contacts every selected
repository's remote and reports one line each, integrating nothing:

```sh
gwz fetch
```

See [`gwz fetch`](commands/fetch.md) for the row kinds and the exit codes.
Then preview the integration:

```sh
gwz --dry-run pull --head
```

Then update:

```sh
gwz pull --head
gwz status
```

If a remote host is slow or overloaded:

```sh
gwz --jobs 20 --max-per-host 4 --ssh-timeout 10 pull --head
```

## Run Maintenance In Members

Run a direct command:

```sh
gwz forall -- git status --short
```

Run a shell command that uses GWZ environment variables:

```sh
gwz forall -c 'echo "$GWZ_MEMBER_PATH"; git rev-parse --short HEAD'
```

Every selected member runs even when one fails; the failed members are reported
at the end. Stop at the first failure instead:

```sh
gwz forall --abort-on-error -- cargo test
```

## Script Member Paths

Human `gwz ls` output is one path per line:

```sh
gwz ls --local
```

For structured member metadata:

```sh
gwz --json ls
```

For stable status path output:

```sh
gwz status --porcelain
```
