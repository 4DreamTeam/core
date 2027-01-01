"""Integration checks for Standalone and the embedded host."""
import argparse
import json
import os
import select
import sqlite3
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from experiment import (BIN, ENV, pg_tool, ROOT, Client, cli, postgres,
                        META, VERSION_KEY, CAPABILITIES_KEY, SERVER_KEY)


def protocol(cmd, env):
    """Every request stands alone, including the first request on a fresh process."""
    meta = {VERSION_KEY: META[VERSION_KEY], CAPABILITIES_KEY: {}}
    write = dict(name="work_create", arguments=dict(title="Denied", clientMutationId="inline"))
    before = cli(cmd, env, "project", "resume")
    with subprocess.Popen([*cmd, "mcp"], env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True) as p:
        def frame(method, params, request_id="stdio", **extra):
            return json.dumps(dict(jsonrpc="2.0", id=request_id, method=method, params=params, **extra))

        def receive(line, request_id="stdio"):
            p.stdin.write(line + "\n")
            p.stdin.flush()
            assert select.select([p.stdout], [], [], 10)[0], "MCP timeout"
            reply = json.loads(p.stdout.readline())
            assert reply["jsonrpc"] == "2.0" and reply["id"] == request_id
            assert ("result" in reply) != ("error" in reply)
            return reply

        def unchanged():
            result = receive(frame("tools/call", dict(name="project_resume", _meta=meta)))["result"]
            assert result["structuredContent"] == json.loads(result["content"][0]["text"]) == before
            assert not result["isError"] and result["resultType"] == "complete"

        unchanged()  # Direct call without discovery or optional clientInfo.
        for version in ("2025-11-25", "2099-01-01"):
            bad = {**meta, VERSION_KEY: version}
            for method, args in [("server/discover", {}), ("tools/list", {}), ("tools/call", write)]:
                error = receive(frame(method, dict(args, _meta=bad)))["error"]
                assert error["code"] == -32022
                assert error["data"] == dict(requested=version, supported=["2026-07-28"])
            unchanged()
        for bad in [None, [], {}, {VERSION_KEY: META[VERSION_KEY]}, {CAPABILITIES_KEY: {}},
                    {**meta, VERSION_KEY: 1}, {**meta, CAPABILITIES_KEY: []}]:
            for method, args in [("server/discover", {}), ("tools/list", {}), ("tools/call", write)]:
                assert receive(frame(method, dict(args, _meta=bad)))["error"]["code"] == -32602
        legacy = dict(protocolVersion="2025-11-25", capabilities={}, clientInfo=dict(name="test", version="1"))
        # A notification has no ID. It must never trigger a write or a reply,
        # regardless of its method name. The next response must match our read.
        for method in ("notifications/initialized", "custom/notice", "tools/call"):
            notice = dict(jsonrpc="2.0", method=method, params=dict(write, _meta=meta))
            p.stdin.write(json.dumps(notice) + "\n")
            unchanged()
        for line, request_id, code in [
            ("{", None, -32700),
            (frame("tools/call", write, False), None, -32600),
            (frame("tools/call", write, None), None, -32600),
            (frame("initialize", legacy), "stdio", -32601),
            (frame("ping", {}), "stdio", -32601),
            (frame("tools/list", dict(cursor="bad", _meta=meta)), "stdio", -32602),
            (frame("tools/list", dict(extra=True, _meta=meta)), "stdio", -32602),
            (frame("tools/call", write), "stdio", -32602),
            (frame("tools/call", dict(name="unknown", _meta=meta)), "stdio", -32602),
            (frame("tools/call", write, extra=1), None, -32600),
            (frame("tools/call", dict(write, _meta=meta)).replace('"2026-07-28"', '"2026-07-28","'+VERSION_KEY+'":"2026-07-28"'), "stdio", -32602),
        ]:
            error = receive(line, request_id)["error"]
            assert error["code"] == code and "Denied" not in str(error), error
            unchanged()
        for line in [frame("tools/call", dict(name="project_resume", arguments=None, _meta=meta)),
                     frame("tools/call", dict(write, _meta=meta)).replace('"Denied"', '"Denied","title":"Other"')]:
            result = receive(line)["result"]
            assert result["isError"] and result["resultType"] == "complete"
            value = result["structuredContent"]
            assert value == json.loads(result["content"][0]["text"])
            assert value == {"error": dict(code="invalid_input", kind="invalid", retryable=False)}
            unchanged()
        p.stdin.close()
        assert p.wait(timeout=5) == 0
    for method in ("initialize", "tools/list", "server/discover"):
        request = frame(method, legacy if method == "initialize" else dict(_meta=meta))
        first = subprocess.run([*cmd, "mcp"], env=env, input=request+"\n", text=True,
                               capture_output=True, timeout=10, check=True)
        reply = json.loads(first.stdout)
        if method == "initialize":
            assert reply["error"]["code"] == -32601 and "2026-07-28" in reply["error"]["message"]
        elif method == "tools/list":
            assert len(reply["result"]["tools"]) == 18
        else:
            assert reply["result"]["supportedVersions"] == ["2026-07-28"]
    assert cli(cmd, env, "project", "resume") == before
    print(cmd[1], "MCP 2026 discovery, direct requests, protocol and tool errors, recovery and EOF passed")


