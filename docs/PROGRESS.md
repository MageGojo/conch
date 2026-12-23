# Conch development checkpoints

## 2026-12-21 — connection foundation (integration in progress)

- Baseline: 86af932. Active modules are core, cli, desktop/src and desktop/ui. desktop/rust is an excluded former bridge. Do not replace pre-existing changes in either tree.
- Transactional workspace, system vault, encrypted recovery archive, UUID identifiers, unambiguous lookup and migration support are implemented in source. Legacy reads are non-migrating; migrate on first mutation or explicit connections migrate.
- Added structured execution, agent and gateway connections, loopback local forwarding, CLI ADB target dispatch, and a foreground OpenSSH office listener. No real service or workspace has been activated or migrated.
- Dependency resolution: russh 0.66.2 default features conflict with the desktop JS runtime's pinned RSA dependency. Explicit ring, ECDSA, Ed25519 and key decryption features currently resolve; RSA compatibility still needs a complete path.
- Combined validation pending after all changes. Dependency fetching is not build or test evidence.

## 2026-12-21 — desktop network controls (integration in progress)

- Added a native live connection topology, filters, activity counters, page overview and per-connection local forwards. Network activity snapshots do not redial or reset idle timers.
- OpenSSH LAN/VPN access has a separate user-confirmed settings panel. Closing the listener stops new logins; existing sessions need separate logout. No system daemon changes.
- Added mounted UI coverage for filters and the office panel. Combined validation still pending.

## 2026-12-21 — MCP grants (integration in progress)

- Added per-process/per-listener expiring grants and loopback HTTP bearer authentication. Stdio uses the launching process boundary. By default no target is granted; granting a saved ID alone permits resource snapshots, not general shell execution.
- File operations require a configured root. Command, write and connection-management calls require individual approval; the local desktop hosts an in-memory pending queue. Audit entries use aliases and omit command text.
- Added policy and transport cases; combined testing still pending. CLI HTTP clients now require CONCH_MCP_TOKEN; do not store access tokens in the repository.

## 2026-12-21 — file delivery (integration in progress)

- File copies use staging plus streaming; SSH resume checks the entire partial prefix before appending. Remote replacement prefers the OpenSSH POSIX rename extension. The CLI and desktop expose cancellation and progress without transporting file bytes through the UI.
- The in-memory file editor and MCP previews have a 4 MiB ceiling. ADB push/pull uses staging but does not claim resumable copies. Full validation pending.

## 2026-12-21 — terminal modes (integration in progress)

- Explicit interactive mode uses an SSH/ADB PTY or a local native PTY and a VT screen parser. Input goes to the shell, not through command block approvals or history. Each tab holds a generation token; a disconnected session does not replay keystrokes on reconnect.
- Added parser and mounted mode-switch regressions for the final combined run.

## 2026-12-21 — OpenSSH profile migration and dependency compatibility

- Added static Host profile preview and atomic import, pinning a digest through confirmation and resolving ProxyJump aliases to saved IDs. Unknown dynamic includes and command directives are rejected, not run.
- The desktop engine requires a legacy Cargo feature name. A small re-export adapter in vendor/rsa-compat maps the feature to the published 0.10.0 release commit, letting russh enable RSA keys on the same backend. Cargo resolution succeeded; compilation and end-to-end verification are pending.

## 2026-12-21 — integrated verification on macOS arm64

