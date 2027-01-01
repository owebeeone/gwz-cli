# Settings

## Your Settings File

`~/.gwz.conf/config`, in your home folder, holds settings for `gwz` and `gwz-py`. It has the
format of Git's configuration. The first command that reaches a server over HTTPS or HTTP
writes it, with the value that each setting has and a comment on it. `gwz` never changes the
file after that. If it cannot be written, the same values hold without it.

Most settings are about what is done with your passwords and keys, so a workspace or a repository
that you clone cannot set them: only this file counts, and the files that it includes.

```sh
git config --file "$HOME/.gwz.conf/config" https.refusedWindowsSession askHelper
```

This works in PowerShell too. In `cmd.exe`, write `"%USERPROFILE%\.gwz.conf\config"`.

| Setting | Values | When there is no file |
|---|---|---|
| `https.refusedWindowsSession` | `stop`, `askHelper` | `stop` |
| `https.nameWithoutPassword` | `try`, `askHelper` | `askHelper` on Windows, `try` elsewhere |
| `core.process` | `inside`, `child` | `inside` |
| `core.cloneHosts` | `sameHost`, `any` | `sameHost` |
| `git.commits` | `auto`, `program` | `auto` |

Any other value of these fails the command with `InvalidRequest` before anything is sent or
committed. A setting that `gwz` does not know is passed over.

**`https.refusedWindowsSession`** is for a server that asks for your Windows account, refuses
it, and also takes a password. Many company servers do.

- `stop`: the command fails and says so. Put your user name in the address, as in
  `https://NAME@HOST/...`, to have the Git credential helper asked for that remote alone.
- `askHelper`: the Git credential helper is asked for a password, as `git` does.

`stop` keeps a password from being sent where your Windows account should have been enough. It
does not protect you from somebody between you and the server with a certificate that your machine
trusts: a server that asks only for a password gets the helper's answer with either value, as with
`git`.

**`https.nameWithoutPassword`** is for an address like `https://NAME@HOST/...`.

- `try`: the name is sent with an empty password first, as `git` does, because some servers
  take a token as the name. If it is refused, the helper is asked. That is one refused sign-in
  for each repository, and another for a push. A server that locks accounts counts them.
- `askHelper`: the helper is asked at once.

**`git.commits`** is for commits and tags.

- `auto`: `gwz` makes them itself where the result is exactly what `git` makes. Where a hook has to
  run, a signature is asked for, or the configuration has something else that only Git does, and
  for `commit -a`, it starts `git`. Without Git on your computer, those fail with the reason.
- `program`: `git` makes every commit and tag, as it did until gwz 1.4.

After a commit, `git` also packs a repository that has collected many single files. `gwz` does not, so
with `auto` run `git gc` in your repositories once in a while.

**`core.process`** and **`core.cloneHosts`** are about the next section.

## Two Processes

The part of `gwz` that works on your repositories is its core. It has no keys, passwords or
connections, and asks another part for what it needs from remotes.

- `core.process = inside`: both run in one process. This starts faster.
- `core.process = child`: in a command that reaches remotes, the core runs in a process of its own,
  a child of the `gwz` that you started. `--core-process child` does it for one command. Commands
  that reach no remote run in one process with either value.

With `gwz-py` the child is the same Python, with nothing but GWZ loaded. In a program that is not
run by a Python interpreter, as one made with PyInstaller or one that has Python built in, a call that
reaches remotes fails with `child` and says so.

The `gwz` that you started reads the workspace before the core does, and then gives the core only
what the command needs:

- only `gwz push`, `gwz tag --push` and `gwz tag --delete` with a remote can send anything to one,
  and not in a dry run;
- only the addresses of your workspace's remotes can be reached. A command that clones can reach
  other repositories too, on hosts that you or the workspace have named before. One that publishes
  the workspace can also list the branches of the members that it names;