def dispatch(cmd, env):
    """The catalog and runtime dispatch are independently observable."""
    with Client(cmd, env) as client:
        server = client.info["_meta"][SERVER_KEY]
        assert server["name"] == "4dt-core" and server["version"] == "0.1.0", server
        instructions = client.info["instructions"]
        for hint in ("project_resume", "work_get", "knowledge_read", "expectedVersion", "clientMutationId"):
            assert hint in instructions, hint
        unknown = "unlisted_test_tool"
        assert "work_get" in client.schemas and unknown not in client.schemas
        task = client.call("work_create", title="Release checklist", clientMutationId="dispatch")
        args = {"items": [{"item": task["item"]}]}
        row, = client.call("work_get", **args)["items"]
        card = row["card"]
        assert card["item"] == task["item"] == 1 and card["title"] == "Release checklist", card
        assert card["version"] == 1 and card["status"] == "planned", card
        reply = client.rpc("tools/call", {"name": unknown, "arguments": args})
        assert reply.get("error", {}).get("code") == -32602 and "result" not in reply, (
            "unknown tool must fail at JSON-RPC dispatch", unknown, reply)
        for name in ("verify_project", "doctor", "reindex", "backup", "verify", "restore"):
            reply = client.rpc("tools/call", {"name": name, "arguments": {}})
            assert reply["error"]["code"] == -32602 and "result" not in reply, name
        error = client.reject("work_get", "invalid_input", items="wrong type")
        assert error["kind"] == "invalid" and error["retryable"] is False, error
        print(cmd[1], "18 tools, work_get, unknown dispatch -32602 and invalid_input passed", flush=True)