- Tested the b1889e5 source snapshot without unrelated changes: workspace formatting, all-target check and build, strict Clippy and Cargo tests passed. 26 desktop + 85 core + 2 integration tests passed, 6 ignored. With the existing local transport test the count is 114 passed. The pre-existing working-tree test has one formatting difference; it was intentionally left unchanged.
- Fixed an integration failure caused by the protocol macro generating a fresh router instead of the per-grant instance. MCP discovery and execution now share the same client scope. Fixed a separate issue where desktop Darwin hosts could be classified as mobile. Replaced a stale hardcoded UI tool count with catalog-backed assertions.
- Separate CLI processes saved 800 unique rows across 100 concurrent rounds. Legacy JSON round trips, secret redaction, migration rollback, corrupt-file protection and duplicate rejection passed with synthetic data.
- An isolated OpenSSH listener accepted SSH key authentication, including an encrypted RSA fixture. Verified exit code 7 with independent streams, temporary agent, jump host, local port forwarding, file replacement, verified upload/download resume, failed-prefix protection and cancellation. The office listener correctly disallowed onward forwarding; positive forwarding used a separate loopback-only fixture.
- CLI transfer RSS on local debug uploads was 22,708,224 bytes for 100 MiB and 23,347,200 bytes for 1 GiB; both destinations matched byte for byte. These are local measurements, not WAN throughput estimates.
- Verified MCP client rejection, scoped reads and symlink denial, structured sampling, session reuse and external removal, per-action local refusal and approval, and redacted audit entries. Test listeners were stopped. No physical devices, real connection settings, live keychain entries or external hosts were used.

## 2026-12-21 — connection navigation regression

- Reproduced on the previous macOS release in an isolated profile: the extra primary icon moved Terminal. The session-only view could be empty with saved profiles. Choosing a host returned to a group-filtered grid while the controls for changing the group remained hidden.
- Restored the original six-item rail and saved connection cards. The graph is a collapsed, opt-in panel in the same scroll view, not a new destination. The picker searches all saved profiles. Switching to Files, Monitor or Terminal keeps the requested destination; MCP selection alone grants nothing.
- Kept unrelated terminals open on disconnect, prevented stale errors and metrics when switching targets, and suppressed command/PTY input while choosing. Fixed misleading key-file errors and a larger synthetic mount overriding the startup volume on Darwin. Missing CPU and rate samples are not displayed as measured zeroes.
- Native-window check: isolated 11-profile launch, hidden sidebar, empty and active graph, picker, verified loopback SSH login, terminal, forwarding controls and return to zero active sessions. The old rail regression and the synthetic-volume test both failed before their fixes.
- macOS arm64: workspace tests 122 passed (including the pre-existing uncommitted case); clean source snapshot 121 passed, 6 ignored. Clean format, all-target check, strict Clippy, isolated store and MCP regression scripts passed. No external profile was used for the connection tests.

## 2026-12-21 — full connection canvas and file delivery

- The list remains the startup view. Opening the dashboard now replaces the content area, without a second local monitor or connection list. Both endpoints support dragging, animated curves, panning, zoom, overview and reset. Positions use stable connection IDs in a separate atomic sidecar. A local test moving two nodes and restarting with two loopback SSH sessions reproduced both positions and the unmoved peer. Changed pixels in the connector region were measured during the drag.
- The sidebar animates the group section and individual groups. Group names are stored even for empty groups. Membership is checked in the same transaction as group removal. Connections go to Ungrouped without changing IDs or vault slots. A stale menu regression was fixed by tying the retained scope to its page.
- Added direct SSH/SFTP, FTP and explicit FTPS file access, native file/destination pickers, and Git over saved SSH credentials. Validated the packaged CLI against local test servers: SFTP round trip and resume, FTP directory and binary round trip, no credential fallback after TLS refusal, and Git push, refs, clone, status, second push and fast-forward pull to temporary repositories. A trusted FTPS server and external production accounts were not used.
- Clean snapshot d78c6e6: format, check, strict Clippy and 130 workspace tests passed, 6 ignored. With pre-existing local edits, 131 passed. The isolated catalog and MCP wire checks passed. Test input fixtures, shell keys and synthetic servers are disposable; never enable test controls in the packaged application.

## 2026-12-21 — server components and connection commands

