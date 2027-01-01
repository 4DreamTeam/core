"""Public Work history and backup invariants. Run via recovery.py on fresh databases."""
import gzip
import hashlib
import json
import sqlite3
import subprocess
from concurrent.futures import ThreadPoolExecutor

from experiment import BIN, ENV, pg_tool, Client, record, cli, knowledge_ids, schema_objects
from knowledge import create, change
from work import Work

MATERIAL = dict(type="knowledge", key="guide", label="evidence")
REPORT = dict(result="Done", verification="Checked", materials=[
    MATERIAL, dict(type="work", item=1, label="first"),
    dict(type="url", url="https://example.org/", label="site")])
SAVE = dict(item=3, expectedVersion=1, clientMutationId="save",
            action=dict(type="report", report=REPORT))


def check_pin(client, report, record_id, version, text_version):
    pin, *others = report["materials"]
    assert pin["recordId"] == record_id, (
        "guide recordId", "expected", record_id, "received", pin["recordId"])
    expected = dict(MATERIAL, recordId=record_id, version=version, textVersion=text_version)
    assert pin == expected, ("saved Knowledge pin", "expected", expected, "received", pin)
    assert others == REPORT["materials"][1:]
    text = client.call("knowledge_activity", action="get_revision", key=pin["key"],
                       version=pin["textVersion"])
    assert text["record"]["body"] == f"body-{text_version}"


def check_state(cmd, env, expected, *, advance=False):
    with Client(cmd, env) as c:
        w = Work(c)
        history, ids, original, guide_id, resolve, resolved = expected
        assert knowledge_ids(cmd, env)["guide"] == guide_id, "guide identity changed after restart or restore"
        assert w.pages(3, "activity") == history
        opened = [e for e in reversed(history) if e["event"] == "blocker_created"]
        question = opened[0]["details"]["blockerId"]
        answers = w.pages(3, "blocker_answers", blockerId=question)[::-1]
        assert [a["body"] for a in answers] == ["Checking", "Yes"]
        assert [a["resolved"] for a in answers] == [False, True]
        assert [a["body"] for a in answers] == [
            e["details"]["body"] for e in reversed(history) if e["event"] == "blocker_answered"]
        assert len(w.pages(3, "blockers", cycleId=opened[0]["cycleId"])) == 1
        cancelled = w.pages(3, "blockers", cycleId=opened[1]["cycleId"])
        assert len(cancelled) == 2 and all(b["resolution"]["type"] == "task_cancelled" for b in cancelled)
        assert w.get(3)["primaryAttention"] == "blockers_cleared" and w.get(3)["status"] == "blocked"
        assert w.get(4)["openBlockers"] == 1
        assert w.get(3)["knowledge"] == ["guide"]
        live = record(c, w.get(3)["knowledge"][0], body="full")
        assert live["version"] == 11 and live["body"]["content"] == "body-11"
        first, second, third = [w.get(3, "report", reportId=rid) for rid in ids]
        assert first["review"]["type"] == "rework" and second["review"]["type"] == "accept"
        assert third["review"] is None and third["current"] and not first["current"]
        for report, version, text_version in [(first, 3, 3), (second, 8, 8), (third, 10, 8)]:
            check_pin(c, report, guide_id, version, text_version)
        print(cmd[1], "saved materials match the original guide recordId and texts at 3, 8 and 8")
        assert c.call("work_execute", **SAVE) == dict(original, replayed=True)
        assert c.call("work_blocker", **resolve) == dict(resolved, replayed=True)
        assert c.call("work_create", title="One", clientMutationId="new-0")["replayed"]
        assert w.pages(3, "activity") == history and len(w.pages(3, "reports")) == 3
        if advance:
            start = dict(item=3, expectedVersion=w.get(3)["version"],
                         clientMutationId="resume-restored", action=dict(type="start"))
            resumed = w.call("work_execute", **start)
            assert resumed["status"] == "in_progress"
            assert w.call("work_execute", **start) == dict(resumed, replayed=True)
            assert w.pages(3, "activity")[1:] == history
            assert w.call("work_create", title="Next", clientMutationId="next")["item"] == 6
            assert w.change(6, "complete")["status"] == "done"
    assert cli(cmd, env, "storage", "doctor")["nextItem"] == (7 if advance else 6)


