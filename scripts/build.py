#!/usr/bin/env python3
"""Build Conch from the checkout with an isolated, reusable crate cache."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def cargo(*args, capture=False):
    print("+ cargo", *args, flush=True)
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, text=True,
                          stdout=subprocess.PIPE if capture else None).stdout


def check_workspace():
    meta = json.loads(cargo("metadata", "--locked", "--no-deps", "--format-version", "1", capture=True))
    for package in meta["packages"]:
        paths = [package["manifest_path"]]
        paths.extend(dep["path"] for dep in package["dependencies"] if "path" in dep)
        for path in paths:
            if not Path(path).resolve().is_relative_to(ROOT):
                sys.exit(f"Local Cargo dependency outside the project: {path}")
    entry = ROOT / "desktop/ui/App.tsx"
    if not entry.is_file() or not entry.resolve().is_relative_to(ROOT):
        sys.exit("Missing project-local desktop/ui/App.tsx")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true", help="require warm Cargo and Go module caches")
    parser.add_argument("--test", action="store_true", help="check all targets, tests and MCP wire protocol")
    parser.add_argument("--debug", action="store_true", help="faster local development build")
    args = parser.parse_args()
    os.environ.update(CARGO_HOME=str(ROOT / ".build-cache/cargo"), CARGO_TARGET_DIR=str(ROOT / "target"))
    if args.offline:
        os.environ["CARGO_NET_OFFLINE"] = "true"
        os.environ.update(GOPROXY="off", GOTOOLCHAIN="local")
    check_workspace()
    flags = ["--workspace", "--locked"]
    if args.test:
        cargo("check", *flags, "--all-targets")
        cargo("test", *flags)
    cargo("build", *flags, *([] if args.debug else ["--release"]))
    output = ROOT / "target" / ("debug" if args.debug else "release")
    if args.test:
        cli = output / ("r-shell.exe" if os.name == "nt" else "r-shell")
        subprocess.run([sys.executable, str(ROOT / "scripts/check_mcp.py"), str(cli)], check=True)
    print("Built:", output)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except FileNotFoundError as error:
        sys.exit(str(error))
