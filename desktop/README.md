# Conch Desktop

[Overview](../README.md) · [简体中文](../README.zh-CN.md) · [Build and packaging](../scripts/README.md) · [Access and migration](../docs/SECURITY_SCOPE.md)

Run `cargo run --locked -p conch-desktop` from the repository root. Conch opens **Connections** with an empty workspace on first use. The screens below use synthetic profiles and an isolated SSH host.

## Connections and dashboard

![Searchable groups with one active demo session](../docs/gui/screenshots/conch-connections.png)

- **Add connection** saves a profile. SSH, SFTP and Git use SSH authentication; the preset determines which view opens first. FTP and explicit FTPS are file-only. ADB requires device authorization.
- **Choose connection** searches even when a group is folded or filtered out. Selecting a host on the home page does not log in. Use a card action or double-click the card to open its default service.
- Right-click a group to add, rename or delete it. Deleting the group moves its profiles to **Ungrouped**. Right-click a host to edit, move, connect, disconnect or remove it.
- **Dashboard** replaces the cards with a canvas. Switch between current sessions and all hosts, filter forwards or errors, and drag the computer or a host. Positions are stored locally; resetting the layout does not remove connections.

![Connection canvas with one live route and inactive profiles](../docs/gui/screenshots/connection-dashboard.png)

## Terminal and files

![Dark terminal with host metrics and a resizable file dock](../docs/gui/screenshots/terminal-workspace.png)

The active tab determines which computer the resource column, terminal and file pane refer to. Use **+** to choose another connection. The command field and the interactive shell have separate input targets.

| Where you type | What happens |
| --- | --- |
| Upper terminal | Keystrokes go directly to the PTY. Use this for password prompts, shell history, Tab completion, Ctrl+C and interactive programs. Multiline paste requires confirmation. |
| Command field below the shell | Text is visible and stays local until Enter sends the whole line. Edit with the arrow keys, press Tab for local suggestions or Esc to return to the terminal. The draft stays with the current session. |
| Command blocks | Run commands separately with a working directory, result, status and elapsed time. Selecting a suggestion fills the field without executing it. |

Do not enter passwords in the visible command field. Neither PTY input path uses command-block deletion checks.

### Browse and transfer

1. Open **Files** below the terminal. Select a directory in the tree or enter an absolute path. A command block can update the directory; interactive shell input is not parsed for path changes.
2. Drop local files or folders onto the remote pane. Check the host, path, number of items and size before confirming. Hidden files are included. Symlinks and URLs are not imported. Completed items remain if a transfer stops.
3. Select a file to download it. Open **…** for the full manager, including rename and text editing. You can also open it from a connection card. The local terminal pane offers browsing and path copying only.

Drag the divider or use the arrow to resize or collapse the dock. **Commands** shows shortcuts for the current platform. The separate **Command blocks** button changes how commands run.

![Command results above the command shelf](../docs/gui/screenshots/conch-command-blocks.png)

In block mode, ↑/↓ navigate suggestions or recent commands, Tab fills a suggestion and Ctrl+R opens frequent commands. Only successful, eligible commands enter local history, up to 60 per connection. Prefix a command with a space to skip recording. This history does not contain command output.

The file manager and command blocks ask separately before recognized deletion operations. Changing the target invalidates the old confirmation. This check cannot inspect aliases or arbitrary scripts. If a connection drops, check the remote result before repeating a write.

### Monitoring

![Server resource monitor for an isolated Linux host](../docs/gui/screenshots/conch-monitor.png)

Sort the terminal's process table by CPU or memory. Hover over a shortened name to read it in full. **System information** opens the monitor for the selected host; **Local** shows the current computer without an SSH connection. Missing platform data may appear as a dash. Sampling time is not a network ping.

### Git, optional services and forwarding

Use **Git** on an SSH card to work with a repository path such as `team/project.git`. Conch uses the local Git executable. Pull is fast-forward only; syncing does not create commits for you.

Open **Services & commands** from a host's context menu. Preview commands offline, then check the SSH host. If a supported Linux host needs SFTP, FTP or Git, review the architecture and checksum before installing the selected binary. Uninstall removes the verified managed component, not your files. Stop active transfers first.

A **local forward** exposes a destination reachable from the SSH host on this computer's loopback address. **Remote office** in Settings works in the other direction: it starts a temporary OpenSSH listener for a client public key. Review the [network boundaries](../docs/SECURITY_SCOPE.md) before enabling either.