- Added local command previews from connection context menus, Files, Git and the service CLI. A probe never submits an installation. The endpoint, hop chain, service, repository and actions are rechecked before remote changes. A UI regression test caught a previous confirmation key carried into preview after switching tabs; only the install request now carries it.
- In a disposable Debian server on loopback, verified that a native SFTP subsystem skips installation, a missing subsystem uses the v1 launcher, and a missing server binary can be extracted to a private account directory. Verified APT installation of Git, separate bare-repository creation and refs. Tested FTP dependency installation and the private SSH bridge with a 190,723 byte upload, rename, listing, download, byte comparison and shutdown of all five loopback ports.
- The working tree passed 136 tests with 6 ignored, all-target check and strict Clippy. The committed snapshot passed formatting. Full working-tree formatting still reports an unrelated pre-existing change in native_backend.rs. Other Linux distributions, public FTP hosting and external production systems were not tested.

## 2026-12-21 — embedded SSH-delivered services v2

- Replaced package provisioning and script launchers with independent static SFTP, FTP and Git servers, cross-compiled for Linux arm64 and amd64. Both clients embed all six payloads. Deployment streams one selected binary over an SSH exec channel without SFTP. The executable checks its own digest, uses an exclusive per-service directory and owns its receipt. No remote interpreter, software source, daemon registration or privilege escalation.
- Verified an isolated arm64 Linux target with no default route, Git or Python and no SFTP subsystem: identity-bound plan checks, binary and receipt validation, SFTP round trips, passive FTP over SSH, Git init, refs, push, clone and fast-forward pull. An overwrite test exposed a raw extension channel still requesting the system subsystem; both the ordinary channel and POSIX rename now use the same selector. Two successive replacements (524288 and 524289 bytes) matched. Also verified opt-in deployment alongside native SFTP over a jump and return to native service after uninstall.
- Removing active FTP ended the foreground bridge and released five loopback ports. After independent uninstall of all three programs the uploaded data, bare repository ref and an unrelated file matched their original SHA-256. A conflicting receipt, stale and cross-service plans failed closed. No third-party server was used. amd64 validation covers static ELF checks and version execution, not end-to-end transfers on physical x86 hardware.
- 137 workspace tests passed including the existing local regression; 136 passed on the implementation snapshot 0f35af5, 6 ignored. Clean format, all-target check, strict Clippy and Go vet passed. This supersedes the v1 APT-based instructions.

## 2026-12-21 — inline card groups on Connections

- Removed the duplicate tree and sidebar toggle on Connections, including its canvas. The other pages retain the compact tree and its visibility preference. Group headings reveal their own cards vertically without filtering other groups or the graph. Search, grouped creation, context menus, the picker and theme switch remain available.
- The old UI failed the single-pane regression. The new desktop passed 41 tests including interrupted and reduced-motion reveals, independent search and tree states, complete group membership while filtering and virtualization after reopening a 2,001-member group. The last-row check uses the measured scroll limit rather than an offset outside the viewport content. Workspace: 139 passed, 6 ignored, all-target check and strict Clippy passed.
- Light desktop at 1250 points and dark desktop at 810 points were checked with isolated profiles. An isolated native event driver verified intermediate frames in both directions, independent groups, collapse-all and the group menu. The packaged app's startup view was checked separately without the driver.

## 2026-12-21 — persistent MCP controls, operation previews and ACP v1

- The previous interface removed its only runtime control when the service card was collapsed. The status bar, fixed protocol header and Settings now control the same desktop listener. Auto-start remains independent. Pending approvals are outside the collapsed card, with status badges on other pages.
- Desktop tool invocations have bounded in-memory previews, status, timestamp and latency. An isolated authenticated loopback call displayed the request and response for ssh_sessions_list. An invalid token produced no tool entry. A denied management action and metadata-only audit were verified in a private child process. No credentials or command bodies are added to the persistent audit schema.
- ACP v1 is a separate local stdio client. A disposable agent process exercised initialization, session setup, streaming, tool updates, unsupported-method errors, stale decisions, allow once, reject once, cancellation and stop. No third-party provider login, real model request, client filesystem capability or SSH grant handoff was exercised.
- Verification on macOS arm64: 147 workspace tests passed (45 desktop, 100 core, 2 integration), 6 ignored, including the original local regression case. All-target check, strict Clippy, formatting of touched Rust files, compatible and stateless MCP wire tests passed. The isolated native preview used a dynamically allocated loopback port; packaged code retains the desktop endpoint.

