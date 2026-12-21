#!/usr/bin/env python3
"""Run isolated Unix CLI regressions, using no keyring, real profiles or remote devices."""
import argparse
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading


def run(binary, root, rounds):
    assert sys.platform in ("darwin", "linux")
    home = root / "home"
    data = home / "Library/Application Support" if sys.platform == "darwin" else home / "data"
    env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(data))
    legacy = data / "r-shell/workspace.json"
    legacy.parent.mkdir(parents=True)

    def cli(*args, ok=True):
        proc = subprocess.run([binary, "connections", *args], env=env, text=True,
                              capture_output=True, timeout=35, check=False)
        assert (proc.returncode == 0) == ok, (args, proc.returncode, proc.stderr)
        return proc.stdout

    def rows():
        return json.loads(cli("list", "--json"))

    # Do not migrate a real workspace or hit a platform keyring in this fixture.
    legacy.write_bytes(b'{"connections":[')
    before = hashlib.sha256(legacy.read_bytes()).digest()
    cli("list", "--json", ok=False)
    cli("add", "--name", "unused", "--host", "test.invalid", "--username", "test", ok=False)
    assert before == hashlib.sha256(legacy.read_bytes()).digest()
    original = {"connections": [
        {"id": "old", "protocol": "SSH", "name": "lab", "host": "test.invalid",
         "port": 22, "username": "test", "authMethod": "publickey",
         "privateKeyPath": "fixture", "passphrase": "example-marker"},
        {"id": "old-2", "protocol": "ADB", "name": "device", "host": "test.invalid",
         "port": 5555, "username": "shell"}]}
    legacy.write_text(json.dumps(original))
    result = rows()
    assert [c["connection_id"] for c in result] == ["old", "old-2"]
    assert "example-marker" not in str(result)
    assert json.loads(legacy.read_text()) == original
    legacy.unlink()
    print("legacy aliases, ADB, redaction, malformed preservation OK")

    for batch in range(rounds):
        barrier = threading.Barrier(8, timeout=10)
        def add(n):
            barrier.wait()
            return cli("add", "--name", f"batch-{batch}-{n}", "--host", "test.invalid",
                       "--username", "fixture", "--auth", "agent")
        with concurrent.futures.ThreadPoolExecutor(8) as pool:
            assert len(list(pool.map(add, range(8)))) == 8
    profiles = rows()
    assert len(profiles) == len({c["connection_id"] for c in profiles}) == 8 * rounds
    assert all(c["auth_method"] == "agent" for c in profiles)
    assert (legacy.with_name("workspace.sqlite3").stat().st_mode & 0o777) == 0o600
    print("concurrent CLI inserts OK:", rounds, "x 8")

    sample = root / "ssh_config"
    sample.write_text("Host gate\n User lab\nHost target\n ProxyJump gate\n User test\n")
    preview = json.loads(cli("import-openssh", str(sample)))
    assert not preview["applied"] and preview["count"] == 2
    args = ("import-openssh", str(sample), "--approve", preview["digest"])
    sample.write_text(sample.read_text() + "# changed\n")
    cli(*args, ok=False)
    sample.write_text(sample.read_text().split("#")[0])
    cli(*args)
    cli(*args, ok=False)
    assert len(rows()) == len(profiles) + 2
    print("preview digest, atomic import and duplicate rejection OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--rounds", type=int, default=3)
    options = parser.parse_args()
    if os.name != "posix":
        raise SystemExit("Unix only: native Windows app data is not redirected by HOME")
    with tempfile.TemporaryDirectory(prefix="workspace-regression-") as tmp:
        run(options.binary.resolve(), Path(tmp), options.rounds)
