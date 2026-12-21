# Conch Desktop

Native SSH, SFTP, FTP/FTPS, Git and ADB workspace. Run `cargo run --locked -p conch-desktop` from the repository root.
The desktop uses NSH 0.10 TSX and GPUI Kit Fast. The Rust build bundles the TSX modules
and embeds them in the binary. No browser, Node runtime, or global NSH installation is required.

## Navigation

The **Connections** page opens with the saved host cards. Select a card to preview it, double-click to open its default service, or use its dedicated Connect, Files and Monitor actions. The five navigation items no longer include Files. The Connections page uses the full space beside the icon rail. Search hosts, addresses and groups in the top bar. Click any group heading to open or close its cards in place, or expand and collapse all groups together. Clearing search restores the previous folds. The card groups and the tree on other pages have independent expansion states.

**Choose connection** searches all saved profiles, even when a group is collapsed, a search is active or every server is offline. Picking a host on the home or MCP page selects it without granting access or opening an SSH connection. The terminal, files and monitor pickers open the corresponding view.

**Dashboard** is an optional full canvas. The list and local monitor are not shown beneath it. Return to the card list with the same toolbar control. Drag the computer or a server to save its position; drag the background to pan. Use the minimap, zoom and fit controls to locate distant nodes. Reset clears the saved layout only. Active links show flow, and dragging updates the connecting curves. The graph honors reduced motion.

Right-click a group to add a connection, create or rename a group, or remove it. Deleting a group moves the profiles into Ungrouped; it does not delete profiles or server files. The group chevron expands its members independently of filtering. Right-click a profile to move it without changing its connection ID.

SFTP and Git presets use SSH credentials; FTP and explicit FTPS are file-only profiles. Choose local files and save destinations from the file manager. Git uses the installed Git executable and the saved SSH connection for the remote repository. Clone, fast-forward pull and ordinary push require confirmation.

**Services & commands** opens from a saved connection's context menu or the Files and Git headers. Choose SFTP, FTP or Git and check the server. The app shows the architecture, size and checksum before uploading the selected server over SSH. One-click uninstall removes that managed program, not files, repositories or system services. The FTP bridge stays active after closing the dialog; reopen it to stop the session. Closing the app ends the bridge. A saved FTP or explicit FTPS profile shows client commands only; provisioning requires an SSH profile.

A gray preview is a saved selection, not a running session. The dashboard shows activity, file operations and forwarding controls. Leaving Connections stops its polling. The shell area accepts direct keystrokes; the command field below it waits for Enter. Neither uses command-block approval. See [access controls](../docs/SECURITY_SCOPE.md) for temporary OpenSSH hosting and MCP authorization.

Only the full file manager and Monitor use a collapsible connection tree. Terminal has a compact host panel instead. Settings and MCP/ACP keep the icon rail without the tree. The MCP and ACP pickers do not grant access just by selecting a profile.

**Terminal** opens an interactive PTY. Session tabs sit above the shell; host, process, network and disk details stay in the left column. Drag the divider to resize the **Files / Commands** dock, or use the arrow to fold it. Browse using the directory tree or path field. Drop files or folders on the remote file area to review the target before upload. For more operations, use **…** or a connection card. The local file pane only browses and copies paths. A directory change returned by a command block updates the listing; interactive keystrokes are never parsed for directory changes.
In the sidebar tree, a group header expands or collapses its connections without changing
the active tab. The arrow and list animate together and respect reduced motion.
Right-click a sidebar connection or a dashboard card to open its terminal, files or
monitor, edit the connection, copy its address, or refresh the list. Connected devices
also offer reconnect and disconnect. Removing a connection requires a second confirmation
and does not delete remote files. Right-clicking alone leaves the active tab unchanged.

Select the sun or moon in the Connections toolbar or the sidebar, or change Appearance in Settings. The choice is saved
locally, without changing the system appearance. The MCP page lists tools from the server
router even while the listener is stopped.

