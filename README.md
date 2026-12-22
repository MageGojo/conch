# Conch

**English** · [简体中文](README.zh-CN.md) · [Downloads](https://github.com/MageGojo/conch/releases) · [Desktop guide](desktop/README.md) · [Build](docs/BUILD.md) · [MIT](LICENSE)

[![Test](https://github.com/MageGojo/conch/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/MageGojo/conch/actions/workflows/test.yml)

Conch is a native SSH client and command-line workspace for macOS, Windows and Linux. Open a shell, inspect the host and transfer files in one window. The desktop app and the `r-shell` CLI use the same Rust core and saved connections.

![Conch SSH workspace with server metrics on the left, a terminal and a local command draft above the remote file browser](docs/gui/screenshots/terminal-workspace.png)

The screenshot shows a live session on a disposable test server. `du -sh src` is still a draft. **A new installation has no saved hosts and starts neither MCP nor ACP.** The examples and screenshots use demo data.

## Get started

**Desktop:** Choose a package for your system from [Releases](https://github.com/MageGojo/conch/releases). On macOS, extract the desktop ZIP and move Conch to Applications. On Windows, use the desktop installer or extract the entire portable ZIP. Assets vary by release. This guide describes `main`; build from source for the UI shown here if the published package differs.

**From source:** Install stable Rust, Go 1.26 or later and the [platform build tools](docs/BUILD.md). Go builds the bundled server programs even for a CLI-only build. The desktop UI is compiled into the executable; it requires neither a browser nor a Node.js runtime.

```sh
git clone https://github.com/MageGojo/conch.git
cd conch
cargo run --locked -p conch-desktop
```

For the CLI, run `cargo build --locked --release -p r-shell`, then `./target/release/r-shell --help`. On Windows the binary is `target\release\r-shell.exe`. The examples below assume `r-shell` is on your PATH.

## Your first session

1. In **Connections**, select **Add connection** (添加连接). Choose SSH, enter the host and username, then select password, private key or SSH agent. Verify the host fingerprint with the administrator.
2. Select **Connect**. Click the upper terminal for direct input, including password prompts, shell completion and full-screen programs.
3. Click the field below the shell to edit a command locally. **Enter** sends the complete line once. **Esc** returns to the shell without sending the draft. Each session keeps its own draft.
4. Use **Files** in the lower dock to select a remote directory. Drop files or folders, check the target and item count, then confirm. Drag the divider to resize the dock or use the arrow to collapse it.

| Grouped connections | Live dashboard |
| --- | --- |
| [![Searchable SSH and FTPS connection groups](docs/gui/screenshots/conch-connections.png)](docs/gui/screenshots/conch-connections.png) | [![Draggable local and remote nodes with session status and a minimap](docs/gui/screenshots/connection-dashboard.png)](docs/gui/screenshots/connection-dashboard.png) |
| Search across hosts and groups. Right-click to move a connection or rename a group. | Switch between sessions and all hosts. Drag nodes to save their positions locally. |

Use **Command blocks** when you want separate results, exit codes and timings. A block that changes the working directory updates the file pane. Conch does not parse interactive keystrokes to infer directory changes. See the [desktop guide](desktop/README.md) for the file manager, monitoring, shortcuts and approvals.

## CLI examples

Replace `dev.example.test` and `demo` with a host and account you control. This example uses an existing SSH agent. Use a saved connection ID instead of a name if names repeat.

```sh
r-shell connections add --name dev --host dev.example.test --username demo --auth agent
r-shell connections list --json
r-shell exec -c dev --json uname -s
r-shell stats -c dev --json
r-shell shell -c dev
```

```sh
r-shell ls -c dev --json /home/demo/app
r-shell upload -c dev ./demo.txt /home/demo/app/demo.txt
r-shell download -c dev /home/demo/app/demo.txt ./copy.txt
r-shell git -c dev refs --remote team/project.git
```

| Task | Command or behavior |
| --- | --- |
| Import OpenSSH profiles | Preview with `r-shell connections import-openssh ~/.ssh/config`. Review the entries before repeating with `--approve` and the returned digest. |
| Move large files | SSH transfers support `--resume`. The partial file's prefix is checked before continuing. |
| Use Git | Provide a repository path, not a URL with credentials. Local Git is required. Clone, pull and push require `--confirm`. |
| Forward a port | `r-shell forward -c dev --listen 8080 --destination 127.0.0.1 --destination-port 80` listens on the local loopback interface. Stop with Ctrl+C. |
| Access this computer | `r-shell office --help` describes a temporary key-only OpenSSH listener for the current account. This is shell and file access, not screen sharing. |
| Manage an Android device | Select ADB for an already authorized device. The desktop packages bundle adb; a source build can use a local installation. |

### Server components over SSH

SFTP and Git profiles use SSH credentials. FTP and explicit FTPS profiles are file-only; prefer FTPS for a network connection. If a Linux host lacks a service, check it from a saved SSH profile:

```sh
r-shell service -c dev ssh
r-shell service -c dev sftp --check
r-shell service -c dev git --repo project.git --check
r-shell service -c dev ftp --check
```

The first command previews connection instructions locally. The checks contact the server but do not install anything. Review the plan and use its exact installation or removal command. Conch can upload a single bundled Linux x86-64 or ARM64 executable over SSH without a package repository or sudo. It does not install SSH itself.

SFTP and Git run on demand over SSH. The temporary FTP bridge requires a non-root account, uses a separate password and shares only `~/Conch-FTP`. Uninstalling a verified component preserves user files and repositories. See [requirements and cleanup](docs/SECURITY_SCOPE.md).

## Connect an external AI client

Conch exposes tools to a client you choose. It does not start a model. **Selecting a connection is not authorization.** MCP and ACP have separate permissions and credentials.

**Desktop:** Select the allowed connections, choose **Persistent** (长期) and start each service once. Configure the client with the MCP HTTP token or ACP adapter settings. Conch restores the same grant at launch. Pause keeps the credential, while **Revoke** invalidates it. For temporary access choose 15, 30 or 60 minutes. Existing temporary credentials cannot be recovered after the old process exits.

- **MCP:** For a local client that launches a stdio server, use the example below. It grants access to the saved `dev` profile for 30 minutes without enabling command execution or writes. For Streamable HTTP, configure a separate `CONCH_MCP_TOKEN` through your secret manager. The default endpoint is `http://127.0.0.1:9123/mcp`.
- **ACP:** In the desktop ACP tab, select and authorize a connection, start ACP and copy the adapter configuration into the trusted client. It launches `r-shell acp --stdio` or the packaged adapter. Keep this configuration private. Try `/connections`, then `/open <id>` and `/stats <session_id>`.

```json
{
  "mcpServers": {
    "conch": {
      "command": "r-shell",
      "args": ["mcp", "--stdio", "--client", "local", "--allow", "dev", "--minutes", "30"]
    }
  }
}
```

[Review permissions and activity](desktop/README.md#external-clients) before enabling file access, commands or connection management.

## Local data and upgrades

The workspace uses SQLite and the system credential store. Existing `workspace.json` files can be read before migration. **Back up the original and keep the OS credential store** before the first edit or `r-shell connections migrate`. Copying the database alone does not transfer passwords. Never publish recovery exports, service tokens, private keys or screenshots of personal hosts.

[Storage, migration and access controls](docs/SECURITY_SCOPE.md) · [Build and packaging scripts](scripts/README.md) · [CI checks](.github/workflows/test.yml) · [Report an issue](https://github.com/MageGojo/conch/issues)
