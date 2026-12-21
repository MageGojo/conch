# Building and testing Conch

[Project](../README.md) · [Desktop guide](../desktop/README.md) · [构建与恢复](../docs/BUILD.md) · [CI workflow](../.github/workflows/test.yml)

Run commands from the repository root. Install Rust stable, Go 1.26+ and platform build tools. Use Xcode command-line tools on macOS, MSVC on Windows, or the Linux development packages listed in the test workflow. Python 3.9+ runs the helper scripts. The application itself does not require Python or Node.js.

## Build the workspace

```sh
cargo build --locked --release --workspace
cargo run --locked -p conch-desktop
```

The two binaries are `target/release/conch-desktop` and `target/release/r-shell` (add `.exe` on Windows). For one package, replace `--workspace` with `-p conch-desktop` or `-p r-shell`.

[build.py](build.py) uses `.build-cache/cargo` as its Cargo home and writes to `target/`. These commands build the workspace with that cache:

```sh
python3 scripts/build.py
python3 scripts/build.py --offline --debug
```

Run the online build first. [core/build.rs](../core/build.rs) uses Go to produce the SFTP, FTP and Git server executables for Linux amd64 and arm64. The Go module cache is separate from Cargo's. To populate and verify it, run `go mod download` and `go mod verify` in `core/server`. Packaging also needs the platform adb files.

## Verify

```sh
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
cargo build --locked --workspace --all-targets
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo audit --file Cargo.lock
```

The last command requires `cargo-audit`. CI runs it independently from the operating-system matrix, using the workspace lockfile. Informational maintenance notices are distinct from a failed vulnerability check.

On macOS and Linux, use the CLI from the debug build above:

```sh
python3 scripts/check_workspace.py target/debug/r-shell
python3 scripts/check_mcp.py target/debug/r-shell
```

- [check_workspace.py](check_workspace.py) checks legacy imports, malformed files, redaction, concurrent writes and OpenSSH preview approval with temporary data.
- [check_mcp.py](check_mcp.py) checks stdio, loopback HTTP, permissions and protocol compatibility. It uses disposable credentials and no real SSH hosts.
- `python3 scripts/build.py --test` runs all-target checks, workspace tests, a build and the MCP suite. Use it on macOS or Linux; the Python suites do not redirect native Windows application data. The workspace regression script is a separate step.

## Package the desktop

| Platform | Command | Output under `dist/native/` |
| --- | --- | --- |
| macOS | `bash scripts/build_mac.sh` | `Conch-macos.zip` for the build architecture |
| Windows x64 | `.\scripts\build_win.ps1` in PowerShell | `Conch-windows-x64.zip` and, when NSIS is installed, `Conch-windows-x64-setup.exe` |

The macOS script can reuse a matching release build with `SKIP_BUILD=1`. [fetch_adb.sh](fetch_adb.sh) and the Windows packaging script use `vendor/adb/` or download platform tools when missing. Do not include local profiles, signing material or configuration in the staging directory.

The [Release workflow](../.github/workflows/release.yml) builds **CLI** packages. A manual run on `main` checks packaging without publishing a release. A version tag is a separate release operation.

## Maintenance

- [gen_icons.py](gen_icons.py) exports icons from the checked-in master image using Pillow.
- Prepare a version change with `node scripts/bump-version.mjs patch --no-commit`. This **edits files**: the package manifest, Rust manifests, lockfile and normally the changelog. Review the diff before committing. Use `--skip-changelog` to leave the changelog unchanged. The shell wrapper calls the same implementation.