def seed(cmd, env):
    cli(cmd, env, "project", "init", "--name", "History")
    with Client(cmd, env) as c, Client(cmd, env) as other:
        w = Work(c)
        create(c, "guide", body="body-1")
        guide_id = knowledge_ids(cmd, env)["guide"]
        def edit(n):
            assert change(c, "guide", n-1, f"edit-{n}", body=f"body-{n}")["version"] == n
        edit(2)
        edit(3)
        assert w.new("One") == 1
        w.change(1, "comment", "activity", body="Seen")
        submitted = w.change(1, "submit", report=dict(REPORT, type="new"))
        w.change(1, "accept", reportId=submitted["result"]["reportId"])
        events = w.pages(1, "activity")[::-1]
        assert [(e["seq"], e["version"]) for e in events] == [(1, 1), (2, 1), (3, 2), (4, 3)]
        assert [e["event"] for e in events] == ["created", "comment", "submitted", "accepted"]
        assert [(e["basisVersion"], e["outcomeVersion"]) for e in events] == [(1, 1), (1, 1), (1, 2), (1, 3)]
        assert all(e["cycleId"] == submitted["cycleId"] and e["actorId"] and e["at"] for e in events)
        assert w.new("Two") == 2
        w.change(2, "complete")
        w.change(2, "archive", "archive")
        c.reject("work_create", "invalid_title", title=" ", clientMutationId="rejected")
        assert w.new("Three", requiresReview=True) == 3
        assert w.change(2, "restore", "archive")["item"] == 2
        w.call("project_relation_update", action={"type":"add", "kind":"references",
               "from":{"type":"work", "item":3}, "to":{"type":"knowledge", "key":"guide"}},
               clientMutationId="link")
        assert w.get(3)["version"] == 1 and record(c, w.get(3)["knowledge"][0])["version"] == 3
        variant = next(t for t in schema_objects(c.schemas["work_execute"])
                       if t["properties"].get("type", {}).get("const") == "knowledge")
        assert set(variant["properties"]) == {"type", "key", "label"} and not variant["additionalProperties"]
        for field in ("recordId", "version", "textVersion"):
            forged = dict(REPORT, materials=[dict(MATERIAL, **{field: guide_id if field == "recordId" else 3})])
            c.reject("work_execute", "invalid_input", **dict(SAVE, action=dict(type="report", report=forged)))
        assert w.get(3)["version"] == 1 and w.pages(3, "reports") == []
        original = w.call("work_execute", **SAVE)
        rid = original["result"]["reportId"]
        assert c.call("work_execute", **dict(SAVE, clientMutationId="stale"))["error"]["code"] == "version_conflict"
        assert c.call("work_execute", **dict(SAVE, expectedVersion=2))["error"]["code"] == "idempotency_conflict"
        before = w.get(3)
        for n in range(4, 9):
            edit(n)
        assert w.get(3) == before and record(c, "guide")["version"] == 8
        assert w.call("work_execute", **SAVE) == dict(original, replayed=True)
        w.change(3, "start")
        send = w.change(3, "submit", report=dict(type="existing", reportId=rid))
        first = w.get(3, "current_report")
        assert first == w.get(3, "report", reportId=rid) and first["version"] == 2 < send["version"]
        check_pin(c, first, guide_id, 3, 3)
        blocker = w.change(3, "create", "blocker", blocker=dict(type="input_required", question="Ready?"))
        w.change(3, "answer", "blocker", blockerId=blocker["blockerId"], body="Checking")
        w.change(3, "start", error="open_blockers")
        w.change(3, "answer", "blocker", blockerId=blocker["blockerId"], body="Yes", resolve=True)
        assert w.change(3, "start")["status"] == "review"
        w.change(3, "rework", reportId=rid, feedback="Fix")
        second = w.change(3, "submit", report=dict(REPORT, type="new"))["result"]["reportId"]
        check_pin(c, w.get(3, "current_report"), guide_id, 8, 8)
        w.change(3, "accept", reportId=second)
        w.change(3, "start", reason="More")
        question = dict(type="input_required", question="Proceed?")
        external = dict(type="external", reason="Test", resolutionCondition="Pass")
        w.change(3, "create", "blocker", blocker=question, previousBlockerId=blocker["blockerId"])
        w.change(3, "create", "blocker", blocker=external)
        w.change(3, "cancel", reason="Later")
        w.change(3, "start", reason="Continue")
        archive = dict(action="archive", key="guide", expectedVersion=8)
        token = w.call("knowledge_archive", **dict(archive, action="preview"))["preview"]["token"]
        w.call("knowledge_archive", **archive, token=token, confirm=True, clientMutationId="hide")
        assert not w.get(3)["knowledge"]
        check_pin(c, w.get(3, "report", reportId=rid), guide_id, 3, 3)
        assert w.call("knowledge_archive", action="list")["total"] == 1
        w.call("knowledge_archive", action="restore", key="guide", expectedVersion=9, clientMutationId="show")
        third = w.change(3, "report", report=REPORT)["result"]["reportId"]
        check_pin(c, w.get(3, "current_report"), guide_id, 10, 8)
        with ThreadPoolExecutor(2) as pool:
            def add(client):
                return client.call("work_create", title="Parallel", clientMutationId="a" if client is c else "b")["item"]
            assert sorted(pool.map(add, [c, other])) == [4, 5]
            race = pool.submit(other.call, "work_execute", **dict(SAVE, item=4, clientMutationId="race"))
            edit(11)
            assert race.result()["version"] == 2
        concurrent = w.get(4, "current_report")
        v = concurrent["materials"][0]["version"]
        assert v in (10, 11)
        check_pin(c, concurrent, guide_id, v, 8 if v == 10 else 11)
        manual = w.change(3, "create", "blocker", blocker=external)
        resolve = dict(item=3, expectedVersion=manual["version"], clientMutationId="resolve-external",
                       action=dict(type="resolve", blockerId=manual["blockerId"], resolution="Passed"))
        resolved = w.call("work_blocker", **resolve)
        assert resolved["changed"] and not resolved["replayed"]
        for _ in range(2):
            w.dep(4, 5)
            w.dep(4, 5, "remove")
        w.change(4, "create", "blocker", blocker=question)
        w.change(4, "start", error="open_blockers")
        history = w.pages(3, "activity")
        assert len({event["cycleId"] for event in history}) == 3
        assert [e["seq"] for e in history] == list(range(len(history), 0, -1))
        print(cmd[1], "events 1/1/2/3, archive #2, races, delayed submission, 3 cycles, pins 3/8/10 passed")
        return history, (rid, second, third), original, guide_id, resolve, resolved