## MCP activity and ACP sessions

The bottom switch controls the current desktop MCP listener; the adjacent status opens the protocol page. Pending approvals stay visible even when service details are collapsed. The page header and Settings also have direct controls. Auto-start is a separate preference. Select a live row for its request and result preview. Clear removes the in-memory list, not audit history. The audit tab displays up to 100 metadata entries, including independent stdio processes.

**Inbound ACP service** implements the agent side of [ACP v1 over stdio](https://agentclientprotocol.com/protocol/v1/transports). Conch does not spawn a model, run a user-supplied agent executable, or forward its MCP grant. The desktop owns an independent, expiring grant and approval queue. Use **Select connection → Authorize → Start ACP → Copy configuration**. The external client launches the packaged executable with `--acp-stdio` or the CLI with `acp --stdio`. Supply the separate `CONCH_ACP_TOKEN` in the adapter environment.

After initialization and session creation, submit one text block in `session/prompt`. Commands: `/tools`, `/connections`, `/open <id>`, `/sessions`, `/stats <session_id>`, `/close <session_id>`. Other granted tools use a JSON text block such as `{"tool":"ssh_list_dir","arguments":{"session_id":"demo","path":"."}}`. Text is not evaluated as shell input. Results arrive as tool updates and streamed JSON text. Cancel a turn via `session/cancel`. Stopping or expiring the service invalidates the configuration.

## Terminal hints and confirmation

Click the bottom command field to edit locally. Enter sends the complete line once to the current shell. Tab completes from local suggestions, and the arrow keys recall saved commands. Each tab has its own in-memory draft, separate from command blocks. Switching focus does not submit a draft.

Click the terminal output or press Escape in the command field to type directly into the PTY. Use this area for password prompts, shell history, terminal programs and control keys. The bottom field displays plain text. The **Command blocks** toggle opens the separate workflow described below.

Type a command or search its purpose in Chinese. Click a suggestion or press Tab to fill
the line; Enter executes it. The terminal distinguishes Windows/PowerShell, macOS, Linux,
iOS and Android. A platform warning is advisory. If the shell lacks `ll`, that command gets
a temporary detailed listing without changing the remote profile. Click the shortened
working directory to copy its complete path. A failed connection can be retried separately;
commands are not replayed on reconnect.

- Up/Down recall this connection's recent commands or select an open suggestion.
  Ctrl+R opens frequent commands. Clear them from this menu, not with `clear`.
- Only successful, allowlisted commands are eligible for local storage (up to 60 per
  connection in `terminal-history.json`). Arguments can contain filenames. Prefix a
  command with a space to skip recording. No output is persisted by this feature.
- File browser deletion (including the folder trash button) and common shell deletion
  forms such as `rm -r`, `rmdir`, `find -delete` and `Remove-Item` require a separate
  confirmation for the displayed target. Esc cancels. A changed target or expired
  confirmation requires a fresh request. This desktop input check cannot see inside
  arbitrary aliases, scripts or dynamic code. It does not change CLI or MCP calls.

## Source and tests

- `ui/App.tsx` owns the shell. The six pages share navigation, controls, icons and color tokens.
- `ui/workspace.ts` owns selection, command sessions, refresh and settings state.
- `src/terminal/` provides platform detection, the Chinese guide, scoped history and
  confirmation. It uses shlex for shell words and strsim for spelling suggestions.
- `ui/CommandBar.tsx` presents suggestions; `ui/Feedback.tsx` handles errors and deletion.
- `build.rs` bundles local imports with the locked NSH compiler.
- `src/main.rs` opens the GPUI Kit Fast application; `src/bridge.rs` handles native calls.
- `cargo test --locked -p conch-desktop` checks the compiled TSX by dispatching NSH input
  events, including navigation, filtering, tool rows, tab reuse, theme switching and restoration.
- `rust/` is the previous bridge, excluded from the application.

See [build and recovery](../docs/BUILD.md).