def project(cmd, env):
    tool = "project_update"
    def read(c):
        return c.call("project_resume", view="project")["project"]
    with Client(cmd, env) as c, Client(cmd, env) as second:
        state = read(c)
        assert state["version"] == 1
        initial = cli(cmd, env, "project", "get", "--version", "1")
        assert initial["project"] == state
        metadata = initial["revision"]
        assert metadata["actorId"] and metadata["changedAtMs"] > 0 and metadata["origin"] == "init"
        assert metadata["clientMutationId"] is None and metadata["restoredFrom"] is None
        assert set(metadata["changedFields"]) == set(state) - {"version"}
        schema = c.schemas[tool]
        patch_schema = schema["properties"]["patch"]
        if "$ref" in patch_schema:
            patch_schema = schema["$defs"][patch_schema["$ref"].split("/")[-1]]
        assert set(patch_schema["properties"]) == {"brief", "userInstructions", "importantKnowledge"}
        assert "reason" in schema["required"] and not patch_schema["additionalProperties"]
        assert state["requireReviewByDefault"] is False and state["name"] == "Core"
        for i in range(12):
            doc = c.call("knowledge_create", key=f"ref-{i:02}", title=f"Ref {i}", body="x", clientMutationId=f"r{i}")
            assert doc["version"] == 1, (i, doc)
        ref = {"key": "ref-11", "position": 4}
        change = dict(expectedVersion=1, reason="Set instructions", clientMutationId="set",
                      patch={"userInstructions": "Проверить раздел",
                             "brief": "Новая задача", "importantKnowledge": [ref]})
        for patch, code in [
            ({}, "empty_patch"), ({"brief": "x"*4001}, "invalid_brief"),
            ({"importantKnowledge": [ref, dict(ref, position=1)]}, "invalid_important_knowledge"),
            ({"importantKnowledge": [ref, dict(ref, key="ref-04")]}, "invalid_important_knowledge"),
            ({"importantKnowledge": [dict(ref, position=5)]}, "invalid_important_knowledge"),
            ({"importantKnowledge": [dict(ref, key="missing")]}, "resource_unavailable"),
        ]:
            c.reject(tool, code, **dict(change, patch=patch))
        cli(cmd, env, "project", "update", "--expected-version", "1", "--mutation-id", "array",
            "--input", "-", stdin='["A",true,"brief","de","test",[]]', failure="invalid_input", exit_code=2)
        for patch in [["text", "instruction", []], {"importantKnowledge":[["ref-11", 0]]}, {"brief": None}, {"projectId": "spoof"}, {"actorId": "spoof"}, {"role": "owner"}]:
            c.reject(tool, "invalid_input", **dict(change, patch=patch))
        for forbidden in [dict(language="ru"), dict(name="Other"), dict(requireReviewByDefault=True)]:
            for patch in [forbidden, dict(forbidden, brief="Rejected")]:
                c.reject(tool, "invalid_input", **dict(change, patch=patch))
        for reason in ["", "   "]:
            assert c.call(tool, **dict(change, reason=reason))["error"]["code"] == "invalid_reason"
        c.reject(tool, "invalid_input", **{k:v for k, v in change.items() if k != "reason"})
        assert [r["version"] for r in cli(cmd, env, "project", "history")["items"]] == [1]
        assert read(c) == state
        saved = c.call(tool, **change)
        assert saved["version"] == 2 and saved["changed"] and saved["replayed"] is False, saved
        history = cli(cmd, env, "project", "history")
        assert [r["version"] for r in history["items"]] == [2, 1], history
        retry = second.call(tool, **change)
        assert retry == dict(saved, replayed=True), ("identical Project retry", saved, retry)
        other = {**change, "reason": "Other"}
        c.reject(tool, "idempotency_conflict", **other)
        conflict = second.reject(tool, "version_conflict", **dict(other, clientMutationId="stale",
                                 patch={"brief": "Stale writer"}))
        assert conflict["currentVersion"] == 2 and conflict["versionTarget"] == "project", conflict
        assert cli(cmd, env, "project", "history") == history, "retry or rejected write changed Project history"
        assert read(second) == {**state, **change["patch"], "version": 2}
        preview = second.call("project_resume")
        assert set(preview) == {"project", "work", "workSummary", "knowledge"}
        assert preview == cli(cmd, env, "project", "resume")
        assert preview["work"] == [dict(item=1, title="Release checklist", version=1,
                                      status="planned", attention=None)]
        assert preview["workSummary"] == dict(planned=1, in_progress=0, blocked=0, review=0, done=0, cancelled=0)
        assert all(set(row) == {"key", "title", "version"} for row in preview["knowledge"])
        assert preview["project"]["brief"] == "Новая задача"
        assert preview["project"]["importantKnowledge"] == [{**ref, "title": "Ref 11", "version": 1}]
        assert [row["key"] for row in preview["knowledge"]] == [f"ref-{n:02}" for n in range(11, 1, -1)]
        c.reject("project_resume", "invalid_input", view="history")
        c.reject("project_resume", "invalid_input", projectId=preview["project"]["projectId"])
        for i in range(2, 13):
            assert c.call("work_create", title=f"Task {i}", clientMutationId=f"task-{i}")["item"] == i
        limited = c.call("project_resume")
        assert len(limited["work"]) == 10 and limited["workSummary"]["planned"] == 12
        assert [t["item"] for t in limited["work"]] == list(range(12, 2, -1))
        def competing(client):
            return client.call(tool, expectedVersion=2, reason="Clear", clientMutationId="a2" if client is c else "b2",
                               patch={"importantKnowledge": []})
        with ThreadPoolExecutor(2) as pool:
            pair = list(pool.map(competing, [c, second]))
        assert sum(r.get("version") == 3 for r in pair) == 1
        assert sum(r.get("error", {}).get("code") == "version_conflict" for r in pair) == 1
        assert read(c)["importantKnowledge"] == []
        assert read(c)["language"] == "en"
        preview = cli(cmd, env, "project", "restore", "preview", "--source-version", "1", "--expected-version", "3")
        restore = ("project", "restore", "apply", "--source-version", "1", "--expected-version", "3", "--token", preview["token"],
                   "--mutation-id", "restore", "--reason", "Undo")
        assert cli(cmd, env, *restore)["version"] == 4
        assert cli(cmd, env, *restore)["replayed"]
        assert read(second) == {**state, "version": 4}
        assert cli(cmd, env, "project", "get", "--version", "2")["project"] == {**state, **change["patch"], "version": 2}
        for v in range(4, 23):
            assert c.call(tool, expectedVersion=v, reason="History", clientMutationId=f"h{v}",
                          patch={"brief": f"revision {v}"})["version"] == v + 1
    history = cli(cmd, env, "project", "history")
    assert history["nextBefore"] == 4 and history["items"][-1]["restoredFrom"] == 1
    page = cli(cmd, env, "project", "history", "--before", str(history["nextBefore"]))
    assert [row["version"] for row in page["items"]] == [3, 2, 1]
    assert page["nextBefore"] is None
    assert cli(cmd, env, "project", "get")["version"] == 23