## External clients

Both services start off. A connection selected in a picker is not a grant. Choose the target, explicitly authorize it, select a duration and grant only the operations the client needs. A file root limits file tools, not arbitrary shell commands.

### MCP

![MCP grant editor with no authorized connections and the service stopped](../docs/gui/screenshots/mcp-permissions.png)

The bottom switch controls the current MCP listener. Startup behavior is a separate preference. Open the protocol page to see tools, respond to approvals and inspect a recent request or result. The in-memory preview and the persistent metadata audit are separate; clearing the preview does not delete audit records.

For a client that launches its own process, use `r-shell mcp --stdio` and pass explicit `--allow` targets. For desktop HTTP, authorize the selected connections, start the service and copy the access token into a trusted client. The CLI's separate stdio process retains its own limited grant.

### ACP

![Inbound ACP adapter setup before a client has been authorized](../docs/gui/screenshots/acp-adapter.png)

Choose **ACP service → Select connection → Authorize → Start ACP → Copy configuration**. The external client starts the adapter with `r-shell acp --stdio` or the packaged executable's `--acp-stdio` flag. Conch receives requests, does not launch a model and does not reuse the MCP grant. Never commit the copied configuration.

After session creation, send a supported instruction such as `/tools`, `/connections`, `/open <id>`, `/sessions`, `/stats <session_id>` or `/close <session_id>`. A structured request such as `{"tool":"ssh_sessions_list","arguments":{}}` invokes an authorized tool. Free-form text is not evaluated as a shell command.

### Persistent and temporary grants

**Persistent** (长期) is the default for a new desktop grant. MCP and ACP are configured separately. The first start saves the scope, connection bindings and token in the OS credential store. Automatic restore is enabled for that grant. Turning off automatic restore keeps the credentials. Pause also stops the listener; Resume starts it with the same credentials. **Revoke** stops access and removes the stored grant. Changing targets or replacing a client requires fresh authorization. An old temporary token cannot be carried across an upgrade.

For a one-off session choose **15**, **30** or **60** minutes. These credentials expire or are discarded when stopped. Neither type restores open SSH sessions or pending approvals, and both still require local confirmation for sensitive operations.

### SSH login diagnostics

A blank password field on an existing profile does not show the saved password. Leave it blank to keep the stored credential.

If the server presents a different host key, Conch shows a native confirmation with the host, port and both SHA-256 fingerprints **before** password authentication. Check the new fingerprint on the device or through another trusted channel. Cancel leaves the local record alone. Confirming starts a fresh handshake: only the exact key shown can replace the previous record. Conch then continues with the original login method. A second change or concurrent edit stops the update. No command is replayed.

### iPhone over USB

For an iOS profile on loopback, Conch starts `iproxy` on demand and stops its own forward on the last disconnect. The application also releases managed forwards when quitting. The helper must be installed locally; macOS searches common Homebrew directories as well as PATH. Nothing is installed on the phone.

- Profiles marked `ios` or `platform:ios` use device port 22 by default. Existing notes of the form `iproxy LOCAL→DEVICE` or `iproxy LOCAL:DEVICE` are recognized as numeric mappings. They are never executed.
- Optional tags: `usb-port:44` selects a different device port, `usb-udid:DEVICE_ID` picks one phone when several are attached, and `usb:off` leaves forwarding to an external tool. An occupied port is never taken over.
- A USB device must be accessible to the computer and running SSH on the selected device port. Detecting a USB cable does not prove that the device answered an SSH handshake.

## Code map

| Path | Responsibility |
| --- | --- |
| [ui/App.tsx](ui/App.tsx) and [ui/workspace.ts](ui/workspace.ts) | Navigation, selection, tabs and preferences |
| [ui/Interactive.tsx](ui/Interactive.tsx) and [src/interactive.rs](src/interactive.rs) | Input focus, PTY, scrollback and redraw notifications |
| [ui/DirectoryDock.tsx](ui/DirectoryDock.tsx) and [src/imports.rs](src/imports.rs) | File browser and confirmed imports |
| [src/bridge.rs](src/bridge.rs) | Desktop calls into the shared [Rust core](../core/src) |
| [build.rs](build.rs) | Compile the local NSH TSX interface into the app |

Run `cargo test --locked -p conch-desktop` for desktop regression tests. The former bridge in `desktop/rust/` is not part of the application workspace.
