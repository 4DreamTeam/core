"""Real MCP over stdio. Uses only disposable, private test databases."""
import argparse
import json
import os
import select
import sqlite3
import statistics
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from functools import cache, cached_property
from pathlib import Path
from urllib.parse import parse_qs, urlencode, urlsplit
from uuid import UUID

# Every client, including Web and process tests, relies on live assertions.
if not __debug__:
    raise SystemExit("Enable Python assertions before running Core tests")

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.getenv('TEST_4DT',ROOT / 'target/release/4dt'))
ENV = {"PATH": os.environ["PATH"], "LANG": "C.UTF-8"}
TOOLS = {"project_resume", "knowledge_create", "knowledge_update", "knowledge_read",
         "knowledge_link", "knowledge_archive", "knowledge_activity", "work_create", "work_get",
         "project_search", "project_update",
         "work_execute", "project_relation_update", "work_find", "work_plan", "work_activity",
         "work_archive", "work_blocker"}


@cache
def pg_bindir():
    directory = Path(subprocess.check_output(["pg_config", "--bindir"], text=True, env=ENV).strip())
    if not directory.is_absolute():
        raise RuntimeError(f"Expected an absolute path from pg_config --bindir, got {directory}")
    return directory


def pg_tool(name):
    path = pg_bindir() / name
    if not path.is_file() or not os.access(path, os.X_OK):
        raise RuntimeError(f"Missing or non-executable PostgreSQL tool: {path}")
    return path


@contextmanager
def postgres(root):
    data = root / "pg"
    def run(name, *args):
        subprocess.run([pg_tool(name), *args], check=True, stdout=subprocess.DEVNULL,
                       env=ENV, timeout=40)
    run("initdb", "-D", data, "-U", "fourdt", "-A", "trust", "--no-locale", "-E", "UTF8")
    # Private socket in a 0700 directory. No TCP listener.
    try:
        run("pg_ctl", "-D", data, "-l", root / "pg.log", "-w", "start",
            "-o", f"-h '' -k '{root}' -p 55432")
        run("createdb", "-h", root, "-p", "55432", "-U", "fourdt", "core_test")
        url = "postgresql://fourdt@localhost:55432/core_test?" + urlencode({"host": str(root)})
        def analyze():
            run("psql", "-X", "-h", root, "-p", "55432", "-U", "fourdt", "-d", "core_test",
                "-v", "ON_ERROR_STOP=1", "-c", "ANALYZE fourdt_core.tasks, fourdt_core.knowledge")
        yield [BIN, "--postgres"], {**ENV, "FOURDT_POSTGRES_URL": url}, analyze
    finally:
        if (data / "postmaster.pid").exists():
            run("pg_ctl", "-D", data, "-m", "fast", "-w", "stop")


VERSION_KEY = "io.modelcontextprotocol/protocolVersion"
CAPABILITIES_KEY = "io.modelcontextprotocol/clientCapabilities"
SERVER_KEY = "io.modelcontextprotocol/serverInfo"
META = {VERSION_KEY: "2026-07-28", CAPABILITIES_KEY: {},
        "io.modelcontextprotocol/clientInfo": {"name": "fourdt-test", "version": "1"}}


