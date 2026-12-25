# SSH identity configuration

Use an identity for one invocation:

```sh
gwz push --identity ~/.ssh/work_key
gwz pull --remote-identity "origin=$HOME/.ssh/work_key"
```

`--remote-identity NAME=PATH` can be repeated for different remote names. The
first `=` separates the name from the path, so paths may contain `=`. An override
for `origin` applies to every selected repository using that name. Unknown or
duplicate names refuse the operation. Root selection follows the command's
normal rules. Relative paths resolve against the invocation directory.

Save a setting in the selected repositories' local Git configuration:

```sh
gwz auth identity origin --set ~/.ssh/work_key
gwz auth identity origin --member @root --set ~/.ssh/workspace_key
gwz auth identity origin --all
gwz auth identity origin --unset
```

The configuration command defaults to active members; `--member @root` selects
only the root and `--all` selects root plus members. With neither `--set` nor
`--unset`, it reports the current local setting. `--dry-run` validates and shows
the proposed setting without writing. `--json` includes per-repository results.
Get and unset work even when the previously configured file is missing.

Precedence is per-remote invocation override, invocation default, local remote
setting, then the keys of the SSH agent, one after the other. Paths are stored as absolute
paths in repository-local Git configuration, never in `gwz.conf`. An SSH default
does not change HTTPS authentication. A named SSH override for a non-SSH
endpoint is rejected. Local-only commands refuse invocation identity options.

Explicit file selection offers only the selected key. If it is unavailable,
encrypted or rejected, GWZ does not fall back to another key. To use one key of
the agent, one with a passphrase for example, select its public half, such as
`~/.ssh/work_key.pub`: GWZ then lets the agent sign with that key and offers no
other. Configuring a path is not proof that it authenticates, and
successful authentication says nothing about Git author/committer attribution.

Transport results report the credential method and selection source, whether the
credential was offered, and whether authentication was proved. A failed request
may show `authenticated=unknown`: offering a key does not prove server acceptance.
These observations also appear in JSON and failed-operation output. Private-key
bytes and passphrases are never included; public fingerprints appear only when
known from the actual credential.

## Which servers, which keys

GWZ has its own SSH client. It does not run `ssh` and does not read
`~/.ssh/config`: the user name, host and port come from the remote's address.

- **Host keys.** A server must be in `~/.ssh/known_hosts`. If it is not, the message
  names an `ssh` command to run once; `ssh` shows the key and asks. A key that has
  changed is always refused.
- **Home folder.** `known_hosts` and `~/` in an identity use the same one: `HOME`, or
  the system's where it is unset. On Windows `HOMEDRIVE` with `HOMEPATH` comes between
  the two, and a folder that does not exist is passed over.
- **Agent.** The one that `SSH_AUTH_SOCK` names. On Windows Pageant comes first if it
  runs, and without `SSH_AUTH_SOCK` the OpenSSH agent service is asked.
- **Key kinds.** Ed25519, ECDSA and RSA (signed with SHA-2), and certificates for them
  in the agent.
- **Passwords.** For a server that takes only passwords, Git's credential helpers are
  asked, as over HTTPS.
- **Connections.** Within one command a connection is used again for the next
  repository on the same host with the same user and key; only a server that runs on
  Windows gets one for each repository. `--max-per-host` limits how
  many are open at a time. None is left open when the command ends.

With `--verbose`, the text output has one line for each remote, and JSON a
`connection` object for each call; see
[Machine output](../MachineOutput.md#metatransport).

`--ssh-timeout SECONDS` sets the native connection/read timeout at process startup
(default: 9 seconds; 0 disables it). Python applications must configure it before
creating a native backend. Once fixed, later calls may repeat the same value but
cannot change the process setting while other requests could be running.
