# Releases

GWZ releases are distributed through GitHub Releases for the `gwz-cli`
repository:

https://github.com/owebeeone/gwz-cli/releases

The [hosted documentation](https://owebeeone.github.io/gwz-cli/) is built from
the tag of the most recently published release, so its command model matches
the released CLI rather than unreleased work on `main`.

## 1.5.1: merges that stopped half way

1.5.1 (2027-01-02). Four faults of `gwz merge` are mended, all older than 1.5.0. Only the last one could lose work.

- **A merge that moves a submodule's commit completes.** It used to stop after it had moved the repository, and both
  `--continue` and `--abort` refused. As with `git merge`, the submodule's own files stay where they are until you run
  `git submodule update`. That is no longer in the way of the next `gwz merge`. If both sides moved the submodule, that is a conflict
  to resolve or to abort, and neither touches the files in the submodule. If a merge added a submodule and you have worked in it, `--abort` says so and waits.
  If the other side removed or replaced a submodule and yours has work in it, or is a repository of its own, the merge says so and does not begin.
  The same fault made `gwz pull` report a failure after it had moved the repository.
- **A merge right after a `gwz commit` in a member completes.** The commit leaves a new lock staged in the workspace
  root. A merge of some members then stopped with `MergeDrift`. Now the lock goes into the commit of the merge.
- **What a merge cannot commit, it refuses before it changes anything.** If `gwz.conf` in the workspace root has other changes that are not
  committed, such as a new member, `gwz merge` of members says so, and asks you to commit them first.
- **Ctrl-C, `kill` or a closed terminal leaves no lock file and no half-written files** in `gwz merge`, `gwz stash` and
  `gwz branch`, or when `gwz pull` updates a branch. The repositories where the writing has begun are finished first, and then `gwz` ends. 1.5.0 did that only for `gwz commit`,
  `gwz tag` and `gwz add`. Two cases are not covered yet: the moment in which a fetch writes what it got, and a `gwz pull` with `core.process = child`.
- **A merge no longer deletes a nested repository.** That is one with its own `.git` folder which a member records like a submodule. If the other
  side had removed it, the merge deleted it with all its commits. Now it says so and does not begin. `gwz pull --sync rebase` can still do this.

**If a merge still hangs from an earlier version,** run `gwz merge --abort` with 1.5.1, without `--preserve`, before you resolve or
commit anything, and then merge again. If it stopped without a conflict, `gwz merge --continue` works too. If you have already resolved a
conflict in a submodule and `gwz merge --abort` refuses, run `git merge --abort` in that member, and then `gwz merge --abort`.

## 1.5.0: everyday commands without Git

1.5.0 (2027-01-02).

**`gwz` no longer needs Git on your computer for everyday work.** 1.1.0 and 1.2.0 stopped using it for remotes. Now
`gwz commit`, `gwz tag` and `gwz log -- PATH` do without it too, and give the same commits, tags and lists as Git.

- **Git is still needed** for hooks, for signing, for `commit -a`, and for a few settings that only Git follows.
  `gwz` starts it then. Without Git the command fails, the error names the reason, and nothing has changed in any repository.
  The same holds if `git` is there and does not work, as on a Mac without the developer tools.
- **If another command has locked a repository**, `gwz` says so before it commits in the first one.
- **Faster.** A commit in 20 repositories took 107 ms instead of 469 on a Mac, a tag 49 ms instead of 251.
  `gwz log -- PATH` no longer gets slower with every commit it shows: a thousand commits took 0.08 s, not 17 s.
- **To have Git make every commit and tag**, as until 1.4, set `git.commits = program`. See [Settings](Settings.md).
- **Git cleans up after its own commits, and `gwz` does not.** If a repository gets its commits only from `gwz`, run
  `git gc` in it once in a while.

**Mended:** a part of Git's configuration that counts only for a folder (`[includeIf "gitdir:…"]`) was passed over for
commits and tags if you reached the folder through a symbolic link, without a word. A name and address set there did not
get into the commit. The same held for `~/` in the condition if your home folder is a link. It still is for other settings there, such as a proxy; write the folder's real name for those.

## 1.4.0: a Python client that lives long

1.4.0 (2027-01-02). `gwz` itself works as in 1.3.0. In `gwz-py`, for programs that run for long:

- **A `Client` keeps its connections** for its next calls. Over SSH that saves the sign-in to the
  server; your key signs once more for each call, and `known_hosts` is read again, so a key or a
  server that you take away is not used again. They are closed a minute after the last call that used one.
  `Client(keep_connections=False)` is as before.
- **Memory no longer grows.** The results of the last 100 operations are kept, not of all, and as many
  outputs of `diff` and of `log`.
  `Client(keep_operations=None)` is as before.
- **`Client.close()`**, and the end of `async with`, cancel what still runs, wait for it, and close the connections.
- **Python ends at once** although a call still waits for a server. It used to wait for the call. It still
  waits for a call that changes files in a working tree.
- **A bridge that you give** to a client with `bridge=` stays open after `async with`, which used to call
  its `close()` if it had one: it is yours to close.
- **Many calls at once** take turns on at most 32 threads of one client. Functions such as `gwz.status()` make
  a client each time, which share nothing: for hundreds of calls at once, use one `Client`.

A program that used the module `gwz._gwz_core` itself, which was never documented, now gets an object with
the same functions from `gwz._gwz_core.open_host()`.

## 1.3.0: the core can run in a process of its own

1.3.0 (2027-01-01).

With `core.process = child` in `~/.gwz.conf/config`, or `--core-process child` for one command,
the part of `gwz` that works on repositories runs in a process of its own in every command that
reaches a remote. That process does not use your keys, the SSH agent or a credential helper, and makes no
connections: the `gwz` that you started gives it what the command needs from your workspace's remotes.
Without the setting `gwz` runs in one process, as before. The second process makes a command 7 to 40 ms slower.

- This keeps the core from *using* your credentials. It does not make it *unable* to: both processes run
  under your account. A password that is written in an address is known to both.
- In this mode a clone fails if a member is on a host that neither you nor the workspace has named
  before. The message says what to do; `core.cloneHosts = any` allows every host.

See [Two Processes](Settings.md#two-processes).

Mended, on macOS and Linux: very rarely, a command that had done all it should was reported as crashed
(`Abort trap: 6`), because it ended while the encryption for HTTPS was still getting ready.

## 1.2.0: HTTPS through gwz's own connections

1.2.0 (2027-01-01) replaces the way gwz reaches HTTPS and HTTP remotes, as 1.1.0 did for SSH.
SSH works as in 1.1.0.

**What works now**

- **Proxies.** `http.proxy`, `http.<url>.proxy` and `remote.<name>.proxy` of Git's
  configuration count, and the variables `https_proxy`, `http_proxy`, `all_proxy` and
  `no_proxy`, on all three systems. Up to 1.1.0 they did nothing. On Windows the machine's
  proxy is still used if nothing else names one.
- **Certificates of a company.** `GIT_SSL_CAINFO` names a file with authorities to trust beside the
  system's. So does `SSL_CERT_FILE` on macOS and Windows; on Linux it stands for the system's file, as before.
- **A silent server on Windows no longer holds gwz for ever.** The time limit of
  `--ssh-timeout` is for HTTPS too, on all three systems.
- **Ctrl-C while a server is silent** stops the work and reports what is done. In
  `gwz-py`, a cancelled call ends, and the Python process does not.
- **Fewer connections and questions.** Repositories on one server share connections within a
  command. A credential helper is asked once in a command for each repository, and once more
  for a push.
- **A malformed redirect no longer ends gwz with a crash.** Of 22 odd redirects, 11 crashed 1.1.0. All
  22 are now told as an error.

**Speed**

Repositories on GitHub over HTTPS with nothing new, median of 15 runs, in milliseconds, 1.1.0 and 1.2.0
run in turn:

| Command, repositories | Mac, 1.1.0 | Mac, 1.2.0 | Windows, 1.1.0 | Windows, 1.2.0 | Raspberry Pi 5, 1.1.0 | Raspberry Pi 5, 1.2.0 |
|---|---:|---:|---:|---:|---:|---:|
| `gwz fetch`, 1 | 306 | 263 | 259 | 268 | 255 | 277 |
| `gwz fetch`, 16 | 365 | 291 | 313 | 316 | 290 | 305 |
| `gwz fetch`, 32 | 410 | 335 | 374 | 354 | 361 | 351 |
| `gwz pull`, 32 | 921 | 697 | 1,321 | 1,297 | 1,208 | 967 |

**A file with your settings**

The first command that reaches a server over HTTPS or HTTP writes `~/.gwz.conf/config`, in the
format of Git's configuration, if there is none. It holds two choices about signing in, with a
comment on each. gwz does not change it afterwards. See [Settings](Settings.md), which also lists
what gwz reads about sign-in, certificates and proxies.

**What may need a change on your side**

- **A proxy that is set and was ignored is now used.** If it does not lead to your server, name the
  server in `no_proxy`. A SOCKS proxy is not supported: a command that would need it fails.
- **Servers with old encryption are refused**, and the message says so. gwz needs TLS 1.3, or
  TLS 1.2 with a modern cipher.
- **`git://` addresses are refused**: nobody can tell who answers there. For `http://`
  there is a warning, once for each server.
- **A certificate must name its host in `subjectAltName`.** On macOS and Linux, one with the name only
  in the common name is refused.
- **`GIT_SSL_CAINFO` or `SSL_CERT_FILE` with a file that is gone** fails every HTTPS command, and the
  message names the variable. Up to 1.1.0 it was ignored in most cases.
- **On Windows, a user name and password are sent with Basic only.** Up to 1.1.0 they
  were also used for NTLM and Digest. If your server takes no Basic, only the account that you are signed
  in to Windows with can be used.
- **On Windows, if a server refuses that account**, gwz stops and says so. To have the credential helper
  asked instead, set `https.refusedWindowsSession` to `askHelper` in your settings.
- **A redirect to an address without encryption** is followed on the same host, but no password is sent there.
- **A status such as 500 or 502 is `RemoteProtocolError`**, no longer `GitCommandFailed`.

**As before**

- On Windows, any server that asks for NTLM or Negotiate is offered the account that you are signed in with.
- Other `http.*` settings of Git are not read, among them `http.sslVerify`, `http.sslCAInfo`,
  `http.extraHeader`, `http.cookieFile` and client certificates. Nor are `.netrc` and proxy scripts (PAC).
- Two commands do not share connections.

**For those who build on gwz**

- Building needs no OpenSSL any more. GWZ's libgit2 is built without its network clients.
- `gwz-core` no longer has `without_credential_helpers` and `CredentialHelperPolicy`, and
  `ending_process_with` takes a closure without arguments.
- A `Git2Backend` has the terminal only if it is lent one, with `for_operation`. Up to 1.1.0 each made
  its own, and two that ran `git commit` at the same moment could stop each other.
- The connector is the crate [`gwz-http`](https://crates.io/crates/gwz-http).

**Known limits**

- Signing in with the Windows account was tested with NTLM on one machine. Kerberos, a company's domain and
  Microsoft's own servers were not.
- A push to a server that reports nothing afterwards arrives, but is told as failed, as before.
- If a proxy cannot be reached, other repositories on the same server are taken for unreachable too, for about 5
  seconds, even if they use another proxy.
- Not tested: Pageant 0.76 and older, and SSH agents that ask for each use.

## 1.1.0: SSH connections are shared

1.1.0 (2026-12-26) replaces the way gwz reaches SSH remotes. HTTPS works as in 1.0.23,
except for the changes to credential helpers and redirects below.

**Speed**

Repositories on one host now share SSH connections within a command, and the
default for `--max-per-host` goes from 8 to 32. With 32 small repositories on
GitHub, from a Mac over the internet, in seconds:

| Command | 1.0.23, its default of 8 | 1.1.0, limit 8 | 1.1.0, its default of 32 |
|---|---:|---:|---:|
| `gwz pull`, nothing new | 17.3 | 6.1 | 2.8 |
| `gwz fetch` | 8.7 | 3.6 | 2.0 |

With no more repositories than the limit, each has a connection of its own, and
nothing is shared. A server that runs on Windows always gets a connection for
each repository. Two commands do not share connections: each signs in for itself.

**SSH keys and sign-in**

- **`--identity KEY.pub` selects one key of your SSH agent.** No other key is
  tried. This is how to choose a key that has a passphrase.
- **RSA, ECDSA and Ed25519 key files all work on Windows**, in OpenSSH, PEM and
  PKCS#8 form.
- **A refused sign-in says what was offered**: the kind and fingerprint of each
  key, and whether the server refused it or the agent did not sign.
- **A slow sign-in no longer fails.** The server has twice `--ssh-timeout` for
  each answer, 18 seconds by default. A server with too many connections is
  tried again, twice.
- **A host that is not in `known_hosts` and one whose key has changed** now have
  a message each. The first names the `ssh` command to run once.
- A host key that `known_hosts` marks `@revoked` is refused, even if another
  line lists it.
- As before, gwz runs no `ssh` and does not read `~/.ssh/config`.

**What may need a change on your side**

- **Up to 32 connections to one host at a time**, up from 8, also over HTTPS. An
  SSH server with the usual settings of `sshd` may turn some away for a moment;
  gwz tries those again by itself. This was not timed against a small server of
  one's own; if yours is slower with it, use `--max-per-host 8`.
- **Network errors have codes of their own**: `RemoteUnreachable`,
  `RemoteTimedOut`, `ConnectionLost`, `SignInRefused`, `ServerIdentityRefused`,
  `RemoteProtocolError` and `RemoteBusy`. `RemoteRejected` now means only that
  the server, or gwz, declined the operation. If a script tests for
  `RemoteRejected` or `GitCommandFailed`, add the new codes. Exit codes are the
  same. A client older than 1.1.0 cannot read an answer that has a new code.
- **SSH servers that offer only CBC ciphers are refused**, with a message that
  says so. `sshd` has not offered them by itself since 2014.
- **DSA keys are refused** with a message. They did not work before either.
- **Credential helpers are asked as `git` asks them.** Every configured helper is
  asked, in order. System settings and `GIT_CONFIG_GLOBAL` count. `git` must be
  on the `PATH`. A `[credential "https://host"]` section no longer applies to an
  address with a port: name the port in it. A helper has 5 minutes to answer, and
  one that asks on the terminal is ended.
- **`http.followRedirects = false` holds for every call to a remote**, not only
  for listing its refs.
- On Windows, `~/` in `--identity` means `HOME` if that is set.
- With `--verbose` there is one line for each remote, with the connections
  opened and used again. In JSON, each call has a `connection` object.

**Ctrl-C**

- During `gwz commit` and `gwz tag` it ends the running `git` with its hook or
  signer. gwz then says which repositories are already committed and what to run
  next.
- While gwz works over SSH it stops the work and reports what is done.
- In `gwz forall` it goes to the running command, and no other one is started.
- Hooks, signers and the pager now have the terminal to themselves.

**License**

gwz, `gwz-core` and `gwz-py` are now under the GPL, **version 2 or later**
(`GPL-2.0-or-later`); before, it was version 2 only. The new SSH library is under
the Apache License 2.0, which goes with version 3, so the downloads and wheels as
a whole come under version 3. They hold both texts.

**Python driver (`gwz-py` 1.1.0)**

- It reaches SSH remotes in the same way, with the same speed.
- A `*_stream` call that fails gives the code and message of the error, for
  example `remote_unreachable`, instead of `internal_error`.
- `client.bridge.cancel()` and a cancelled asyncio call stop commands that work
  with remotes, without ending the Python process.

**Known limits**

- The program is about 5 MB larger, 20 MB on macOS.
- A port that nobody listens on takes longer to report: about 9 seconds on
  Windows and 3 elsewhere, because gwz tries three times.
- On Windows, an HTTP or HTTPS server that accepts a connection and then says
  nothing can hold gwz until you press Ctrl-C, as before. `--ssh-timeout` does
  not reach it.
- As in 1.0.23, a malformed redirect over HTTP can end gwz with a crash in
  libgit2. No password is sent.
- Not tested: Pageant 0.76 and older, and agents that ask for each use, such as
  1Password, KeePassXC and security keys.

If SSH fails for you in 1.1.0 and worked before, go back to 1.0.23 and please
report it.

## 1.0.23: security fix for saved passwords

1.0.23 (2026-12-26) is a security release on 1.0.22. **Update now.** It adds no
command or flag, and holds only this fix.

**What was wrong**

When a server asks for a user name and password, gwz gets them from your Git
credential helper. It could ask the helper about one host and send the answer to
another. Someone who gets you to clone or fetch from an address, for example in
a workspace that you got from them, could receive a password or token that you
saved for another host, such as GitHub. This happened in three ways:

- **An address made for the purpose**, or a server that sends gwz on to one.
- **A server addressed by its IP number** instead of a name. It could be sent a
  password saved for another host, without anyone meaning harm.
- **A redirect to another host.** On Windows gwz asked about the old host and
  sent the answer to the new one. On macOS and Linux a password already sent to
  the old host could go along.

The same could happen with an SSH server that takes only passwords. SSH keys
were not at risk.

**Every release before 1.0.23 is affected**, the 0.x ones and `gwz-py` included.
This was seen in 1.0.22 and 0.14.0 on macOS. That the other releases, Linux and
Windows have it too, and that on Windows the sign-in of your session could go
along with a redirect, was found by reading the code.

**What you should do**

- Update `gwz`, and `gwz-py` if you use it.
- If you ever ran one of these releases on a workspace or an address from someone
  you do not trust, or on a server addressed by its IP number, replace the
  passwords and tokens in your credential helper.
- If you keep an older gwz to finish a merge that it started, use it only with
  servers that you trust.

**What changes**

- A credential helper is asked only about the host that the remote's address
  names, after your `insteadOf` rules, and its answer goes only there. A user
  name and password written in the address go to no other host either.
- **A private repository behind a redirect to another host is refused**, with
  "the address leads to another host". Set the new address with `git remote
  set-url`, or use it when you clone. A public one still works, as does a
  redirect on the same host. On Windows a public one is refused too if the old
  address is on your own machine, in the intranet or a trusted site, because
  Windows could sign in there as you.
- An HTTP address whose host can be read in more than one way is refused before
  anything is sent: one with `%`, `?`, `#` or a backslash in its host, with an IP
  number that is not four plain decimal numbers, such as `127.1` or one with a
  leading zero, or with a bare `?` or `#` in the user name or password. Write
  those two as `%3F` and `%23`.
- Where the host cannot be told for certain, no helper is asked, and the message
  says so.
- For a server addressed by its IP number, the helper is now told the address
  and port. If it has nothing saved for them, sign in there once with `git` to
  save it.

**Known fault:** as in earlier releases, a malformed redirect can end gwz with a
crash in libgit2. No password is sent. A few that 1.0.22 reported as an error now
do so too.

## 1.0.22: pulls that keep going, and clearer failures

1.0.22 (2026-12-25) is a patch release on 1.0.21. It adds no command or flag. It fixes how
gwz behaves when something goes wrong in one repository of many.

**Pull**

- **One failing member no longer hides what the others did.** Once a pull has
  checked every repository and starts to move them, it attempts each one, and
  writes the lock for those that moved. It reports every failure, says
  `Partial` or `Failed`, and exits 1. 1.0.21 stopped at the first failure and
  left members on new commits that the lock did not record.

**Remotes and sign-in**

- **`gwz tag` pushes, fetches and lists remote tags in parallel**, within the
  same limits as `gwz pull` (`--jobs`, `--max-per-host`). Deleting remote tags
  is still one repository at a time.
- **The SSH timeout defaults to 9 seconds**, up from 3. GitHub sometimes takes
  longer than 3 to sign you in, which showed up as a false authentication
  failure. A host that does not answer now takes longer to report;
  `--ssh-timeout` still sets it.
- **A credential helper is asked once** per connection. One whose answer the
  server refused could be asked again many times.
- **`gwz fetch` checks the SSH key you chose** before it contacts any remote,
  as pull and push do.
- An unknown name given to `--remote` is reported as a missing remote.
- **Windows:** gwz refuses an `SSH_AUTH_SOCK` set by Git Bash, which it cannot
  use, and says what to do. A build that lacks the ECDH key exchanges (see
  1.0.21) says which variable to set when a host turns it away.

**Errors and events**

- A line that Git cannot read in a configuration file is reported by file and
  line number. Its text, which can hold a proxy password, is no longer shown.
- Paths that are not valid Unicode are refused. Before, gwz altered them.
- A large file in a repository's history no longer stops the check that
  `gwz local dispose` makes before it deletes a lane.
- `gwz merge --remote NAME` accepts a member that only the receiving workspace
  has, and leaves it as it is.
- In JSON output, `errors` lists each failed or refused member once when the
  result is `Partial`, `Failed` or `Rejected`, and events arrive in the order of
  their sequence numbers.

**Python driver (`gwz-py` 1.0.22)**

- Waiting for a result no longer freezes other Python threads or an asyncio
  event loop.
- A failed call reports its own error from `operation_result`.
- A `request_id` used again returns the new operation's result; one that is
  still running is refused.
- Progress events arrive at most once per member every 100 ms, as in the
  command line. `progress_min_interval_ms=0` delivers all of them.
- A request you build yourself must name the caller's directory. The driver no
  longer falls back to the process's own; `Client` fills it in.

Known limits:

- As before, a file that another program creates in the way in the moment an
  update runs is not protected: on macOS and Windows, one created inside a
  tracked directory that the update turns into a file can be deleted.
- A remote that redirects to another host works only if both accept the same
  credential from the helper, as with `git` itself.

## 1.0.21: SSH works again on Windows

1.0.21 (2026-12-09) is a patch release on 1.0.20. It changes no command, flag
or output format.

GitHub and other Git hosts now accept only modern SSH key exchanges:
`curve25519-sha256`, `ecdh-sha2-nistp256/384/521` and the post-quantum hybrids.
The diffie-hellman-group key exchanges are gone. On Windows, gwz 1.0.20 and
earlier offered only those diffie-hellman-group methods, so every SSH fetch,
pull and push from Windows failed with "Unable to exchange encryption keys".
macOS and Linux were not affected.

The Windows build of 1.0.21 enables the ECDH key exchanges
(`ecdh-sha2-nistp256/384/521`), which these hosts still accept:

- **The Windows release binaries are fixed.** Install 1.0.21 with the
  PowerShell installer or from the release zip.
- **Windows 10 or later is required** for these key exchanges.
- **`cargo install gwz` on Windows needs one environment variable.** The
  setting is build configuration that the crates.io package does not carry, so
  set it before installing:
  `CFLAGS_x86_64_pc_windows_msvc=-DLIBSSH2_ECDSA_WINCNG`.
- **A rare single failure is still possible.** The Windows SSH library still
  ends about one key exchange in a hundred on its own side. Running the command
  again succeeds.

The Python driver (`gwz-py` 1.0.21) is built the same way.

## 1.0.20: `gwz init DIR`, `forall` runs every target, and searching a workspace

1.0.20 (2026-11-28) is a patch release on 1.0.19. It changes what two commands do,
and the instructions gwz writes for agents.

- **`gwz init DIR` creates the workspace in `DIR`**, creating the directory
  when it does not exist, as `git init DIR` does. In 1.0.19 `gwz init foo`
  read `foo` as a source URL: it turned the current directory into the
  workspace and registered a member `foo`. Run from a large directory it could
  hang (macOS) or fail with "path too long" (Windows), and it left a workspace
  behind, so a later `gwz init` below it refused with NestedWorkspace.
  - The first operand is still a source when it is a URL (`scheme://...`,
    `file:...` or `[user@]host:path`) or an existing local Git repository or
    file, so `gwz init git@github.com:org/app.git` and `gwz init ../app` work as
    before. Every later operand is a source: `gwz init DIR URL...` creates the
    workspace in `DIR` with those members.
  - A directory operand cannot be combined with `--root`.
  - If an earlier `gwz init NAME` left a workspace in a parent directory, remove
    that directory's `.git`, `.gwz/`, `gwz.conf/` and `AGENTS_GWZ.md` (check
    first that it holds nothing else of yours).
- **`gwz forall` runs every selected target**, then lists the failures in its
  closing `N/M failed: ...` line. In 1.0.19 it stopped at the first target
  whose command exited non-zero unless `--partial` was given, so `gwz forall --
  git grep X` stopped at the first repository with no match. **This changes
  behaviour:** a script that relied on the stop needs the new
  `--abort-on-error`, whose summary also says how many targets did not run.
  `--partial` is still accepted and changes nothing for `forall`; it cannot be
  combined with `--abort-on-error`.
- **`AGENTS_GWZ.md` tells agents how to search a workspace.** Tools that honour
  git ignore rules (`rg`, `fd`, `ag`) skip every member from the workspace
  root and report no matches. The managed file now says not to search with
  `rg` from the root and gives the command that covers the root and every
  member:

  ```sh
  gwz --target @all forall -- git grep -n -I 'pattern'
  ```

  Run `gwz init --update` in an existing workspace to refresh the file.
- gwz-cli's tests pass on Windows (85 had failed there), and its CI now runs
  them on Windows for every hotfix and release.

## 1.0.19: gwz pull past untracked files, and no partial pulls

1.0.19 (2026-11-04) is a patch release on 1.0.18. It changes no command or
flag. Only `gwz pull` behaves differently, as described here.

In 1.0.18 any untracked file in the root or a member made `gwz pull` refuse
with "uncommitted changes", even a file the update never touched, and
`--force` did not help. Worse, the root was fast-forwarded before the members
were checked, so a member refusal left the root on the new commit with staged
`gwz.conf` edits that blocked every later pull until they were restored by
hand.

1.0.19, in every integrating sync mode (ff-only, merge, rebase,
driver-selected):

- **Untracked and ignored files the update does not touch never block**, in
  the root or in any member, as with `git pull`.
- **Anything in the update's way refuses the pull before anything changes.**
  The message names the paths (the first ten, then the count). Move or delete
  them and run the pull again. "In the way" means a file, directory (an empty
  one too) or symlink at a path the update adds, at a parent of one, or inside
  a directory the update turns into a file, untracked or ignored, including
  case variants wherever the filesystem treats them as the same name (macOS
  and Windows, accented letters included). Pull deletes and overwrites nothing
  of its own, so `--force` does not change this. Where git would quietly
  overwrite an ignored file at an incoming path, gwz refuses instead; that is
  deliberate.
- `--sync rebase` also refuses when something is in the way of what a replayed
  local commit writes.
- **No partial pulls from a refusal.** Every repository, root included, is
  checked before any of them changes; a refused pull leaves the workspace as
  it was, apart from fetched objects. A tracked file renamed only by case
  upstream still pulls.
- Changes to tracked files still refuse, with or without `--force`.
  `--sync reset` and fetch-only are unchanged.
- `--dry-run` reports the refusal it would make.
- A member the pulled root registers but that is not materialized yet is
  reported with a hint to run `gwz materialize`.

Known limits: a file created inside a tracked directory that the update turns
into a file, in the moment between the last check and the update, can still
be removed on macOS and Windows (fixed in 1.0.22); and a tracked directory spelled differently
by letter case on disk can refuse a pull that git completes.

## 1.0.18: root pushes no longer fail on objects a member lacks

1.0.18 (2026-10-27) is a patch release on 1.0.17. It changes no command,
flag or output format other than the refusal text described here.

Before it records a member commit in the root, `gwz push` proves that the
commit is available at the member's remote. In 1.0.17 that proof walked
history from the commits the remote advertises. When the remote advertised a
commit the local member had never fetched, the walk failed with a Git
"object not found" error and the root push stopped, even when the member was
fully published.

1.0.18 checks which objects the member actually holds before it walks:

- **A proof that can succeed still succeeds.** A member commit reachable from
  an advertised branch or tag the member holds is proven as before, including
  through a pushed annotated tag.
- **An object the member lacks proves nothing.** gwz no longer fails on it,
  and it never counts as evidence that the commit is published.
- **A refusal names a remedy that can work.** When fetching could bring the
  locked commit in, the message says to fetch the member's advertised history
  and retry. Otherwise, and if a retry is still refused, it says to publish the
  member by pushing a branch, or to run `gwz push --check-remotes`.

A root push is never allowed to record a member commit the remote does not
have; 1.0.18 only replaces the failure with a proof or a clear refusal.

The Python driver (`gwz-py` 1.0.18) embeds the same fix.

## 1.0.17: `gwz fetch`, and lanes that dispose clean

1.0.17 (2026-09-18) adds one read-only network verb and finishes the lane
disposal clean-up that 1.0.14 and 1.0.16 began.

### `gwz fetch`

`gwz fetch` contacts every selected repository's configured remote, updates
that repository's remote-tracking refs, and prints one row each: the tracking
ref before and after, how far the current branch is ahead of and behind it, or
`new <after>` for a tracking ref that did not exist before, or `updated`,
`no change`, `no upstream`, `failed`. Plain `gwz fetch` covers `@root` plus the
configured members, and the selectors are `gwz push`'s. It answers "what moved
upstream while I was working?" across the whole workspace in one pass, without
changing a file.

```text
$ gwz fetch
status: Partial
@root      .         no change         (origin/main, +2 -0)
mem_core   gwz-core  90ef552..330a174  (origin/main, +0 -3)
mem_cli    gwz-cli   no change         (origin/main, +0 -0)
mem_local  local     no upstream
mem_priv   private   failed            RemoteRejected: member 'mem_priv' at 'private': failed to connect to 127.0.0.1: Connection refused
```

What it never does:

- **It never integrates.** No merge, no rebase, no fast-forward, no reset: no
  branch, no `HEAD`, no index, no working-tree file. Use `gwz pull` to
  integrate what a fetch showed you.
- **It never writes workspace artifacts.** No lock, no manifest, no boundary
  sync. Because of that it still runs while a coordinated merge is open,
  unlike `pull` and `push`.
- **It never prunes.**
- **It never skips the network, with one exception: `--dry-run`.** There is no
  `--check-remotes` and no "unchanged since the last fetch" short-circuit as
  there is on `gwz push`: a fetch that does not connect has answered nothing.
  `--dry-run` is not git's. `git fetch --dry-run` contacts the remote and
  declines to write; `gwz --dry-run fetch` contacts no remote at all, resolving
  the selection and printing the planned rows.

A planned row carries a token of its own, so it can never be read as an answer:

```text
$ gwz --dry-run fetch
status: Noop
@root      .         would contact origin
mem_core   gwz-core  would contact origin
mem_cli    gwz-cli   would contact origin
mem_local  local     no upstream
mem_priv   private   would contact origin
```

`would contact <remote>` is `"result": "Planned"` in the machine output, and no
live fetch prints either. `no change` and `Unchanged` keep their one meaning:
the repository was contacted and its tracking ref did not move. A repository
with no fetch remote is still `no upstream` under `--dry-run`, because that
answer needs no network.

Exit codes follow `gwz push`, with one difference worth knowing: `no change`
means contacted-and-answered rather than skipped, so a run in which one remote
failed and every other repository read cleanly exits `1`, because the report is
incomplete, even though nothing moved.

| Exit | Meaning |
| --- | --- |
| `0` | every selected repository answered |
| `1` | some answered and some failed; the report is incomplete |
| `2` | every selected repository was refused before the network, so nothing was contacted |

Exit `2` is the whole-batch refusal, for example `--remote <name>` naming a
remote no selected repository has; a refusal before there is a selection (no
workspace, an unknown member id) is a typed error and exits `1` as on every
verb. A dry run shares these codes with the live run it rehearses, and refuses
a `--remote` name a repository lacks just as the live run does.

The global `--remote <name>` selects the remote each selected repository
contacts, and `--json` carries the rows under `fetch_repos`.

**Not offered yet.** This release is the verb and nothing more. `--prune`,
`--tags`, per-remote selection and multi-remote fetch for a member that has
more than one remote are all planned and none is implemented; this note does
not say when. See [`gwz fetch`](commands/fetch.md).

### Lane disposal: an integrated lane needs no waiver

`gwz local dispose <name>` now succeeds, with no `--force` and no operator
comparison, on a lane whose work the surviving family already holds, even one
that was built in. Disposal compares the lane against the family, and against
the record the clone wrote of what it copied, so the caches, ignored user data
and stash and reflog entries a verbatim copy inherits are reported without
refusing. What refuses is what only the lane holds.

A refusal sorts what it found into four categories, printing each with its
count and with a description of what it holds, the empty ones included. Most
entries are paths; a protected root is described by its object id and the head
or ref that reaches it:

- **regenerable**: a tool made it and the same tool remakes it. Never refuses.
- **unchanged copy**: the clone copied it, the lane has not touched it, and a
  surviving member still holds it. Never refuses.
- **changed copy**: the clone copied it and it is not the family's any more.
  Refuses.
- **unique to the lane**: the lane alone holds it, including any protected
  root no single surviving family repository preserves whole. Refuses.

The refusal then prints the exact `--force <hazard,...>` command that waives
exactly what it found, and names nothing more: a lane whose only refusing entry
is dirt is offered `--force dirty` even when the same report lists regenerable
entries and unchanged copies beside it.

**Regenerable is recognised by marker and by shape, never by a directory's
name.** A directory holding a `CACHEDIR.TAG` that begins with the Cache
Directory Tagging Specification's signature line; a `__pycache__/` holding
nothing but `.pyc` and `.pyo` files; an `*.egg-info/` holding a `PKG-INFO`; a
`bazel-*` or `razel-*` symlink whose target lies outside the workspace; a file
ending `.so`, `.pyd` or `.dylib` inside a worktree; and an untagged build
directory proved by its tool's own markers (cargo's `.rustc_info.json`, a
`debug/.fingerprint` beside a `debug/deps`, a `pyvenv.cfg`). A `target` with no
cargo marker in it is not regenerable, and neither is anything a probe cannot
read. Recognition does not consult the copy record, so a cache the lane rebuilt
or created from nothing is still a cache.

**A forced deletion now reports what it was actually forced past**, not the
names you typed. A waiver that covered a refusing entry is listed after
`forced past:`; a waiver you named that covered nothing is listed after
`unused waiver:`, so an over-broad `--force` says so in its own report.

The four categories and the exact waiver command shipped in 1.0.16 with
`regenerable` always empty. 1.0.17 fills it. See
[Local Clones](LocalClones.md) and [`gwz local`](commands/local.md).

### Catching up: 1.0.14 and 1.0.16

No release notes were written for 1.0.14 (2026-09-18) or 1.0.16
(2026-09-18). What they carried:

- **Claude Code worktree hooks.** `gwz hook claude-code worktree-create` gives
  a Claude Code session started with `--worktree` a lane, a local clone of the
  whole workspace, instead of the `git worktree` Claude Code would have made,
  which in a GWZ workspace has no members. `gwz hook claude-code
  worktree-remove` disposes that lane through `gwz local dispose`, with GWZ's
  own refusals intact and never `--force` or `--keep`. `gwz hook claude-code
  setup` prints or writes the settings block (`--project`, `--project --local`
  or `--user`, with `--write`) and `--remove` takes it back out, changing no
  byte outside the block. Outside a GWZ workspace the same hooks make and
  remove the plain worktree Claude Code would have made, so the block can live
  in user-level settings without changing other projects. See
  [Claude Code](ClaudeCode.md) and [`gwz hook`](commands/hook.md).
- **`--owner <token>` and `--wait <secs>` on the family verbs.** `gwz local
  clone --owner <token>` records an opaque caller token, up to 128 bytes of
  `[A-Za-z0-9._:-]`, on the new member row, in the same index write that
  reserves the row. It never changes afterwards, `gwz local list` reports it,
  and GWZ never interprets it: it is the caller's identity for the caller's own
  reuse decisions. `--wait <secs>` makes a busy family lock retry until the
  deadline instead of refusing `Busy` at once, on every family verb and on
  `gwz merge --remote <name>`; a wait that wins rereads the index before
  acting.
- **Family index schema v2.** Recording an owner needs a place to put it, so
  the index carries `gwz.local-family/v2`: v1 plus the optional per-row
  `owner`. A 1.0.14 or later gwz reads a v1 index unchanged and writes v2 on
  its first write of any kind, a create, a dispose, a `--keep` or a family
  merge. Going the other way is a refusal rather than a downgrade: an older gwz
  refuses a v2 index as a whole, and its refusal names no gwz version at all.
  On 1.0.13 it reads ``gwz: ManifestInvalid: ... .gwz/local-family.yml is
  malformed: `schema: gwz.local-family/v2` is not `gwz.local-family/v1` (format
  version 1); this file is not in a format this store reads``. That line is
  derived from the 1.0.13 source
  (`v1.0.13:crates/family-store/src/format.rs:37-42`), not from a run on this
  machine. It calls the file malformed, which it is not, and offers no remedy;
  the remedy is to upgrade. **Once a 1.0.14 or later gwz has written a
  workspace's family index, every gwz used on that workspace must be 1.0.14 or
  later.**
- **Lane disposal clean-up, Phase 1.** `gwz local clone` records what it
  copied per repository, and `gwz local dispose` uses that record so an
  unchanged copy the family still holds is reported instead of refusing. Where
  no record exists, because the lane came from an older gwz or was copied
  outside gwz, dispose makes the comparison against the family itself. The
  identical-copy witness settled `unpreserved-history` for a merged lane: a
  copy the surviving family holds object for object is not a loss. 1.0.16
  completed the phase with the four-category refusal and the exact waiver
  command described above.
- **`gwz ls` says why a listed member is not on disk.** A member the lock
  records but that is absent is still listed, rather than quietly hidden, with
  `materialized: false` and a human note: `(private, skipped)` for the
  quiet-clone case, `recorded in the lock but absent on disk` for any other.
  Members the lock never materialized are unchanged, omitted unless
  `--unmaterialized` and carrying no note. Read `materialized`, not the note,
  to decide anything. See [`gwz ls`](commands/ls.md).

## 1.0.4: the 1.0 line ships

1.0.4 (2026-09-08) is the first published release of the 1.0 series — the
1.0.0 release candidates and 1.0.2/1.0.3 were pre-publication and packaging
iterations from the same morning. If you are upgrading from 0.14 or earlier,
read this section together with the lane-recovery notes below.

The 1.0 series delivers the **local clone family** (`gwz local`): a verbatim,
isolated second copy of the whole workspace — its own repositories, its own
runtime state, its own merges — created with `gwz local clone NAME`, integrated
back by name with `gwz merge --remote NAME`, and disposable only when its
history provably survives elsewhere. See [Local Clones](LocalClones.md) for the
lane workflow and [measured disk/speed data](LocalClones.md#disk-space-and-copy-speed)
(on reflink filesystems, ten whole-workspace lanes cost ~20.5 MiB; on ext4 the
same ten cost ~537 MiB as ordinary copies).

Release verification for 1.0.4 (2026-09-08) covered install, workspace clone,
local clone, detach, and delete on Linux ARM64 and Windows x86_64, alongside
the release pipeline's own gates.

## 1.0.0: lane recovery

This release makes the ordinary lane cycle work with one default merge:

```sh
gwz local clone A
# Work and use gwz add / gwz commit in A.
gwz merge --remote A
gwz local dispose A
```

- **Merge selection changes:** ordinary and family merges include the workspace
  root and active members by default. To merge members only, use
  `gwz --target @all --no-target @root merge`. An explicit partial merge can
  leave root history unpreserved and prevent lane disposal.
- Untouched clones can be disposed despite a regenerated configuration marker.
  Only freshly verified generated bytes are discounted; actual edits and unique
  history remain protected. The marker can still appear modified in status.
- Network publication captures source refs before transfers and withholds the
  root if selected member publication fails or locked dependencies cannot be
  proved available. Earlier member pushes may already have succeeded; repair
  the reported failure and retry.
- SSH file selection is explicit through `--identity PATH` or
  `--remote-identity NAME=PATH`, without agent fallback for the selected file.
  Exact selection of an encrypted key inside an agent remains unsupported.
- Only verbatim local clones are supported. `--clean`, `--bare`, `--from`, and
  their branch option remain refused, as do family pull/push. Use the receiving
  workspace's `merge --remote NAME` to integrate a lane.

Windows publication and fresh-lock verification, Windows/Linux lane lifecycles,
and Linux ARM64 ext4 operation have focused acceptance evidence. XFS supports
space-efficient CoW copies; ext4 uses independent ordinary copies. See
[Local Clones](LocalClones.md#disk-space-and-copy-speed) for measured scope.

The older open-merge upgrade restriction below still applies.

## Upgrading To 0.14.0

**Close any open coordinated merge before you upgrade.** GWZ 0.14 has one merge
implementation, and it cannot act on a merge record written by 0.13.x or
earlier. On 0.13.x, run `gwz merge --status`, then finish the merge with
`gwz merge --continue` or undo it with `gwz merge --abort`. Only then install
0.14.

If a pre-0.14 merge is still open after the upgrade, GWZ says so and stops.
Every merge verb, and every command a merge blocks, refuses with one sentence:

```text
gwz: OpenOperation: this is a pre-0.14 merge; use gwz 0.13.0 (the last release before 0.14) to continue or abort
```

`--status`, `--continue` and `--abort` all refuse alike, so the usual
open-merge advice does not apply and is deliberately not printed. Nothing is
wrong with the record and nothing needs repairing: reinstall a 0.13.x build,
close the merge with it, and return to 0.14. There is no conversion step and no
in-place upgrade for an open record.

Merges that were already closed are unaffected. Archived records still project
read-only through `gwz merge --status <merge-id>`, and `gwz merge --gc` never
deletes an archive it cannot read.

Starting a merge is otherwise unchanged. Ordinary, `--ff-only`,
custom-message and `--no-ff` starts now all write the same coordinated merge
record, so status, continue, abort and recovery behave identically whichever
way a merge was started.

## Compatibility Notes

Behaviour a consumer of GWZ's output or metadata has to account for. Every
note here describes **released** behaviour: the log, merge, anchor-directory
and `gwz.conf/` notes below all shipped across the 0.10 to 1.0 releases.
Unreleased work is described in the version section it will ship in, not here.

- `gwz log` adds one newest-first history across the workspace root and selected
  member repositories, with coordinated-marker and conservative heuristic
  coalescing, revision/snapshot/lock ranges, six filters, compact and full human
  rendering, and the dedicated `gwz.log/v0` JSON/JSONL record schema. The
  Python API and `gwz-py log` expose the same records and rendering contract.
- Structural workspace commands refuse uncommitted hand edits to `gwz.conf/`
  (the machine-managed manifest and lock). The refusal names the sanctioned
  `gwz repo` verbs and the acceptance path (`gwz init --update --force`);
  states produced by git itself — clone, pull, branch switch — reconcile
  silently, and read-only/list commands never gate. Workspace bootstrap also
  emits a machine-managed banner on `gwz.yml`, records digests in
  `gwz.conf/markers/conf-integrity.yml`, and writes or merges a
  `.claude/settings.json` deny rule (`Edit(/gwz.conf/**)`) for agent sessions
  started at the workspace root.
- A checked-artifact private anchor directory holding a foreign,
  non-canonical retired-anchor rendering (for example
  `.ca1-anchor-retired-007`) now refuses operations on that family until the
  foreign file is removed; such names were previously adopted silently. The
  canonical rendering is unpadded (`.ca1-anchor-retired-7`).
- First-class merge JSON and JSONL include the complete current merge-response
  key set, including finalization progress. Structured errors include
  `target_kind` and retain member id/path context even for whole-operation
  preflight failures. Durable record compatibility errors also include typed
  `record_context` rather than encoding merge id, schema/version, required
  wave, or legacy mode only in prose. Consumers must tolerate additive keys within these versioned envelopes.
- Merge status rows expose durable pending-action reconciliation as
  `NotStarted`, `ExpectedConflict`, `CompletedExactly`, or `Ambiguous`.
  Ambiguity is also reported as dedicated structured drift and remains
  mutation-blocking.
- Merge and `pull --sync merge` reject source and target commits with unrelated
  histories, matching Git porcelain. GWZ does not implicitly allow unrelated
  histories.
- While a coordinated merge is open, the accepted workspace lock remains the
  exact pre-merge baseline. Clean, conflicted, failed, and unattempted outcomes
  are retained in the local durable operation record rather than published as
  a partial composition.
- Merge commits use the quoted default message
  `Merge '<source>' into '<target-branch>'`, or the body supplied with `-m`,
  with mandatory `GWZ-Merge-ID` and `GWZ-Operation-ID` identity lines. The
  exact final message is frozen before mutation and survives restart and
  conflict resolution. A request that creates a commit supplies its
  author/committer identity when present; otherwise the target repository
  identity is used.
- Coordinated merge start, dry-run, status, continue, and safe abort are
  available together. Successful changed merges publish a checked root
  composition commit; interrupted finalization resumes idempotently.
  Recovery must not substitute raw `git merge --abort` for the coordinated
  operation.

## Install Latest

macOS or Linux:

```sh
curl --proto '=https' --tlsv1.2 -LsSf \
  https://github.com/owebeeone/gwz-cli/releases/latest/download/gwz-installer.sh | sh
```

Windows PowerShell:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -Command "iex (irm https://github.com/owebeeone/gwz-cli/releases/latest/download/gwz-installer.ps1)"
```

## Install A Pinned Version

Replace `latest` with a concrete tag:

```text
https://github.com/owebeeone/gwz-cli/releases/download/v0.9.0/gwz-installer.sh
https://github.com/owebeeone/gwz-cli/releases/download/v0.9.0/gwz-installer.ps1
```

## Verify Assets

Release assets are checksummed and have GitHub artifact attestations. For
stronger verification:

1. Download the release archive and checksum file.
2. Compare the archive SHA-256 with the checksum.
3. Verify the GitHub artifact attestation.
4. Run `gwz --version`.
5. Run `gwz --help`.

## Smoke Test A Unix Installer

```sh
tmp="$(mktemp -d)"

curl --proto '=https' --tlsv1.2 -LsSf \
  https://github.com/owebeeone/gwz-cli/releases/latest/download/gwz-installer.sh \
  -o "${tmp}/gwz-installer.sh"

GWZ_UNMANAGED_INSTALL="${tmp}/bin" \
GWZ_NO_MODIFY_PATH=1 \
sh "${tmp}/gwz-installer.sh"

"${tmp}/bin/gwz" --version
"${tmp}/bin/gwz" --help
```

## Smoke Test A Windows Installer

```powershell
$ErrorActionPreference = "Stop"

$tmp = Join-Path $env:TEMP "gwz-test-$([guid]::NewGuid())"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null

$installer = Join-Path $tmp "gwz-installer.ps1"
Invoke-WebRequest `
  "https://github.com/owebeeone/gwz-cli/releases/latest/download/gwz-installer.ps1" `
  -OutFile $installer

$env:GWZ_UNMANAGED_INSTALL = Join-Path $tmp "bin"
$env:GWZ_NO_MODIFY_PATH = "1"

Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass
& $installer

$exe = Join-Path $env:GWZ_UNMANAGED_INSTALL "gwz.exe"
& $exe --version
& $exe --help
```

## Local Release Checks

From the development workspace:

```sh
cargo fmt --check
cargo test
cargo run -q -p gwz -- --help
python scripts/generate_cli_reference.py --check
```

When changing command docs, inspect the generated reference and spot-check
command help for the affected commands:

```sh
cargo run -q -p gwz -- help status
cargo run -q -p gwz -- help tag
```

`scripts/release.py` runs the generated CLI reference check by default before it
commits the release worktree. If the release must proceed while docs are being
reconciled separately, pass `--no-doc-check`; otherwise update the reference
with:

```sh
python scripts/generate_cli_reference.py --write
```