class Client:
    def __init__(self, cmd, env):
        self.p = subprocess.Popen([*cmd, "mcp"], env=env, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, text=True)
        self.index = 0
        try:
            self.info = self.rpc("server/discover", {})["result"]
            assert self.info["supportedVersions"] == [META[VERSION_KEY]]
            assert self.info["capabilities"] == {"tools": {}}
        except BaseException:
            self.close()
            raise

    @cached_property
    def schemas(self):
        tools = self.rpc("tools/list", {})["result"]["tools"]
        names = [t["name"] for t in tools]
        assert len(names) == len(TOOLS) == 18 and set(names) == TOOLS, (
            "MCP catalog", "missing", TOOLS - set(names), "advertised", names)
        for tool in tools:
            schema = tool["inputSchema"]
            assert tool["description"].strip() and schema["type"] == "object", tool["name"]
            variants = schema.get("oneOf", schema.get("anyOf", [schema]))
            assert variants, tool["name"]
            for shape in variants:
                props = shape["properties"]
                assert props and shape["additionalProperties"] is False, tool["name"]
                assert not {"project", "projectId", "actorId"} & props.keys(), tool["name"]
        return {t["name"]: t["inputSchema"] for t in tools}

    def rpc(self, method, params):
        self.index += 1
        request = {"jsonrpc": "2.0", "id": self.index, "method": method,
                   "params": {"_meta": META, **params}}
        self.p.stdin.write(json.dumps(request, ensure_ascii=False) + "\n")
        self.p.stdin.flush()
        assert select.select([self.p.stdout], [], [], 10)[0], "MCP timeout"
        line = self.p.stdout.readline()
        assert line, "unexpected EOF"
        msg = json.loads(line)
        assert msg["id"] == self.index and msg["jsonrpc"] == "2.0"
        assert ("result" in msg) != ("error" in msg), (method, msg.keys())
        if "result" in msg:
            result = msg["result"]
            assert result["resultType"] == "complete"
            assert result["_meta"][SERVER_KEY]["name"] == "4dt-core"
            if method in ("server/discover", "tools/list"):
                assert result["cacheScope"] == "private" and result["ttlMs"] == 0
        return msg

    def call(self, name, **args):
        reply = self.rpc("tools/call", {"name": name, "arguments": args})
        assert "result" in reply, (name, reply)
        result = reply["result"]
        value = result["structuredContent"]
        assert json.loads(result["content"][0]["text"]) == value
        assert result.get("isError", False) is ("error" in value), value
        return value

    def reject(self, name, code, **args):
        reply = self.call(name, **args)
        error = reply.get("error", {})
        assert error.get("code") == code, (name, sorted(args), "expected", code, "received", error)
        return error

    def close(self):
        try:
            self.p.stdin.close()
            assert self.p.wait(timeout=5) == 0
        finally:
            if self.p.poll() is None:
                self.p.kill()
                self.p.wait()
            self.p.stdout.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def rss(pid):
    path = Path(f"/proc/{pid}/status")
    if path.exists():
        return int(path.read_text().split("VmRSS:")[1].split()[0])


def record(c, key, **options):
    row, = c.call("knowledge_read", records=[dict(key=key, **options)])["records"]
    assert row["key"] == key, (key, row)
    return row


def schema_objects(schema):
    """Inspect reachable object shapes without depending on generated Rust type names."""
    pending, seen = [schema], set()
    while pending:
        shape = pending.pop()
        if "$ref" in shape:
            ref = shape["$ref"]
            if ref not in seen:
                seen.add(ref)
                assert ref.startswith("#/")
                target = schema
                for part in ref[2:].split("/"):
                    target = target[part.replace("~1", "/").replace("~0", "~")]
                pending.append(target)
        if "properties" in shape:
            yield shape
            pending.extend(shape["properties"].values())
        if "items" in shape:
            pending.append(shape["items"])
        for keyword in ("oneOf", "anyOf", "allOf"):
            pending.extend(shape.get(keyword, ()))


def knowledge_ids(cmd, env):
    """Read identities from the test database independently of report and history projections."""
    if cmd[1] == "--sqlite":
        with sqlite3.connect(cmd[2].as_uri() + "?mode=ro", uri=True) as db:
            rows = db.execute("SELECT doc_key,record_id,project_id FROM knowledge").fetchall()
        db.close()
    else:
        assert cmd[1] == "--postgres"
        url = urlsplit(env["FOURDT_POSTGRES_URL"])
        socket, = parse_qs(url.query)["host"]
        query = "SELECT json_build_array(doc_key,record_id,project_id) FROM fourdt_core.knowledge"
        lines = subprocess.check_output([pg_tool("psql"), "-XAt", "-v", "ON_ERROR_STOP=1", "-h", socket,
                                         "-p", str(url.port), "-U", url.username, "-d", url.path[1:],
                                         "-c", query], env=ENV, text=True, timeout=15)
        rows = [json.loads(line) for line in lines.splitlines()]
    ids = {key: record_id for key, record_id, _ in rows}
    assert len(rows) == len(ids) == len(set(ids.values())), "duplicate Knowledge identity"
    for key, record_id, project_id in rows:
        assert UUID(record_id) != UUID(project_id), ("document has project ID", key)
    return ids


def card_of(c, item):
    row, = c.call("work_get", items=[dict(item=item)])["items"]
    assert row["item"] == row["card"]["item"] == item
    return row["card"]