def run(cmd, env):
    cli(cmd, env, "project", "init", "--name", "Core")
    protocol(cmd, env)
    dispatch(cmd, env)
    project(cmd, env)
    assert cli(cmd, env, "storage", "doctor")["ok"]
    print(cmd[1], "Project, MCP schema, history, races and restart passed", flush=True)


def fixture(root):
    path = root/"unsupported.sqlite"
    cmd = [BIN, "--sqlite", path]
    conn = sqlite3.connect(path)
    with conn:
        conn.execute("CREATE TABLE core_schema (singleton INTEGER PRIMARY KEY, schema_version INTEGER, host TEXT)")
        conn.execute("INSERT INTO core_schema VALUES (1,999,'standalone')")
    conn.close()
    before = path.read_bytes()
    for args in [("storage", "status"), ("project", "init", "--name", "Demo")]:
        cli(cmd, ENV, *args, failure="unsupported_schema")
        assert path.read_bytes() == before
    for args in [("unknown-command",), ("mcp", "--unknown-option", "other")]:
        cli(cmd, ENV, *args, failure="invalid_input", exit_code=2)
        assert path.read_bytes() == before


def reject_pg_damage(root, cmd, env):
    # This cluster belongs exclusively to the test. Corrupt it after normal use.
    def sql(statement):
        return subprocess.check_output([pg_tool("psql"), "-XAt", "-h", root, "-p", "55432", "-U", "fourdt",
                                        "-d", "core_test", "-v", "ON_ERROR_STOP=1", "-c", statement],
                                       env=ENV, text=True, timeout=15)
    sql("UPDATE fourdt_core.project_revisions SET bindings='{}' WHERE version=2")
    cli(cmd, env, "storage", "doctor", failure="invalid_project_bindings")
    cli(cmd, env, "storage", "backup", "--file", root/"damaged.4dt", failure="invalid_project_bindings")
    assert not (root/"damaged.4dt").exists()
    sql("UPDATE fourdt_core.core_schema SET schema_version=6")
    inspect = ("SELECT schema_version, (SELECT count(*) FROM fourdt_core.project_revisions), "
               "(SELECT count(*) FROM fourdt_core.receipts) FROM fourdt_core.core_schema")
    before = sql(inspect)
    for args in [("storage", "status", ), ("project", "init", "--name", "Core"), ("storage", "doctor", )]:
        cli(cmd, env, *args, failure="unsupported_schema")
        assert sql(inspect) == before
    print("PostgreSQL rejected broken bindings and foreign schema, marker and counts unchanged", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    options = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="core-test-") as tmp:
        root = Path(tmp)
        fixture(root)
        run([BIN, "--sqlite", root/"local.sqlite"], ENV)
        if options.both:
            with postgres(root) as (cmd, env, _):
                run(cmd, env)
                reject_pg_damage(root,cmd,env)
    if options.both:
        with tempfile.TemporaryDirectory(prefix="core-host-") as tmp:
            with postgres(Path(tmp)) as (_, env, analyze):
                subprocess.run(["cargo", "test", "--release", "--locked", "--offline", "--lib",
                                "foundation_tests::embedded_postgres", "--", "--ignored", "--exact"], cwd=ROOT,
                               env={**os.environ, "FOURDT_TEST_URL": env["FOURDT_POSTGRES_URL"]}, check=True)
                # Cargo also exits zero for an empty filter. A fresh cluster has no Core tables.
                analyze()


if __name__ == "__main__":
    main()