def damaged(raw, table, selector, field, new_value):
    """Change a single fact in an otherwise valid archive and emit matching SQL."""
    lines = gzip.decompress(raw).splitlines(keepends=True)
    assert lines[0] == b"4dt-backup/1 schema=8\n"
    if table == "gap":
        # Remove task 2 and only its owned rows. Leave every surviving identity
        # and the high-water mark intact, with no dangling foreign keys.
        tables = ("activity", "work_cycles", "work_terms", "tasks")
        for i, line in enumerate(lines):
            if line.startswith(b"@"):
                name, columns = line[1:].decode().split()
                fields = columns.split(",")
            elif line.startswith(b"[") and name in tables and json.loads(line)[fields.index("item")] == 2:
                lines[i] = b""
        sql = ";".join(f"DELETE FROM {t} WHERE item=2" for t in tables)
        return pack(lines), sql
    marker = next(i for i, line in enumerate(lines) if line.startswith(f"@{table} ".encode()))
    fields = lines[marker].decode().split()[1].split(",")
    where = " AND ".join(f"{key}={value!r}" for key, value in selector.items()) or "1=1"
    matches = 0
    for i in range(marker+1, len(lines)):
        if not lines[i].startswith(b"["):
            break
        row = json.loads(lines[i])
        if any(row[fields.index(k)] != v for k, v in selector.items()):
            continue
        matches += 1
        if field == "extra":
            # A well-formed additional row with no corresponding event.
            row[fields.index("seq")] = 99
            data = json.loads(row[fields.index("data")])
            if table == "work_blockers":
                row[fields.index("blocker_id")] = new_value
                data["blockerId"] = new_value
            else:
                data["answerId"] = new_value
            row[fields.index("data")] = json.dumps(data)
            literals = ["NULL" if v is None else repr(v) for v in row]
            sql = f"INSERT INTO {table} ({','.join(fields)}) VALUES ({','.join(literals)})"
            lines[i] += json.dumps(row).encode()+b"\n"
        elif field is None:
            sql = f"DELETE FROM {table} WHERE {where}"
            lines[i] = b""
        else:
            value = new_value
            if callable(value):
                saved = json.loads(row[fields.index(field)])
                value(saved)
                value = json.dumps(saved, separators=(",", ":"))
            assert row[fields.index(field)] != value
            row[fields.index(field)] = value
            literal = "NULL" if value is None else "'" + str(value).replace("'", "''") + "'"
            sql = f"UPDATE {table} SET {field}={literal} WHERE {where}"
            lines[i] = json.dumps(row).encode()+b"\n"
    assert matches == 1
    return pack(lines), sql