def measurements(client, count, edited, resume_only=False):
    result = {}
    calls = {
        "resume": lambda: client.call("project_resume"),
        "work_get": lambda: card_of(client, 1),
        "knowledge_section": lambda: record(client, "guide", body=dict(sections=["Начало"],expectedVersion=2)),
        "knowledge_full": lambda: record(client, "guide", body="full"),
        "knowledge_outline": lambda: record(client, "guide", body="outline"),
        "work_3_serial": lambda: [card_of(client, i) for i in (1, 2, 3)],
        "work_3_batch": lambda: client.call("work_get", items=[dict(item=i) for i in [1, 2, 3]]),
        "outline_3_serial": lambda: [record(client, k, body="outline") for k in ("guide", "alpha", "beta")],
        "outline_3_batch": lambda: client.call("knowledge_read", records=[dict(key=k, body="outline") for k in ("guide","alpha","beta")]),
        "search": lambda: client.call("project_search", scope="knowledge", query="Изменение")
    }
    if resume_only:
        calls = {"resume": calls["resume"]}
    snapshots = {name: fn() for name, fn in calls.items()}
    resume = snapshots["resume"]
    assert resume["project"]["name"] == "Проект" and resume["knowledge"] and resume["work"]
    if not resume_only:
        cards = snapshots["work_3_serial"]
        assert [(r["item"], r["status"]) for r in cards] == [(1, "done"), (2, "in_progress"), (3, "planned")]
        assert snapshots["work_get"] == cards[0]
        assert snapshots["work_3_batch"]["items"] == [dict(item=r["item"], card=r) for r in cards]
        outlines = snapshots["outline_3_serial"]
        assert [r["version"] for r in outlines] == [2, 1, 1]
        assert [r["headings"][-1]["title"] for r in outlines] == ["Изменение", "Архив", "Архив"]
        assert snapshots["knowledge_outline"] == outlines[0]
        assert snapshots["outline_3_batch"]["records"] == outlines
        assert snapshots["knowledge_full"]["body"]["content"] == edited
        section, = snapshots["knowledge_section"]["sections"]
        assert section["content"] == "## Начало\nСтарт 🚀\n### Часть\nОдин"
        hit, = snapshots["search"]["items"]
        assert (hit["key"], hit["version"]) == ("guide", 2)
    for name, fn in calls.items():
        expected = snapshots[name]
        samples = []
        for _ in range(count):
            start = time.perf_counter_ns()
            actual = fn()
            samples.append((time.perf_counter_ns() - start) / 1e6)
            assert actual == expected
        size = len(json.dumps(expected, ensure_ascii=False, separators=(",", ":")).encode())
        result[name] = {"json_bytes": size, "median_ms": round(statistics.median(samples), 3),
                        "p95_ms": round(sorted(samples)[(95*count-1)//100], 3)}
    return result


def cli(cmd, env, *args, failure=None, stdin=None, exit_code=1):
    """Check both streams and the expected failure, including process startup errors."""
    res = subprocess.run([*cmd, "--json", *args], input=stdin, env=env,
                         capture_output=True, timeout=15, text=True)
    expected = exit_code if failure else 0
    assert res.returncode == expected, (args[:2], "expected exit", expected, res.returncode, res.stderr)
    if failure:
        assert not res.stdout, args[:2]
        error = json.loads(res.stderr)["error"]
        assert error["code"] == failure, (args[:2], "expected", failure, "received", error)
        return error
    assert not res.stderr, args[:2]
    return json.loads(res.stdout)


def run_backend(cmd, env, count, large, analyze=None):
    cli(cmd, env, "storage", "status", failure="database_unavailable")
    init = ("project", "init", "--name", "Проект", "--brief", "Проверить восстановление")
    project = cli(cmd, env, *init)
    assert cli(cmd, env, *init) == project
    cli(cmd, env, "project", "init", "--name", "Другой", failure="initialization_conflict")
    assert project["projectId"] != project["actorId"]
    body = "# Справочник\n## Начало\nСтарт 🚀\n### Часть\nОдин\n## Архив\n" + "История. " * 500
    edited = body + "\n## Изменение\nНовый текст"
    create = dict(title="Выпустить версию", clientMutationId="task")
    with Client(cmd, env) as c:
        assert c.call("project_resume")["project"] == project
        for field in ("project", "actorId", "projectId"):
            c.reject("work_create", "invalid_input", **create, **{field: "x"})
        assert c.call("work_find")["items"] == []
        for key in ("guide", "alpha", "beta"):
            doc = c.call("knowledge_create", key=key, title=key.title(), body=body,
                         clientMutationId="new-"+key)
            assert doc == {"key": key, "version": 1, "replayed": False}
        outlines = c.call("knowledge_read", records=[dict(key=k, body="outline") for k in ("beta","none","guide")])["records"]
        assert outlines[1]["error"] == "resource_unavailable"
        assert outlines[2] == record(c,"guide",body="outline")
        assert [h["title"] for h in outlines[2]["headings"]] == ["Справочник", "Начало", "Часть", "Архив"]
        section=dict(sections=["Начало"],expectedVersion=1)
        assert record(c,"guide",body=section)["sections"][0]["content"] == "## Начало\nСтарт 🚀\n### Часть\nОдин"
        patch=dict(key="guide",patch={"body":edited},expectedVersion=1)
        assert c.call("knowledge_update", **patch, clientMutationId="edit")["version"]==2
        assert c.call("knowledge_update", **patch, clientMutationId="edit")["replayed"]
        c.reject("knowledge_update", "version_conflict", **patch, clientMutationId="stale")
        assert record(c,"guide",body="outline")["headings"][-1]["title"]=="Изменение"
        assert record(c,"guide",body=section)["error"]=="version_conflict"
        if "--sqlite" in cmd:
            # Simulate failure after allocating an item and writing its task and activity.
            db = sqlite3.connect(cmd[-1])
            db.execute("""CREATE TRIGGER reject_receipt BEFORE INSERT ON receipts
                          BEGIN SELECT RAISE(ABORT, 'simulated failure'); END""")
            assert c.call("work_create", **create)["error"]["code"] == "storage_error"
            assert c.call("project_resume")["work"] == []
            assert db.execute("SELECT count(*) FROM activity").fetchone() == (0,)
            assert db.execute("SELECT next_item FROM work_state").fetchone() == (1,)
            db.execute("DROP TRIGGER reject_receipt")
            db.close()
        assert c.call("work_create", **create)["item"] == 1
        assert c.call("work_create", **create)["replayed"]
        assert c.call("work_create", title="Другое", clientMutationId="task")["error"]["code"] == "idempotency_conflict"
        def link(key):
            return c.call("project_relation_update", action={"type":"add","from":{"type":"work","item":1},
                          "to":{"type":"knowledge","key":key},"kind":"references"},clientMutationId="link")
        assert link("none")["error"]["code"] == "resource_unavailable"
        assert link("guide")["changed"]
        c.reject("work_execute", "invalid_transition", item=1, action=dict(type="accept", reportId="missing"),
                 expectedVersion=1, clientMutationId="bad")
        c.reject("work_execute", "version_conflict", item=1, action=dict(type="start"), expectedVersion=2,
                 clientMutationId="stale")
        for v, (action, state) in enumerate([("start", "in_progress"), ("submit", "review"),
                                             ("accept", "done")], 1):
            args = dict(item=1, action=dict(type=action), expectedVersion=v, clientMutationId=action)
            if action == "submit":
                args["action"]["report"] = dict(type="new",result="Готово",verification="Проверено")
            if action == "accept":
                args["action"]["reportId"] = out["result"]["reportId"]
            out = c.call("work_execute", **args)
            assert out["status"] == state and out["version"] == v+1, out
        before = c.call("project_resume")
    assert cli(cmd, env, "project", "resume") == before
    start = time.perf_counter_ns()
    with Client(cmd, env) as c:
        assert c.call("project_resume") == before
        cold = (time.perf_counter_ns()-start)/1e6
        assert c.call("work_create", **create)["replayed"]
        assert record(c,"guide",body="full")["body"]["content"] == edited
        card = card_of(c,1)
        assert card["status"] == "done" and card["result"]["state"] == "accepted" and card["knowledge"] == ["guide"]
        report=c.call("work_get",items=[dict(item=1,read={"type":"current_report"})])["items"][0]["report"]
        assert report["result"]=="Готово" and report["reportId"]==card["result"]["reportId"]
        history = c.call("work_get",items=[dict(item=1,read={"type":"activity"})])["items"][0]["activity"]
        events = [x["event"] for x in history]
        assert events == ["accepted", "submitted", "started", "linked", "created"]
        assert all(x["actorId"] == project["actorId"] for x in history)
        with Client(cmd, env) as second, ThreadPoolExecutor(2) as pool:
            def duplicate(client):
                return client.call("work_create", title="Race", clientMutationId="race")
            pair = list(pool.map(duplicate, [c, second]))
            assert sorted(x["replayed"] for x in pair) == [False, True], pair
            assert all(x["item"] == 2 for x in pair)
            def competing(client):
                return client.call("work_execute", item=2, expectedVersion=1, action=dict(type="start"),
                                   clientMutationId="a" if client is c else "b")
            changes = list(pool.map(competing, [c, second]))
            assert sum(x.get("version")==2 for x in changes)==1, changes
            assert sum(x.get("error",{}).get("code")=="version_conflict" for x in changes)==1
        assert c.call("work_create", title="Third", clientMutationId="third")["item"] == 3
        assert card_of(c,1)["orderVersion"]==card["orderVersion"]+2
        card=card_of(c,1)
        rows = c.call("work_get", items=[{"item":3},{"item":99},{"item":1,"read":{"type":"card","recentActivity":1}}])["items"]
        assert rows[0]["item"]==3 and rows[1]["error"]=="resource_unavailable" and rows[2]["card"]==card
        assert rows[2]["activity"]==history[:1]
        c.reject("work_get", "duplicate_work_read", items=[dict(item=1)] * 2)
        c.reject("knowledge_read", "expected_1_to_10_unique_ids",
                 records=[dict(key=f"note-{i}") for i in range(11)])
        timing = measurements(c, count, edited)
        result = {"process_rss_kib": rss(c.p.pid), "restart_to_resume_ms": round(cold, 2),
                  "measurements": timing, "events": events, "checks": "passed"}
        snapshot = c.call("project_resume")
        assigned=[task for task in snapshot["work"] if "assigneeUserId" in task]
        assert any(task["item"]==1 for task in assigned)
        for task in assigned:
            assert task["assigneeUserId"] == project["actorId"]
            task["assigneeUserId"]="self"
        del snapshot["project"]["projectId"], snapshot["project"]["actorId"]
        big = None
        if large:
            start = time.perf_counter_ns()
            for i in range(4, 501):
                doc = c.call("knowledge_create", key=f"note-{i:04d}", title=f"Note {i}",
                             body=body, clientMutationId=f"doc-{i}")
                assert doc["version"] == 1
            for i in range(4, 1001):
                task = c.call("work_create", title=f"Task {i}", clientMutationId=f"task-{i}")
                assert task["item"] == i
            seed = (time.perf_counter_ns() - start) / 1e6
            big = c.call("project_resume")
            del big["project"]["projectId"], big["project"]["actorId"]
            assert len(big["work"]) == len(big["knowledge"]) == 10
            assert big["work"][0]["item"] == 1000
            assert card_of(c,1000)["title"] == "Task 1000"
            assert record(c,"note-0500")["title"] == "Note 500"
            result["large"] = {"tasks": 1000, "records": 500, "seed_ms": round(seed, 2),
                               "measurements": measurements(c, count, edited), "process_rss_kib": rss(c.p.pid)}
            if analyze:
                analyze()
                assert c.call("project_resume")["work"] == big["work"]
                result["large"]["resume_after_analyze"] = measurements(c, count, edited, resume_only=True)["resume"]
        assert card["assigneeUserId"]==project["actorId"] and card["cycleId"]==report["cycleId"]
        del card["assigneeUserId"],card["cycleId"],card["result"]["reportId"]
        return result, (snapshot, card, events, outlines, big)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true", help="also launch temporary PostgreSQL")
    parser.add_argument("--large", action="store_true", help="extend to 500 notes and 1000 tasks")
    parser.add_argument("--samples", type=int, default=50)
    options = parser.parse_args()
    if options.samples < 1:
        parser.error("Use a positive sample count")
    summary = {"samples": options.samples, "binary_bytes": BIN.stat().st_size}
    with tempfile.TemporaryDirectory(prefix="fourdt-") as tmp:
        root = Path(tmp)
        other = root / "foreign.sqlite"
        conn = sqlite3.connect(other)
        conn.execute("CREATE TABLE unrelated (id INTEGER)")
        conn.close()
        original = other.read_bytes()
        cli([BIN, "--sqlite", other], ENV, "project", "init", "--name", "Test", failure="database_occupied")
        assert other.read_bytes() == original
        summary["sqlite"], first = run_backend([BIN, "--sqlite", root/"local db.sqlite"], ENV, options.samples, options.large)
        if options.both:
            with postgres(root) as (cmd, env, analyze):
                summary["postgres"], second = run_backend(cmd, env, options.samples, options.large, analyze)
                assert first == second
                summary["matching_snapshots"] = True
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