## 2026-12-21 — connection workbench and inbound ACP

- Settings and MCP/ACP have the icon rail only. Terminal connections from cards and the graph use a compact host and monitor column with the original terminal and a resizable remote browser. The independent terminal and full file manager remain reachable. Command-block working directories follow the selected session. PTY keystrokes are not interpreted as directory changes.
- Native file drops initially failed despite the component test passing. The implicit secondary window lacked the runtime's file-drop layer. Mounting the same UI on a visible inline AppView delivered native enter, pending and submit events. In a disposable SSH fixture a binary file plus nested folder containing a Unicode name and an empty folder were transferred and compared byte-for-byte. The temporary FTP test verified the same structure, contents and existing-name refusal.
- Replaced the outgoing ACP launcher with an incoming v1 agent. The CLI and packaged-app stdio adapters use an independent, expiring loopback grant. A local protocol driver exercised two sequences of nine adapter calls against the fixture, including successful reads, explicit denial, cancellation and a single approved command. No external model provider or production host was used. This supersedes the earlier ACP client section.
- Workspace tests: 150 passed (46 desktop, 102 core, 2 mobile), 6 ignored, including the original working changes. All-target check, strict Clippy and clean-snapshot formatting passed. Desktop input was exercised at 1250 and 810 points. Physical ADB and FTPS folder import remain untested.

## 2026-12-21 — terminal-first layout

- Local and remote terminal tabs open an interactive PTY by default. The compact resource column stays beside the shell and the resizable Files / Commands dock. Keep command blocks as an explicit mode. The main rail has no Files item; connection shortcuts and the dock still open the full manager. Theme tokens are unchanged.
- Session metadata includes process names (not arguments), transfer rates, sample duration and free disk space when available. The file pane has a directory tree, path navigation and sortable details; unavailable ownership or dates are not inferred.
- Native macOS checks used a separate build with window input instrumentation, a disposable loopback SSH/SFTP server and a synthetic profile. Checked the 1250-point light and 810-point dark layouts, navigation and collapse. File-drop enter, motion and submit need distinct render frames. A confirmed two-file upload matched both byte streams and retained an empty directory.
- Workspace tests passed (47 desktop, 102 core, 2 mobile; 6 ignored). Clean code snapshot: formatting, all-target check and Clippy with warnings denied passed. Live saved hosts, physical ADB hardware and FTP/FTPS transfers were not used in this layout check.

## 2026-12-21 — terminal process rows

- Keep process names on one line using NSH text style properties, with a full-name tooltip. Share numeric column widths between the header and values. The host column and theme are unchanged.
- Reproduced overlapping multiword names in a native component fixture. Verified ellipses for long Latin and Chinese names in 157- and 181-point tables in both themes, hover text and memory sorting. No saved host was used.

## 2026-12-21 — interactive PTY input and redraw latency

- Send committed key text, not the complete native field value. A quick sequence previously replayed earlier prefixes. Report paste separately, confirm multiline input, and coalesce pending input only while a write is in flight. The remote shell still controls echo.
- Replace 35/95 ms polling with per-session redraw hints to the opening view. An unread hint covers subsequent updates, including output in background tabs. Re-arm before reading, fetch on mount and cap continuous redraws to one request per 16 ms. Hints contain only the PTY token.
- Native macOS debug fixture, isolated loopback SSH PTY: three alternating runs of 12 spaced inputs per build. Median input dispatch to returned screen data was 56.03 ms before and 1.69 ms after; p95 was 97.26 ms and 2.58 ms. Correct prefixes rose from 3/36 to 36/36. Also exercised fast bursts, repeated characters and an IME commit. This does not measure physical display latency or WAN round trips.
- Release workspace tests: 153 passed, 6 ignored. All-target check and strict Clippy passed. The native fixture used a distinct package name to keep its bundle out of the application build.

