# Conch build scripts

Use `python3 scripts/build.py --test` for a workspace release with an isolated Cargo cache, or add
`--offline` after the first build. See [build and recovery](../docs/BUILD.md).

- `scripts/check_mcp.py <r-shell>`: exercise current and legacy MCP over stdio and HTTP on an ephemeral port.
- `scripts/build_mac.sh` and `scripts/build_win.ps1`: native release packaging with adb.
- `scripts/gen_icons.py`: optional Pillow-based export from the checked-in square master.
- `node scripts/bump-version.mjs patch --no-commit`: update package.json, CLI, core, native desktop and the root Cargo.lock.
  The shell wrapper uses the same implementation. Replace patch with minor or major as needed; use
  `--skip-changelog` to leave the changelog untouched.
