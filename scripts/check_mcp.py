#!/usr/bin/env python3
"""Exercise both MCP generations against an isolated CLI. No real SSH calls."""
import http.client
import os
import secrets
import json
from urllib.parse import urlsplit
import queue
import subprocess
import sys
import threading
import tempfile

BIN = sys.argv[1] if len(sys.argv) > 1 else "target/debug/r-shell"
TOKEN=secrets.token_urlsafe(32)
LATEST, LEGACY = "2026-07-28", "2025-11-25"
CLIENT = {"name": "conch-test", "version": "1.0"}
META = {"io.modelcontextprotocol/protocolVersion": LATEST,
        "io.modelcontextprotocol/clientInfo": CLIENT,
        "io.modelcontextprotocol/clientCapabilities": {}}


def request(method, modern=True):
    params = {"_meta": META} if modern else {}
    if method == "initialize":
        params.update(protocolVersion=LEGACY, clientInfo=CLIENT, capabilities={})
    if method == "tools/call":
        params.update(name="ssh_sessions_list", arguments={})
    return {"id": 1, "method": method, "jsonrpc": "2.0", "params": params}


def check(method, reply, full=False):
    assert "error" not in reply, reply.get("error")
    result = reply["result"]
    if method == "server/discover":
        assert LATEST in str(result) and "tools" in result["capabilities"], result
    if method == "initialize":
        assert result["protocolVersion"] == LEGACY, result
    if method == "tools/list":
        names = {t["name"] for t in result["tools"]}
        assert {"ssh_session_open", "ssh_stats", "ssh_sessions_list"} <= names, names
        sensitive = {"ssh_exec", "ssh_write_file", "ssh_read_file", "ssh_list_dir",
                     "r_shell_ssh_connection_delete", "r_shell_ssh_connection_update", "r_shell_ssh_connection_create"}
        if full:
            assert sensitive <= names, names
        else:
            assert not sensitive & names, names
    if method == "tools/call":
        assert result["structuredContent"]["open_sessions"] == [], result
    print(method, "OK")


def stdio(modern, strict=False):
    print("stdio", "stateless" if strict else "compatible", LATEST if modern else LEGACY)
    flags = ["--stateless"] if strict else []
    child = subprocess.Popen([BIN, "mcp", "--stdio", *flags], stdout=subprocess.PIPE, stdin=subprocess.PIPE, text=True)
    lines = queue.Queue()
    threading.Thread(target=lambda: [lines.put(line) for line in child.stdout], daemon=True).start()
    try:
        for method in ["server/discover" if modern else "initialize", "tools/list", "tools/call"]:
            print(json.dumps(request(method, modern)), file=child.stdin, flush=True)
            reply = json.loads(lines.get(timeout=8))
            check(method, reply)
            if method == "server/discover":
                assert_versions(reply, strict)
            if method == "initialize":
                print(json.dumps({"jsonrpc":"2.0", "method":"notifications/initialized"}), file=child.stdin, flush=True)
    finally:
        child.stdin.close()
        child.terminate()
        child.wait(timeout=5)


def assert_versions(reply, strict):
    versions = reply["result"]["supportedVersions"]
    assert LATEST in versions and ((LEGACY in versions) != strict), versions
    if strict:
        assert versions == [LATEST], versions
    print("advertised:", versions)


def http_exchange(port, method, headers, modern=True, strict=False, reject=None, full=True, call=None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=6)
    try:
        payload = request(method, modern)
        if call:
            payload["params"].update(name=call[0], arguments=call[1])
        if method == "notifications/initialized":
            del payload["id"]
        request_headers = {"Content-Type": "application/json", "Authorization":"Bearer "+TOKEN, **headers}
        if headers.get("Authorization") is None and "Authorization" in headers:
            del request_headers["Authorization"]
        if modern or strict or reject is not None:
            request_headers["Accept"] = "application/json, text/event-stream"
        conn.request("POST", "/mcp", json.dumps(payload), request_headers)
        resp = conn.getresponse()
        if "Authorization" in headers and headers["Authorization"] in (None, "Bearer invalid"):
            assert resp.status == 401, resp.status
            print("unauthorized client rejected")
            return
        if "Origin" in headers:
            assert resp.status == 403, resp.status
            print("foreign origin rejected")
            return
        if reject is not None:
            assert not resp.getheader("Mcp-Session-Id")
            assert resp.status in (200, 400), resp.status
            error = json.loads(resp.read())["error"]
            assert error["code"] == reject, error
            print("rejected", method, resp.status, error["code"])
            return
        if strict:
            assert resp.getheader("Content-Type", "").startswith("application/json"), resp.getheaders()
        if resp.status == 202:
            assert method == "notifications/initialized"
            return
        if resp.status != 200:
            raise AssertionError((resp.status,resp.read(512)))
        if "event-stream" in resp.getheader("Content-Type",""):
            while True:
                line = resp.readline()
                assert line
                if line.startswith(b"data:") and line[5:].strip().startswith(b"{"):
                    result = json.loads(line[5:])
                    if "id" in result:
                        break
        else:
            result = json.loads(resp.read())
        if call:
            assert "error" not in result and not result["result"].get("isError"), call[0]
            return result["result"]["structuredContent"]
        check(method, result, full=full)
        if method == "server/discover":
            assert_versions(result, strict)
        return resp.getheader("Mcp-Session-Id")
    finally:
        conn.close()