def pack(lines):
    payload = b"".join(lines[:-1])
    checksum = hashlib.sha256(payload).hexdigest()
    return gzip.compress(payload + f"sha256 {checksum}\n".encode())


def rejected(cmd, env, reason, *args):
    cli(cmd, env, *args, failure=reason)


def cases(history):
    cycle = history[0]["cycleId"]
    a = dict(item=1, seq=1)
    r = dict(item=1)
    older = dict(item=3, ordinal=1)
    yield "event NULL", "activity", a, "task_version", None, "restore_failed"
    yield "report NULL", "work_reports", r, "version", None, "restore_failed"
    yield "missing event version", "activity", a, "event", lambda e: e.pop("version"), "invalid_event"
    yield "missing report version", "work_reports", r, "data", lambda d: d.pop("version"), "invalid_report_snapshot"
    yield "report v999", "work_reports", r, "version", 999, "missing_report_at_version"
    yield "lost decision", "work_reviews", r, None, None, "invalid_review_decision"
    yield "lost acceptance", "activity", dict(item=1, seq=4), None, None, "incomplete_task_history"
    yield "prior decision", "work_reviews", dict(item=3, report_id=next(e["details"]["reportId"] for e in history if e["event"] == "rework")), None, None, "invalid_review_decision"
    yield "foreign cycle", "work_reports", older, "cycle_id", cycle, "invalid_report_snapshot"
    yield "report text", "work_reports", older, "data", lambda d: d.update(result="Different"), "report_evidence_mismatch"
    yield "material order", "work_reports", older, "data", lambda d: d["materials"].reverse(), "report_evidence_mismatch"
    yield "basis", "work_reports", older, "basis_snapshot", lambda b: b["definition"].update(title="Else"), "report_evidence_mismatch"
    yield "basis number", "work_reports", older, "basis_version", 99, "invalid_report_snapshot"
    yield "earlier version", "work_reports", older, "data", lambda d: d["materials"][0].update(version=2, textVersion=2), "invalid_report_binding"
    yield "record", "work_reports", older, "data", lambda d: d["materials"][0].update(recordId=cycle), "invalid_report_binding"
    yield "text", "work_reports", dict(item=3, ordinal=3), "data", lambda d: d["materials"][0].update(textVersion=10), "invalid_report_binding"
    yield "boundary", "work_reports", older, "knowledge_seq", 1, "invalid_report_binding"
    yield "actor", "activity", a, "actor_id", cycle, "invalid_event"
    yield "time", "activity", a, "at_us", 1000, "invalid_event"
    yield "decision", "work_reviews", r, "decision", lambda d: d.update(type="rework"), "invalid_review_decision"
    yield "result", "tasks", r, "snapshot", lambda d: d["result"].update(state="completed"), "invalid_task_outcome"
    yield "cycle", "work_cycles", r, "outcome", "cancelled", "invalid_cycle_outcome"
    yield "gap", "gap", {}, None, None, "task_number_gap"
    yield "counter", "work_state", {}, "next_item", 9, "invalid_numbering"

    question = dict(item=3, seq=1)
    waiting = dict(item=4, seq=3)
    first = next(e for e in reversed(history) if e["event"] == "blocker_created")
    reply = next(e for e in history if e["event"] == "blocker_answered")
    yield "lost open blocker", "work_blockers", waiting, None, None, "missing_blocker"
    yield "extra blocker", "work_blockers", waiting, "extra", cycle, "unmatched_history"
    yield "wrong blocker ID", "activity", dict(item=3, seq=first["seq"]), "event", lambda e: e["details"].update(blockerId=cycle), "missing_blocker"
    yield "blocker cycle", "work_blockers", question, "cycle_id", cycle, "missing_blocker"
    yield "blocker order", "work_blockers", waiting, "seq", 9, "missing_blocker"
    for key, value in [("question", "Changed?"), ("actorId", cycle), ("at", 1), ("cycleId", cycle)]:
        yield "blocker "+key, "work_blockers", question, "data", lambda d, k=key, v=value: d.update({k: v}), "invalid_blocker"
    yield "prior blocker", "work_blockers", dict(item=3, seq=2), "data", lambda d: d.update(previousBlockerId=None), "invalid_blocker"
    yield "dependency", "work_blockers", dict(item=4, seq=1), "dependency", 1, "invalid_dependency_blocker"
    yield "lost answer", "work_answers", question, None, None, "missing_answer"
    yield "extra answer", "work_answers", question, "extra", cycle, "unmatched_history"
    yield "answer order", "work_answers", question, "seq", 9, "missing_answer"
    yield "answer target", "activity", dict(item=3, seq=reply["seq"]), "event", lambda e: e["details"].update(blockerId=cycle), "blocker_not_open"
    for key, value in [("body", "Changed"), ("actorId", cycle), ("at", 1), ("resolved", True), ("answerId", "invalid")]:
        yield "answer "+key, "work_answers", question, "data", lambda d, k=key, v=value: d.update({k: v}), "invalid_answer"
    for name, item, seq in [("answer", 3, 1), ("cancelled", 3, 2), ("manual", 3, 4), ("automatic", 4, 2)]:
        yield name+" resolution", "work_blockers", dict(item=item, seq=seq), "resolution", lambda d: d.update(reason="Other"), "invalid_blocker_resolution"
    yield "invented resolution", "work_blockers", waiting, "resolution", "{}", "unexpected_blocker_resolution"
    comment = dict(item=1, seq=2)
    yield "missing comment", "activity", comment, "event", lambda e: e["details"].pop("body"), "invalid_comment"
    for label, body in [("blank", "  "), ("wrong type", 1), ("too long", "a"*65537), ("NUL", "a\0b")]:
        yield label+" comment", "activity", comment, "event", lambda e, v=body: e["details"].update(body=v), "invalid_comment"


