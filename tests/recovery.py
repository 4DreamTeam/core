"""Black-box resilience tests. All files and PostgreSQL instances are disposable."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time

from experiment import BIN, ENV, META, pg_tool, Client, postgres, cli
from work import Work
import project


def contents(path):
    with sqlite3.connect(path) as db:
        tables = db.execute("SELECT name FROM sqlite_schema WHERE type='table'").fetchall()
        return {t: sorted(db.execute(f'SELECT * FROM "{t}"').fetchall(), key=repr) for (t,) in tables}


def setup(cmd):
    cli(cmd, ENV, "project", "init", "--name", "Резервная копия")
    with Client(cmd, ENV) as c:
        w = Work(c)
        w.call("knowledge_create", key="shared", title="Source", body="# Demo\n👋",
               clientMutationId="source")
        w.call("knowledge_create", key="other", title="Note", parentKeys=["shared"],
               clientMutationId="other")
        w.call("project_update", patch={"importantKnowledge":[{"key":"shared","position":0}]},
               expectedVersion=1, reason="Link", clientMutationId="ctx")
        child, parent = w.new(), w.new()
        def order(p):
            return dict(parent=p,version=w.find(parent=p,sort="manual")["orderVersion"])
        w.change(child,"move","plan",parent=parent,placement={"type":"last"},
                 expectedOrders=[order(None),order(parent)])
        w.call("project_relation_update",action={"type":"add","kind":"references",
               "from":{"type":"work","item":child},"to":{"type":"knowledge","key":"shared"}},
               clientMutationId="link")
        r = w.change(child,"submit",report={"type":"new","result":"Done","verification":"test",
                   "materials":[{"type":"knowledge","key":"shared"}]})
        w.change(child,"accept",reportId=r["result"]["reportId"])
        w.change(child,"start",reason="Test cycle")
        q = w.change(child,"create","blocker",blocker={"type":"input_required","question":"Ready?"})
        w.change(child,"answer","blocker",blockerId=q["blockerId"],body="Wait",resolve=False)
        extra = w.new("Extra")
        w.dep(parent,extra)
        w.change(extra,"complete")
        w.change(extra,"archive","archive")
        w.call("knowledge_update", key="shared", expectedVersion=1, clientMutationId="revise",
               reason="After submission", patch={"title":"Source revised"})
        for i in range(70):
            w.change(child,"comment","activity",body=f"Note {i}")
        return w.call("project_resume")


def failures(root, cmd):
    src = cmd[-1]
    before=contents(src)
    with sqlite3.connect(src) as db:
        for table, key in [("tasks","task_id"), ("knowledge","record_id")]:
            try:
                db.execute(f"UPDATE {table} SET {key}='00000000-0000-0000-0000-000000000000'")
            except sqlite3.IntegrityError as error:
                assert "immutable_identity" in str(error)
            else:
                raise AssertionError("mutable UUID")
    assert contents(src)==before
    with sqlite3.connect(src) as db:
        db.execute("""CREATE TRIGGER io_error BEFORE INSERT ON receipts WHEN NEW.mutation_id='abort'
                      BEGIN SELECT RAISE(ABORT, 'test'); END""")
    with Client(cmd,ENV) as c:
        assert c.call("work_create",title="Stop",parent=1,clientMutationId="abort")["error"]["code"]=="storage_error"
    assert contents(src)==before
    for corruption, code in [
        ("UPDATE project_revisions SET bindings='{}' WHERE version=2", "invalid_project_bindings"),
        ("UPDATE project_revisions SET bindings=json_set(bindings,'$.shared.version',7) WHERE version=2", "invalid_project_binding"),
        ("UPDATE project_revisions SET bindings=json_set(bindings,'$.shared.recordId','foreign') WHERE version=2", "invalid_project_binding"),
        ("UPDATE project_revisions SET changed_fields='[]' WHERE version=2", "invalid_project_change"),
        ("""UPDATE project_revisions SET changed_fields='["unknown"]' WHERE version=2""", "invalid_project_change"),
        ("""UPDATE project_revisions SET changed_fields='[{"importantKnowledge":null}]' WHERE version=2""", "invalid_request"),
        ("UPDATE project_revisions SET snapshot=json_set(snapshot,'$.version',17) WHERE version=2", "invalid_project_history"),
        ("UPDATE project_revisions SET knowledge_seq=0 WHERE version=2", "invalid_knowledge_binding"),
        ("DELETE FROM project_revisions WHERE version=1", "invalid_initial_project"),
        ("DELETE FROM project_revisions WHERE version=2", "invalid_project_receipt"),
    ]:
        damaged=root/"damaged.sqlite"
        with sqlite3.connect(src) as db, sqlite3.connect(damaged) as dst:
            db.backup(dst)
            assert dst.execute(corruption).rowcount==1
        cli([BIN,"--sqlite",damaged],ENV,"storage", "doctor", failure=code)
        cli([BIN,"--sqlite",damaged],ENV,"storage", "backup","--file",root/"bad.4dt", failure=code)
        assert not (root/"bad.4dt").exists()
    print("Rejected missing history, wrong identity/version, changed fields and sequence on doctor and backup")
    broken=root/"broken.sqlite"
    broken_cmd=[BIN,"--sqlite",broken]
    with sqlite3.connect(src) as db, sqlite3.connect(broken) as dst:
        db.backup(dst)
        dst.execute("DELETE FROM knowledge_terms")
        dst.execute("DELETE FROM work_terms")
        dst.execute("UPDATE tasks SET search_text=''")
    found = search_results(cmd, ENV)
    assert search_results(broken_cmd, ENV) == [[], []]
    cli(broken_cmd,ENV,"storage", "doctor", failure="knowledge_search_mismatch")
    assert cli(broken_cmd,ENV,"storage", "reindex")["reindexed"]
    assert search_results(broken_cmd, ENV) == found
    assert contents(broken)==before
    with sqlite3.connect(broken) as db:
        db.execute("UPDATE tasks SET title='diverged' WHERE item=1")
    cli(broken_cmd,ENV,"storage", "doctor", failure="task_snapshot_mismatch")
    cli(broken_cmd,ENV,"storage", "reindex", failure="task_snapshot_mismatch")
    cli(broken_cmd,ENV,"storage", "backup","--file",root/"broken.4dt", failure="task_snapshot_mismatch")
    assert not (root/"broken.4dt").exists()
    with sqlite3.connect(broken) as db:
        db.execute("DROP TABLE receipts")
    partial = contents(broken)
    cli(broken_cmd,ENV,"storage", "status", failure="invalid_request")
    cli(broken_cmd,ENV,"project", "init", "--name","Demo", failure="invalid_request")
    assert contents(broken) == partial, "opening a partial schema changed the database"
    if os.name=="posix":
        import resource
        import signal
        dest=root/"limited.4dt"
        def restrict_file():
            resource.setrlimit(resource.RLIMIT_FSIZE,(128,128))
        r=subprocess.run([*cmd,"--json","storage", "backup","--file",dest],env=ENV,capture_output=True,
                         preexec_fn=restrict_file,timeout=30)
        if r.returncode != -signal.SIGXFSZ:
            assert r.returncode == 1 and json.loads(r.stderr)["error"]["code"] == "file_error", r
        assert not dest.exists(), "short write published an incomplete backup"
    assert contents(src)==before
    print("SQLite rollback, snapshot divergence, partial schema, short write and search repair passed")


def send_create(c,data):
    c.p.stdin.write(json.dumps({"jsonrpc":"2.0","id":900,"method":"tools/call",
            "params":{"_meta":META,"name":"work_create","arguments":data}})+"\n")
    c.p.stdin.flush()


def interrupted(cmd,env,root):
    # Keep the writer at a known point before commit. A separate transaction
    # holds a SQLite read lock or a PostgreSQL lock on receipt insertion.
    before=cli(cmd,env,"storage", "doctor")
    c=Client(cmd,env)
    data=dict(title="Interrupted",clientMutationId="interrupt")
    sqlite=cmd[1]=="--sqlite"
    if sqlite:
        blocker=sqlite3.connect(cmd[-1])
        blocker.execute("BEGIN")
        blocker.execute("SELECT count(*) FROM tasks").fetchone()
        def waiting():
            return Path(str(cmd[-1])+"-journal").exists()
    else:
        args=[pg_tool("psql"),"-XAtq","-h",root,"-p","55432","-U","fourdt","-d","core_test","-v","ON_ERROR_STOP=1"]
        blocker=subprocess.Popen(args,env=ENV,text=True,stdin=subprocess.PIPE,stdout=subprocess.PIPE)
        blocker.stdin.write("BEGIN; LOCK TABLE fourdt_core.receipts IN SHARE MODE; SELECT 'ready';\n")
        blocker.stdin.flush()
        assert blocker.stdout.readline().strip()=="ready"
        def waiting():
            sql="SELECT count(*) FROM pg_locks WHERE relation='fourdt_core.receipts'::regclass AND NOT granted"
            return int(subprocess.check_output([*args,"-c",sql],env=ENV,timeout=5))>0
    try:
        send_create(c,data)
        for _ in range(150):
            if waiting():
                break
            time.sleep(.01)
        else:
            raise AssertionError("pre-commit barrier not reached")
    finally:
        c.p.kill()
        c.p.wait(timeout=5)
        if sqlite:
            blocker.close()
        else:
            blocker.stdin.close()
            assert blocker.wait(timeout=5)==0
    assert cli(cmd,env,"storage", "doctor")==before
    with Client(cmd,env) as c:
        assert not c.call("work_find",query="Interrupted")["items"]
        result=c.call("work_create",**data)
        assert not result["replayed"] and result["item"]==before["nextItem"]
        assert c.call("work_create",**data)["replayed"]
    print(cmd[1],"killed before commit, rollback, unlock and retry passed")


def lost_reply(cmd,env):
    # Deliberately discard the response after a second client observes the commit.
    c=Client(cmd,env)
    data=dict(title="Retry",clientMutationId="retry")
    try:
        with Client(cmd,env) as observer:
            send_create(c,data)
            for _ in range(100):
                if observer.call("work_find",query="Retry")["items"]:
                    break
                time.sleep(.01)
            else:
                raise AssertionError("commit not visible")
    finally:
        c.p.kill()
        c.p.wait(timeout=5)
    with Client(cmd,env) as c:
        result=c.call("work_create",**data)
        assert result["replayed"] and result["item"]==4
        assert len(c.call("work_find",query="Retry")["items"])==1
    print(cmd[1],"killed after commit, replay and numbering passed")


def bad_binding(raw):
    """Keep the checksum valid to test the restore-time integrity check."""
    lines = gzip.decompress(raw).splitlines(keepends=True)
    assert lines[0] == b"4dt-backup/1 schema=8\n"
    offset = next(i for i, line in enumerate(lines) if line.startswith(b"@project_revisions "))
    fields = lines[offset].decode().split()[1].split(",")
    for index in range(offset+1, len(lines)):
        row = json.loads(lines[index])
        if row[fields.index("version")] == 2:
            row[fields.index("bindings")] = "{}"
            lines[index] = json.dumps(row).encode()+b"\n"
            payload = b"".join(lines[:-1])
            return gzip.compress(payload+b"sha256 "+hashlib.sha256(payload).hexdigest().encode()+b"\n")
    raise AssertionError("missing project revision")


def pg_sql(root, statement):
    return subprocess.check_output(
        [pg_tool("psql"), "-XAt", "-h", root, "-p", "55432", "-U", "fourdt", "-d", "core_test",
         "-v", "ON_ERROR_STOP=1", "-c", statement], env=ENV, text=True, timeout=15)


def pg_contents(root):
    tables = pg_sql(root, "SELECT tablename FROM pg_tables WHERE schemaname='fourdt_core'").splitlines()
    if not tables:
        return {}
    assert all(t.replace("_", "").isalnum() for t in tables)
    sql = " UNION ALL ".join(
        f"SELECT '{t}', array_to_json(array_agg(r)) FROM fourdt_core.{t} r" for t in tables)
    result = {}
    for line in pg_sql(root, sql).split("\n"):
        if not line:
            continue
        table, rows = line.split("|", 1)
        result[table] = sorted((tuple(r.values()) for r in (json.loads(rows) or [])), key=repr)
    return result


def search_results(cmd, env):
    with Client(cmd, env) as c:
        return [c.call("project_search", scope=scope, query=term)["items"]
                for scope, term in (("knowledge", "Source"), ("work", "Check"))]


def restored(cmd, env, archive, report, original, snapshot):
    assert cli(cmd, env, "storage", "restore", "--file", archive) == report
    assert snapshot() == original
    with Client(cmd, env) as c:
        assert c.call("project_update", patch={"importantKnowledge":[{"key":"shared","position":0}]},
                      expectedVersion=1, reason="Link", clientMutationId="ctx")["replayed"]
        assert c.call("knowledge_create", key="other", title="Note", parentKeys=["shared"],
                      clientMutationId="other")["replayed"]
        assert c.call("work_create", title="Check", clientMutationId="new-0")["replayed"]
    assert snapshot() == original, "replay changed stored rows"
    cli(cmd, env, "storage", "restore", "--file", archive, failure="restore_requires_empty_database")
    assert snapshot() == original, "nonempty destination changed"
    print(archive.name, "->", cmd[1], "all tables, three replays and nonempty refusal passed")


def backups(tmp,both):
    cmd=[BIN,"--sqlite",tmp/"source project.sqlite"]
    expected=setup(cmd)
    original=contents(cmd[-1])
    assert len(original["tasks"]) == 3 and len(original["knowledge"]) == 2
    assert len(original["activity"]) > 70 and original["receipts"]
    file=tmp/"тест.4dt"
    pin, = json.loads(original["work_reports"][0][5])["materials"]
    shared = next(row for row in original["knowledge"] if row[1] == "shared")
    assert shared[12] == 2
    assert (pin["recordId"], pin["version"], pin["textVersion"]) == (shared[13], 1, 1)
    assert original["links"] and original["work_dependencies"] and original["knowledge_edges"]
    report = dict(ok=True, schemaVersion=8, projectId=original["projects"][0][0],
                  projectVersion=len(original["project_revisions"]), tasks=len(original["tasks"]),
                  nextItem=max(t[1] for t in original["tasks"])+1, knowledge=len(original["knowledge"]),
                  knowledgeRevisions=len(original["knowledge_revisions"]), activity=len(original["activity"]))
    loaded = dict(report, rows=sum(len(rows) for t, rows in original.items() if t != "core_schema"))
    assert cli(cmd, ENV, "storage", "doctor") == report
    assert contents(cmd[-1]) == original
    found = search_results(cmd, ENV)
    assert all(found)
    backup = cli(cmd, ENV, "storage", "backup", "--file", file)
    assert backup == dict(report, bytes=file.stat().st_size)
    print("checked counters", report, "rows", loaded["rows"], "bytes", backup["bytes"])
    if os.name=="posix":
        assert file.stat().st_mode & 0o077 == cmd[-1].stat().st_mode & 0o077 == 0
    raw=file.read_bytes()
    cli(cmd,ENV,"storage", "backup","--file",file, failure="destination_exists")
    assert raw==file.read_bytes()
    assert cli([BIN],ENV,"storage", "verify","--file",file) == loaded
    assert contents(cmd[-1]) == original
    invalid=tmp/"invalid.4dt"
    binding = bad_binding(raw)
    payload = gzip.decompress(raw)
    corrupted = payload.replace(b"Source", b"Other", 1)
    assert corrupted != payload, "backup corruption fixture did not match"
    target=[BIN,"--sqlite",tmp/"restored.sqlite"]
    for bad, code in [(raw[:-8], "file_error"), (raw+b"tail", "trailing_backup_data"),
                      (gzip.compress(corrupted), "backup_checksum_mismatch"),
                      (binding, "invalid_project_bindings")]:
        invalid.write_bytes(bad)
        cli([BIN],ENV,"storage", "verify","--file",invalid, failure=code)
        cli(target,ENV,"storage", "restore","--file",invalid, failure=code)
        tables = contents(target[-1])
        assert not tables, ("failed restore left tables", code, sorted(tables))
        assert invalid.read_bytes() == bad and file.read_bytes() == raw
    restored(target, ENV, file, loaded, original, lambda: contents(target[-1]))
    assert cli(target,ENV,"project", "resume")==expected and contents(target[-1])==original
    print("SQLite all tables roundtrip, corrupt/trailing data, invalid binding with valid checksum, no overwrite passed")
    lost_reply(target,ENV)
    interrupted(target,ENV,tmp)
    failures(tmp,cmd)
    if both:
        with postgres(tmp) as (pg,env,_):
            invalid.write_bytes(binding)
            cli(pg,env,"storage", "restore","--file",invalid, failure="invalid_project_bindings")
            assert not pg_contents(tmp)
            restored(pg, env, file, loaded, original, lambda: pg_contents(tmp))
            assert cli(pg,env,"project", "resume")==expected
            assert cli(pg,env,"project", "get","--version","2")==cli(cmd,ENV,"project", "get","--version","2")
            assert cli(pg, env, "storage", "doctor") == report
            assert pg_contents(tmp) == original
            pg_sql(tmp, "DELETE FROM fourdt_core.knowledge_terms; DELETE FROM fourdt_core.work_terms")
            assert search_results(pg, env) == [[], []]
            cli(pg, env, "storage", "doctor", failure="knowledge_search_mismatch")
            assert cli(pg, env, "storage", "reindex") == dict(report, reindexed=True)
            assert search_results(pg, env) == found and pg_contents(tmp) == original
            pg_file=tmp/"pg.4dt"
            backup = cli(pg, env, "storage", "backup", "--file", pg_file)
            assert backup == dict(report, bytes=pg_file.stat().st_size)
            assert cli([BIN],ENV,"storage", "verify","--file",pg_file) == loaded
            returned=[BIN,"--sqlite",tmp/"returned.sqlite"]
            restored(returned, ENV, pg_file, loaded, original, lambda: contents(returned[-1]))
            assert pg_contents(tmp) == original
            print("SQLite -> PostgreSQL -> SQLite all tables identical")
            lost_reply(pg,env)
            interrupted(pg,env,tmp)
        with tempfile.TemporaryDirectory() as second:
            root = Path(second)
            with postgres(root) as (pg, env, _):
                restored(pg, env, pg_file, loaded, original, lambda: pg_contents(root))
    assert contents(cmd[-1]) == original and file.read_bytes() == raw


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--both",action="store_true")
    with tempfile.TemporaryDirectory(prefix="recovery-") as root:
        both=parser.parse_args().both
        backups(Path(root),both)
    with tempfile.TemporaryDirectory(prefix="project-") as root:
        directory=Path(root)
        project.exercise([BIN,"--sqlite",directory/"project.sqlite"],ENV,directory)
    if both:
        with tempfile.TemporaryDirectory(prefix="project-") as root:
            with postgres(Path(root)) as (cmd,env,_):
                project.exercise(cmd,env,Path(root))
    import work_history
    with tempfile.TemporaryDirectory(prefix="wh-") as tmp:
        root = Path(tmp)
        work_history.check_files(root, [BIN, "--sqlite", root/"history.sqlite"], ENV)
    if both:
        with tempfile.TemporaryDirectory(prefix="wh-") as tmp:
            root = Path(tmp)
            with postgres(root) as (cmd, env, _):
                work_history.check_files(root, cmd, env, root)