def workspace_roundtrip(port):
    # This test runs with an isolated HOME, an ephemeral listener and no credentials.
    def call(operation, **arguments):
        tool = "r_shell_ssh_" + operation
        headers = {"MCP-Protocol-Version":LATEST, "Mcp-Method":"tools/call", "Mcp-Name":tool}
        return http_exchange(port, "tools/call", headers, call=(tool, arguments))

    before = call("connections_list")["connections"]
    assert before == []
    item = call("connection_create", host="fixture.invalid", username="test", name="first")["connection"]
    assert "password" not in item and "private_key_path" not in item
    ident = item["connection_id"]
    assert call("connections_list")["connections"][0]["connection_id"] == ident
    call("connection_update", connection_id=ident, name="renamed")
    assert call("connections_list")["connections"][0]["name"] == "renamed"
    call("connection_delete", connection_id=ident)
    assert call("connections_list")["connections"] == before
    print("live create/list/update/delete without a restart or approval OK")


def http_test(strict=False, scoped=False):
    print("HTTP", "stateless" if strict else "compatible")
    flags = ["--stateless"] if strict else []
    if scoped:
        flags.append("--allow-adhoc")
    with subprocess.Popen([BIN, "mcp", "--port", "0", *flags], stderr=subprocess.PIPE, text=True,env={**os.environ,"CONCH_MCP_TOKEN":TOKEN}) as child:
        try:
            # Only contact the server after our own process has bound its port.
            for line in child.stderr:
                if "server listening on" in line:
                    port = urlsplit(line.split()[-1]).port
                    assert port
                    break
            else:
                raise RuntimeError("Test listener unavailable; leave other servers untouched")
            for method in ["server/discover","tools/list","tools/call"]:
                h = {"MCP-Protocol-Version":LATEST, "Mcp-Method":method}
                if method == "tools/call":
                    h["Mcp-Name"]="ssh_sessions_list"
                assert not http_exchange(port,method,h,strict=strict,full=not scoped)
            if scoped:
                return
            http_exchange(port,"tools/list",{"Authorization":None})
            http_exchange(port,"tools/list",{"Authorization":"bearer "+TOKEN,
                         "MCP-Protocol-Version":LATEST, "Mcp-Method":"tools/list"})
            workspace_roundtrip(port)
            http_exchange(port,"tools/list",{"Authorization":"Bearer invalid"})
            http_exchange(port,"tools/list",{"Origin":"https://invalid.example"})
            if strict:
                # Reject absent protocol metadata, conflicting method headers and initialize.
                http_exchange(port,"tools/list",{},False,reject=-32020)
                http_exchange(port,"tools/list",{"MCP-Protocol-Version":LATEST,"Mcp-Method":"tools/list"},False,reject=-32602)
                http_exchange(port,"tools/list",{"MCP-Protocol-Version":LATEST,"Mcp-Method":"ping"},reject=-32020)
                http_exchange(port,"initialize",{},False,reject=-32022)
                return
            sid = http_exchange(port,"initialize",{},False)
            assert sid
            h = {"Mcp-Session-Id":sid,"MCP-Protocol-Version":LEGACY}
            http_exchange(port,"notifications/initialized",h,False)
            http_exchange(port,"tools/list",h,False)
            http_exchange(port,"tools/call",h,False)
        finally:
            child.terminate()


def reject_legacy_stdio():
    client = subprocess.run(
        [BIN, "mcp", "--stdio", "--stateless"], capture_output=True,
        input=json.dumps(request("initialize", False)) + "\n", text=True, timeout=8,
    )
    error = json.loads(client.stdout)["error"]
    assert error["code"] == -32022 and error["data"]["supported"] == [LATEST], error
    print("rejected legacy stdio initialize:", error["code"])


def main():
    stdio(True)
    stdio(False)
    http_test()
    http_test(scoped=True)
    stdio(True, strict=True)
    http_test(strict=True)
    reject_legacy_stdio()

if __name__=="__main__":
    if os.name != "posix":
        raise SystemExit("Run the isolation suite on Unix only")
    with tempfile.TemporaryDirectory(prefix="conch-mcp-") as home:
        os.environ.update(HOME=home, XDG_DATA_HOME=home)
        main()