def check_files(root, cmd, env, pg_root=None):
    expected = seed(cmd, env)
    transfer(root, cmd, env)
    check_state(cmd, env, expected)
    backup = root/"valid.4dt"
    cli(cmd, env, "storage", "backup", "--file", backup)
    original = backup.read_bytes()
    assert cli([BIN], ENV, "storage", "verify", "--file", backup)["nextItem"] == 6
    target = [BIN, "--sqlite", root/"recovered.sqlite"]
    if pg_root:
        pg_args = ["-h", pg_root, "-p", "55432", "-U", "fourdt"]
        def database(name, template="template0"):
            subprocess.run([pg_tool("createdb"), *pg_args, "-T", template, name], check=True, env=ENV)
            return dict(env, FOURDT_POSTGRES_URL=env["FOURDT_POSTGRES_URL"].replace("/core_test?", f"/{name}?"))
        def sql(name, statement, *, blocked=False):
            res = subprocess.run([pg_tool("psql"), "-XAtq", *pg_args, "-d", name, "-v", "ON_ERROR_STOP=1",
                                  "-c", "SET search_path TO fourdt_core, pg_temp; "+statement],
                                 env=ENV, capture_output=True, text=True, timeout=15)
            if blocked:
                assert res.returncode and "not-null constraint" in res.stderr, res.stderr
            else:
                assert res.returncode == 0, res.stderr
            return res.stdout.strip()
        dest = database("recovered")
    for i, (name, table, selector, field, value, reason) in enumerate(cases(expected[0])):
        bad = root/"bad.4dt"
        altered, statement = damaged(original, table, selector, field, value)
        bad.write_bytes(altered)
        blocked = value is None and field is not None
        if table == "gap":
            table = "tasks"
        watched = sorted({table, "tasks", "activity", "receipts", "work_blockers", "work_answers",
                          "work_terms", "knowledge_terms"})
        if pg_root:
            db = f"copy_{i}"
            source, options = cmd, database(db, "core_test")
            sql(db, statement, blocked=blocked)
            def snapshot():
                return sql(db, " UNION ALL ".join(
                    f"SELECT '{t}', row_to_json(r)::text FROM {t} r" for t in watched) + " ORDER BY 1,2")
            def alter(statement):
                sql(db, statement)
        else:
            source, options = [BIN, "--sqlite", root/f"copy-{i}.sqlite"], ENV
            with sqlite3.connect(cmd[-1]) as src, sqlite3.connect(source[-1]) as con:
                src.backup(con)
                con.execute("PRAGMA foreign_keys=ON")
                try:
                    if name == "gap":
                        con.executescript(statement)
                    else:
                        assert con.execute(statement).rowcount == 1 and not blocked
                except sqlite3.IntegrityError as error:
                    assert blocked and "NOT NULL" in str(error)
            def snapshot():
                with sqlite3.connect(source[-1]) as con:
                    return [sorted(con.execute(f"SELECT * FROM {t}"), key=repr) for t in watched]
            def alter(statement):
                with sqlite3.connect(source[-1]) as con:
                    con.execute(statement)
        if blocked:
            assert cli(source, options, "storage", "doctor")["ok"]
        else:
            before = snapshot()
            for args in [("storage", "doctor",), ("storage", "reindex",), ("storage", "backup", "--file", root/"forbidden.4dt")]:
                rejected(source, options, reason, *args)
                assert snapshot() == before and not (root/"forbidden.4dt").exists()
            if name == "lost open blocker":
                with Client(source, options) as c:
                    w = Work(c)
                    attempt = dict(item=4, expectedVersion=w.get(4)["version"],
                                   clientMutationId="resume-lost", action=dict(type="start"))
                    assert c.call("work_execute", **attempt)["error"]["code"] == reason
                assert snapshot() == before
                # Force an earlier index write and prove rollback on the later Work error.
                alter("DELETE FROM knowledge_terms")
                damaged_index = snapshot()
                assert damaged_index != before
                rejected(source, options, reason, "storage", "reindex")
                assert snapshot() == damaged_index
                print(cmd[1], "lost blocker still rejected after reindex, start refused, earlier writes rolled back")
        rejected([BIN], ENV, reason, "storage", "verify", "--file", bad)
        rejected(target, ENV, reason, "storage", "restore", "--file", bad)
        with sqlite3.connect(target[-1]) as con:
            assert not con.execute("SELECT name FROM sqlite_schema").fetchall()
        if pg_root:
            rejected(cmd, dest, reason, "storage", "restore", "--file", bad)
            assert sql("recovered", "SELECT count(*) FROM pg_namespace WHERE nspname='fourdt_core'") == "0"
        assert bad.read_bytes() == altered and backup.read_bytes() == original
        print(cmd[1], name, "DDL" if blocked else "doctor/reindex/backup", "verify/restore", reason, flush=True)
    # A derived attention rank alone remains repairable.
    statement = "UPDATE tasks SET attention=9 WHERE item=4"
    if pg_root:
        sql("core_test", statement)
    else:
        with sqlite3.connect(cmd[-1]) as con:
            con.execute(statement)
    rejected(cmd, env, "work_attention_mismatch", "storage", "doctor")
    assert cli(cmd, env, "storage", "reindex")["reindexed"]
    check_state(cmd, env, expected)
    print(cmd[1], "attention-only damage repaired, open question and explicit resume preserved")
    old = root/"unsupported.4dt"
    lines = gzip.decompress(original).splitlines(keepends=True)
    lines[0] = b"4dt-backup/1 schema=7\n"
    old.write_bytes(pack(lines))
    rejected([BIN], ENV, "unsupported_backup", "storage", "verify", "--file", old)
    rejected(target, ENV, "unsupported_backup", "storage", "restore", "--file", old)
    if pg_root:
        rejected(cmd, dest, "unsupported_backup", "storage", "restore", "--file", old)
    cli(target, ENV, "storage", "restore", "--file", backup)
    check_state(target, ENV, expected, advance=True)
    if pg_root:
        cli(cmd, dest, "storage", "restore", "--file", backup)
        check_state(cmd, dest, expected, advance=True)
    check_state(cmd, env, expected)
    print(cmd[1], "history, decisions, replay after restart and restore, next #6 passed", flush=True)

    # Fail at the last write. The same request must still be executable.
    if pg_root:
        sql("core_test", """CREATE FUNCTION reject_test() RETURNS trigger LANGUAGE plpgsql AS
                $$BEGIN RAISE EXCEPTION 'test'; END$$;
                CREATE TRIGGER reject_report BEFORE INSERT ON receipts
                FOR EACH ROW WHEN (NEW.mutation_id='fault') EXECUTE FUNCTION reject_test()""")
    else:
        with sqlite3.connect(cmd[-1]) as con:
            con.execute("""CREATE TRIGGER reject_report BEFORE INSERT ON receipts WHEN NEW.mutation_id='fault'
                           BEGIN SELECT RAISE(ABORT, 'test'); END""")
    req = dict(SAVE, item=5, clientMutationId="fault")
    with Client(cmd, env) as c:
        w = Work(c)
        before = w.get(5)
        assert c.call("work_execute", **req)["error"]["code"] == "storage_error"
        assert w.get(5) == before and not w.pages(5, "reports") and len(w.pages(5, "activity")) == 1
    assert cli(cmd, env, "storage", "doctor")["nextItem"] == 6
    if pg_root:
        sql("core_test", "DROP TRIGGER reject_report ON receipts")
    else:
        with sqlite3.connect(cmd[-1]) as con:
            con.execute("DROP TRIGGER reject_report")
    with Client(cmd, env) as c:
        assert not c.call("work_execute", **req)["replayed"]
        assert c.call("work_execute", **req)["replayed"]
        assert len(Work(c).pages(5, "reports")) == 1
    assert cli(cmd, env, "storage", "doctor")["ok"]
    print(cmd[1], "late receipt failure rolled back report, event and task. Retry passed")