- the key, the proxy and whether redirects are followed come from your own configuration,
  whatever the core asks for. If the two do not find the same for a repository that is new, the
  command fails. For one that is here, its own settings count, and only for exactly its address. They
  also count for a second clone of that address, whatever you have for its folder. A
  key, a proxy or a rule for redirects that should hold for a whole host in commands that clone
  belongs in your own file, for example as `http.<address>.proxy`;
- a new repository's `http` or `https` address may have a `?` or `#` only if the command or the
  workspace has named exactly that address.

With `core.cloneHosts = any`, a command that clones can reach any host that the workspace names,
also one that has just arrived with the clone. With `sameHost`, such a command fails and names the
host. Look at the addresses in `gwz.conf/gwz.yml` then: **the next command in that workspace, such as
`gwz materialize`, reaches them without a question**, because the workspace names them now. This
setting does nothing if the core is not in a process of its own.

What this does not do:

- Both processes run under your account, so it keeps the core from *using* your keys by mistake. It
  does not stop a program that wants to read your files. Hooks and filters of your repositories
  run in the core's process or below it, with your account as well.
- The core can change the files of the workspace, and the next command goes by what these name.
- The core knows a password or token that is written in the address of a remote or of a proxy, or in
  an environment variable. It does not get what a credential helper, an agent or a key file holds.
- If the `gwz` that you started is killed, or ended by a second Ctrl-C, the core can go on for up to one
  second.

A key file whose name is not UTF-8 cannot be used with `child`.

The two speak over two pipes, and nothing listens on the network. They have to be the same version;
`gwz` always starts its own program.

## Signing In Over HTTPS

Nothing is offered before the server asks. Then, in this order:

1. the user name and password in the remote's address, if it has them;
2. on Windows, the account that you are signed in with, **to any server that asks for it** with
   Negotiate or NTLM. It is not offered if the address has a password, or has a user name and the
   server also takes a password;
3. the Git credential helper, asked once in a command for each repository, and once more for a push.

A user name and password are sent with Basic only. A server that takes no Basic can be reached
with the Windows account only.

## Certificates And Encryption

`gwz` needs TLS 1.3, or TLS 1.2 with a modern cipher (GCM or ChaCha20 with an ephemeral key
exchange). There is no setting that turns older encryption on.

The system's certificates are trusted: the keychain on macOS, the certificate store on Windows,
and on Linux the places that OpenSSL uses. To trust the authority of a company too:

| Variable | What it does |
|---|---|
| `GIT_SSL_CAINFO` | The certificates in this file are trusted beside the system's. `git` trusts only this file |
| `SSL_CERT_FILE` | The same on macOS and Windows. On Linux it stands for the system's own file |
| `SSL_CERT_DIR` | On Linux only: these folders stand for all of the system's certificates |

If a file is named that is gone or holds no certificate, every HTTPS command fails and says which
variable names it. `http.sslCAInfo` and `http.sslVerify` of Git's configuration are not read.

A server's certificate must have its host name in `subjectAltName`. One with the name only in
the common name is refused on macOS and Linux.

## Proxies

The first of these that is set is used:

1. `remote.<name>.proxy`, `http.<url>.proxy` and `http.proxy` of Git's configuration;
2. the variables `https_proxy` for HTTPS, `http_proxy` for HTTP, and `all_proxy` for both. The
   first and the last may also be written in capitals;
3. on Windows, the proxy of the machine, which an administrator sets with `netsh winhttp`. The one
   on the page "Proxy" of the Windows settings is not read.

`no_proxy` names hosts that are reached without one, and an empty setting means none. A proxy may be
`http://` or `https://`, with a user name and password in its address; no credential helper is asked
for it. SOCKS proxies and automatic configuration (PAC) are not supported: a SOCKS proxy fails the
command, which never goes past it. `http.proxySSLCAInfo` is not read, and a command that would
need it fails and says so.

## Other Settings Of Git

`http.followRedirects=false` refuses redirects. Other `http.*` settings, such as
`http.extraHeader` and `http.cookieFile`, are not read.
