# Conch

**English** · [简体中文](README.zh-CN.md)

Conch is an SSH client written in Rust. A single `r-shell` binary manages saved
connections, runs remote commands, opens an interactive shell, transfers files
over SFTP, and prints a quick system snapshot.

It also ships an optional MCP server, so AI assistants (Cursor, Claude, and other
MCP clients) can work on your servers through one persistent SSH session instead
of spawning a fresh `ssh` process on every step.

There's a desktop app too — a NSH 0.10 TSX UI with GPUI Kit Fast on top of the same Rust core — with a
tabbed terminal, file browser, and live monitoring.

<p align="center">
  <a href="https://github.com/MageGojo/conch/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/MageGojo/conch?label=download&sort=semver"></a>
  <a href="https://github.com/MageGojo/conch/actions/workflows/release.yml"><img alt="Release builds" src="https://img.shields.io/github/actions/workflow/status/MageGojo/conch/release.yml?label=release%20build"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-blue">
  <img alt="Language" src="https://img.shields.io/badge/built%20with-Rust-orange?logo=rust">
  <a href="#license"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-green"></a>
</p>

## Screenshots

<p align="center">
  <img src="docs/gui/screenshots/conch-connections.png" alt="Conch connections dashboard" width="900"><br>
  <em>Connections dashboard — saved hosts grouped by folder, with a built-in local monitor card.</em>
</p>

<p align="center">
  <img src="docs/gui/screenshots/conch-command-blocks.png" alt="Conch command-block terminal" width="900"><br>
  <em>Command-block terminal — each command and its output is its own block, with exit code, timing, and a working directory that persists across blocks.</em>
</p>

<p align="center">
  <img src="docs/gui/screenshots/conch-monitor.png" alt="Conch live monitoring" width="900"><br>
  <em>Live monitoring — CPU, memory, disks, and network with real-time charts.</em>
</p>

## Contents