## 2026-12-21 — separate command editing from direct terminal input

- The bottom command field now edits a per-session draft. Only a nonempty Enter submits one line to the current PTY; a new PTY resets the draft. The terminal area retains direct keys, multiline paste confirmation and event-driven redraws. Only the active area shows its cursor.
- In an isolated macOS PTY fixture, typing, cursor movement, backspace and Chinese composition in the field produced zero writes. Enter produced one complete line. Clicking terminal text or blank space restored direct input without sending the draft. Release tests: 154 passed, 6 ignored.

## 2026-12-22 — desktop grants and iOS SSH diagnostics

- MCP and ACP have separate long-lived grants with independent pause, startup restore and revocation. Scope, pinned target digest and bearer token use the OS credential store. The application directory contains only random slot references and startup flags. Temporary and CLI sessions retain deadlines. Existing clients need one initial setup because the previous process stored no recoverable token.
- The desktop reports whether a password is already stored without filling the editor with it. Blank credentials on MCP metadata updates are ignored. A host-key change fails before user authentication and reports the presented fingerprint. iOS loopback refusal points to the local port forward.
- Isolated native restart exercise: fresh desktop process accepted both original tokens, denied cross-use, preserved a pause across restarts, rejected revoked credentials and refused a changed target. The test substituted an in-memory credential store and ephemeral loopback ports. Production Keychain prompts and physical phone logins are not covered by that test. The fresh packaged application opened with neither listener active.
- Release tests: 158 passed on the clean project snapshot and 159 with the pre-existing local transport changes, 6 ignored in each. Strict Clippy, formatting and all-target checks passed on the clean snapshot.

## 2026-12-22 — SSH host-key review and USB forwarding

- A desktop-initiated SSH connection can request local confirmation on a changed host key. Cancellation, a stale record or a second identity change cannot write a replacement. A confirmed change is checked in a fresh handshake before password authentication. Existing host aliases and other port records are preserved. Background polling and headless clients cannot approve changes.
- Local iOS profiles can start iproxy automatically. Port mappings come from validated tags, numeric legacy mappings or the default SSH port. Managed child handles are shared only for the same mapping, released by the last user and stopped on normal app exit. Unrelated listeners are left alone.
- An isolated SSH server and a USB test double verified denial, successful password login after confirmation, a repeat login without prompting, port sharing, last-disconnect cleanup and collision handling. A native macOS test window showed the warning with both fingerprints. A device-side SSH service and a usable USB trust relationship remain prerequisites.
- Clean release workspace: 162 tests passed, 6 ignored. All-target check, formatting and strict Clippy passed.

## 2026-12-22 — USB handshake recovery

- Automatic USB selection tolerates an empty or failing device list for up to three checks within the existing three-second deadline. Ambiguous lists still stop the connection.
- A pinned USB transport gets one more handshake on an early disconnect, using the same forward and device within the original timeout. Host-key decisions, login attempts and remote commands are not replayed by this recovery path.
- A disposable relay reproduced initial enumeration errors and a dropped socket. It verified successful recovery, rejection of ambiguous devices and cleanup after a persistent disconnect. The release workspace passed 163 tests with 6 ignored.
- Physical validation remains open. USB transaction timeouts and address assignment failures were observed below SSH; a local listener or a stored password alone is not proof of device login.

## MCP HTTP bearer access

- All three desktop switches start the same token-only MCP service. New connections and tools are available without restarting it or approving each action. Persistent tokens remain revocable. A scoped credential is upgraded only by a foreground resume. ACP and scoped CLI processes remain separate.
- Isolated tests exercised valid and missing credentials, wrong tokens, origin rejection, live connection CRUD, saved and temporary loopback SSH sessions, command output and SFTP read/write/list. The SSH peer returned fixed test output, not a shell. Tests used temporary profiles and no personal secrets.