def transfer(root, cmd, env):
    # Export state v11 without its edit trail, archive actions or Work.
    bundle = root/"state.json"
    cli(cmd, env, "knowledge", "export", "--root", "guide", "--file", bundle)
    docs = json.loads(bundle.read_bytes())["records"]
    assert docs == [dict(key="guide", title="guide", body="body-11", summary=None, tags=[])]
    target = [BIN, "--sqlite", root/"import.sqlite"]
    cli(target, ENV, "project", "init", "--name", "Import")
    def load(mid, *extra):
        args = ("knowledge", "import", "apply", "--file", bundle)
        plan = cli(target, ENV, "knowledge", "import", "preview", "--file", bundle)
        return cli(target, ENV, *args, "--plan-hash", plan["planHash"], "--mutation-id", mid, *extra)
    assert load("fresh")["created"] == 1
    with Client(target, ENV) as c:
        imported = record(c, "guide", body="full")
        assert imported["version"] == 1 and imported["body"]["content"] == "body-11"
        history = c.call("knowledge_activity", key="guide", action="list")
        assert len(history["items"]) == 1 and history["items"][0]["action"] == "created", history
        assert change(c, "guide", 1, "local", body="local")["version"] == 2
        choices = root/"choices.json"
        choices.write_text(json.dumps(dict(guide={"action":"overwrite"})))
        assert load("overwrite", "--resolutions", choices)["updated"] == 1
        assert load("unchanged")["updated"] == 0
        assert record(c, "guide")["version"] == 3
        assert c.call("knowledge_activity", action="get_revision", key="guide", version=2)["record"]["body"] == "local"
    assert cli(target, ENV, "storage", "doctor")["tasks"] == 0
    print(cmd[1], "Knowledge transfer v11 -> v1, local v2 kept, overwrite v3, unchanged import passed")


if __name__ == "__main__":
    raise SystemExit("Run these scenarios via python3 -B tests/recovery.py --both")