- [Screenshots](#screenshots)
- [Features](#features)
- [Install](#install)
- [Quick start](#quick-start)
- [Commands](#commands)
- [MCP server](#mcp-server)
- [Authentication](#authentication)
- [Configuration](#configuration)
- [Security](#security)
- [Development](#development)
- [Project layout](#project-layout)
- [License](#license)

## Features

| Command | Description |
| --- | --- |
| `connections` | Add, list, update, and remove saved hosts |
| `exec` | Run a single command on a remote host |
| `shell` | Open an interactive PTY shell |
| `ls` | List a remote directory |
| `upload` / `download` | Transfer files via SFTP, FTP or explicit FTPS |
| `git` | Access Git repositories through saved SSH connections |
| `service` | Show connection commands or provision a selected server component over SSH |
| `stats` | One-shot CPU / memory / disk / network snapshot |
| `mcp` | Start the local MCP server |

The desktop and CLI share saved SSH and ADB profiles. Listings prefer structured SFTP. Statistics use platform-specific collectors. The desktop includes a live connection graph, command blocks and interactive PTY mode. Use `r-shell forward` for loopback port forwards and `r-shell office` for explicitly authorized OpenSSH access to this computer. See [access and recovery](docs/SECURITY_SCOPE.md).

### Dashboard and file delivery

Connections shows grouped cards beside the icon rail. Click a group header to fold its cards in place, or expand and collapse all groups together. Clearing search restores the previous folds. The optional dashboard fills the workspace. Drag nodes to remember their positions, pan the grid or use the minimap. Right-click a group to create, rename or delete it. Deleting a group moves its connections into Ungrouped.

Open **Terminal** to start an interactive shell. A narrow host and resource panel stays on the left. The right side has session tabs, a terminal and a resizable **Files / Commands** dock. Use the directory tree or edit the path to browse. Drop files or folders into a remote directory, review the target, then confirm the upload. Open the full file manager from the dock’s **…** button or a connection card; Files is no longer a separate navigation item.

SFTP and Git presets use SSH authentication. For file-only connections, prefer explicit FTPS to unencrypted FTP. Git requires the system Git client. The remote is a server repository path, not a credential-bearing URL.

```sh
r-shell connections add --protocol ftps --name files --host example.invalid --username deploy
r-shell ls -c files --json
r-shell git -c <SSH_ID> refs --remote team/project.git
r-shell git -c <SSH_ID> push --local <ABSOLUTE_REPO> --remote team/project.git --branch main --confirm
```

### Server components and connection commands

Right-click a host or open the services panel from Files or Git. Command previews are local. **Check** uses an existing saved SSH login. Already usable services are not reinstalled. Review the endpoint and exact plan before confirming. These examples do not install anything:

```bash
r-shell service -c YOUR_PROFILE ssh
r-shell service -c YOUR_PROFILE sftp --check
r-shell service -c YOUR_PROFILE git --repo project.git --check
r-shell service -c YOUR_PROFILE ftp --check
```

Both clients embed standalone v2 SFTP, FTP and Git servers for Linux x86-64 and ARM64. Confirm the plan or run its `--install PLAN_SHA256` command to upload just that binary over SSH. No remote package downloads or sudo. Standard SSH shell utilities and an executable home directory are required. SFTP and Git run on demand. Existing system services are not replaced. Creating a bare Git repository is a separate action.

**Uninstall** removes only the verified component. The CLI prints an equivalent `--uninstall PLAN_SHA256` command after a check. Repositories and files (including `~/Conch-FTP`) are preserved.

For a temporary FTP session, run `r-shell service -c YOUR_PROFILE ftp --start` with an unprivileged SSH profile. Set a new session password at the prompt. Connect to loopback port 2121 as `conch` from a passive FTP client. Ctrl+C closes the bridge, not the transferred files. See [scope and cleanup](docs/SECURITY_SCOPE.md).

## Install

### Desktop app

Prebuilt desktop builds are on the
[releases page](https://github.com/MageGojo/conch/releases/latest). The runtime
is bundled, so there's nothing else to install.

| Platform | File |
| --- | --- |
| Windows x64 (installer) | `Conch-windows-x64-setup.exe` |
| Windows x64 (portable) | `Conch-windows-x64.zip` |
| macOS | `Conch-macos.zip` |

The builds aren't code-signed yet. On macOS, right-click `Conch.app` → **Open**
the first time; on Windows, choose **More info → Run anyway** if SmartScreen warns.

### CLI

| Platform | File |
| --- | --- |
| macOS (Apple Silicon) | `r-shell-macos-apple-silicon.dmg` |
| macOS (Intel) | `r-shell-macos-intel.dmg` |
| Windows x64 | `r-shell-windows-x64-installer.exe` |

On macOS, mount the DMG and copy the binary onto your `PATH`:

```bash
sudo cp /Volumes/Conch/r-shell /usr/local/bin/r-shell
sudo chmod +x /usr/local/bin/r-shell
xattr -dr com.apple.quarantine /usr/local/bin/r-shell   # clear Gatekeeper quarantine
r-shell --version
```

On Windows, run the installer (it adds `r-shell` to your `PATH`) and open a new
terminal.

### From source

You need Rust and Cargo ([rustup.rs](https://rustup.rs)) and Go 1.26+ on the build machine. No OpenSSL or libssh is
required — Conch uses the pure-Rust `russh` stack.

```bash
git clone https://github.com/MageGojo/conch.git
cd conch
cargo build --locked --release -p r-shell
sudo install -m 0755 target/release/r-shell /usr/local/bin/r-shell
```

Or run it straight from Cargo without installing:

```bash
cargo run --manifest-path cli/Cargo.toml -- <command> [options]
```

## Quick start

```bash
# save a connection
r-shell connections add --name prod --host 203.0.113.10 --username deploy \
  --auth publickey --key-path ~/.ssh/id_ed25519

# use it
r-shell connections list
r-shell exec -c prod -- uptime
r-shell shell -c prod
r-shell upload   -c prod ./app.tar.gz /tmp/app.tar.gz
r-shell download -c prod /tmp/app.tar.gz ./app-copy.tar.gz
```

Every command that talks to a host takes a target: either a saved connection
(`-c <id|name>`) or inline details. If a password is needed but not given, you're
prompted for it (input isn't echoed).

Common target flags (`exec`, `shell`, `ls`, `upload`, `download`, `stats`):

| Flag | Alias | Description | Default |
| --- | --- | --- | --- |
| `--connection <id\|name>` | `-c` | Use a saved connection | — |
| `--host <host>` | | Ad-hoc host (IP or hostname) | — |
| `--user <user>` | `-u` | Ad-hoc SSH username | — |
| `--port <port>` | `-p` | Ad-hoc SSH port | `22` |
| `--password <pw>` | | Ad-hoc password (prefer the prompt) | — |
| `--key-path <path>` | | Private key path | — |
| `--passphrase <pp>` | | Passphrase for an encrypted key | — |
| `--insecure` | | Skip host-key verification | `false` |

## Commands

Run `r-shell --help` or `r-shell <command> --help` for the full list of options.

### connections

Saved connections use SQLite and the OS credential store (see [Configuration](#configuration)).

```bash
r-shell connections list [--json]

r-shell connections add \
  --name prod --host 203.0.113.10 --username deploy --port 22 \
  --auth publickey --key-path ~/.ssh/id_ed25519 \
  --folder Work --description "Production web server"

r-shell connections update <id> --port 2222 --folder Staging
r-shell connections remove <id>
```

Required flags: `--name`, `--host`, `--username`. `--auth` is `password` or
`publickey` (default `password`); `--port` defaults to `22`; `--folder` defaults
to `All Connections`. `update` takes a connection id plus any of the same flags.

### exec

Runs one command and prints its output. Arguments after `--` form a remote shell command. Use `--json` for both streams and the completion status.

```bash
r-shell exec -c prod -- uname -a
r-shell exec -c prod -- "ls -la /var/www && df -h"
r-shell exec --host 203.0.113.10 --user deploy -- systemctl status nginx
```

### shell

A full interactive PTY in raw mode (vim, htop, less, …). Press `Ctrl-]` to
force-quit the local loop if a session hangs.

```bash
r-shell shell -c prod
```

### ls

```bash
r-shell ls -c prod /var/log
r-shell ls -c prod /var/log --json
r-shell ls -c prod              # defaults to the home directory
```

Columns: kind (`DIR`/`FILE`/`LNK`), permissions, size, modified time, name.


### upload / download

Single-file transfers over SFTP, FTP or explicit FTPS. Resume is available for SFTP.

```bash
r-shell upload   -c prod ./local.tar.gz /tmp/remote.tar.gz
r-shell download -c prod /tmp/remote.log ./local.log
```

### stats

Takes two quick samples and prints a snapshot; add `--json` for automation.

```bash
r-shell stats -c prod
```

```text
OS:      Linux 6.1.0
Uptime:  12d 4h 31m
CPU:     7.4%  (8 cores, load 0.42)
Memory:  61.2%  (4.9/7.8 GB)
Disk:    40.0%  (3.8/9.5 GB)
Network: down 1.5 KB/s  up 320 B/s
```

### mcp

## MCP server

Use the switch in the desktop status bar or the fixed MCP header to start and stop the local listener. Click the status label for pending approvals and the activity view. Expand a call to inspect a bounded request and response preview. Only the running desktop process holds these previews; the audit tab also shows metadata from independent CLI clients.

**ACP service** exposes Conch to an external [Agent Client Protocol v1](https://agentclientprotocol.com/protocol/v1/transports) client, not the other way around. On the ACP tab select a connection, add it to the grant, start the service and copy the temporary client configuration. In that client send `/connections`, `/open <id>`, then `/stats <session_id>`. The CLI adapter is `r-shell acp --stdio` with the desktop-issued `CONCH_ACP_TOKEN`. Do not put credentials on the command line.

Start an isolated read-only client with `r-shell mcp --stdio --client lab --allow <ID> --minutes 30`.
The default grant contains **no hosts**. Open a granted connection using `ssh_session_open`, then call `ssh_stats`. Optional `--read-root` scopes file browsing. Shell commands, writes and profile changes require additional flags and per-request local approval.

For HTTP, supply a high-entropy `CONCH_MCP_TOKEN` through a secret manager and configure the client to send it as a bearer token. Each listener has its own grant. The desktop creates an ephemeral token when started. Use `--stateless` for modern clients only. See [access and recovery](docs/SECURITY_SCOPE.md).

## Authentication

- **Password** — `--auth password` with `--password`, or omit it to be prompted
  at connect time.
- **Public key** — `--auth publickey` with `--key-path` (and `--passphrase` for
  an encrypted key). Paths starting with `~/` are expanded.

Host keys are verified against `~/.ssh/known_hosts` on a trust-on-first-use
basis. The first connection records the key; later connections must match. A
mismatch aborts the connection (a possible man-in-the-middle) until you remove
the offending line from `known_hosts`. `--insecure` skips the check entirely —
use it only for throwaway or local test hosts.

## Configuration

Legacy JSON is read in place. The first edit or `connections migrate` makes a verified encrypted archive and moves profiles to SQLite. Preserve your original credential store. Use `connections recover-original <NEW_FILE>` for exact legacy recovery.

| OS | Path |
| --- | --- |
| macOS | `~/Library/Application Support/r-shell/workspace.sqlite3` |
| Linux | `~/.local/share/r-shell/workspace.sqlite3` |
| Windows | `%LOCALAPPDATA%\r-shell\workspace.sqlite3` |

On Unix the file and its directory are created with owner-only permissions
(`0600` / `0700`).

## Security

- Host keys are verified against `known_hosts` (trust-on-first-use); a changed
  key aborts the connection unless `--insecure` is passed.
- Passwords, private keys, and passphrases are never printed or returned by MCP
  calls — list responses only expose `has_password` / `has_private_key_path`.
- Password prompts don't echo input.
- `workspace.sqlite3` is owner-only on Unix.
- The MCP server binds to localhost and rejects non-loopback `Host`/`Origin`
  (defeating DNS rebinding and cross-origin access).

## Development

Build the native desktop client with `cargo run --locked -p conch-desktop`.
The NSH TSX compiler is a Cargo build dependency. For both binaries and an
isolated crate cache, see the [build guide](docs/BUILD.md).
MCP supports stateless requests (2026-07-28) and the legacy initialization
handshake over stdio and Streamable HTTP.

The root `package.json` is a thin wrapper around Cargo:

```bash
pnpm dev      # cargo run -- --help
pnpm check    # cargo check
pnpm test     # cargo test
pnpm build    # cargo build
pnpm fmt      # cargo fmt
```

Or call Cargo directly with `--manifest-path cli/Cargo.toml`. Version bumps go
through `pnpm version:patch|minor|major`, which update `package.json`,
the three package manifests, `Cargo.lock`, and `CHANGELOG.md`.

## Project layout

```text
conch/
├── cli/         # r-shell: the CLI + MCP server (Rust)
├── core/        # shared SSH / MCP core library
├── desktop/     # desktop app (NSH 0.10 TSX UI with GPUI Kit Fast + Rust core)
├── packaging/   # macOS .dmg and Windows installer scripts
├── scripts/     # build, packaging and version helpers
└── .github/     # CI: tests and release builds
```

## License

MIT — see [LICENSE](LICENSE). Maintained by the team at
[ApiZero](https://apizero.cn/). Issues and pull requests are welcome on
[GitHub](https://github.com/MageGojo/conch).
