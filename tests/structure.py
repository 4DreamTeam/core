"""Cross-check card advice, transitions, search and stored state on disposable projects."""
import argparse
import gzip
import tempfile
from pathlib import Path

from experiment import BIN, ENV, Client, postgres, cli
from web import serve
from work import Work, matrix, batch_views


def guards(w, api, snapshot):
    def check(item, name, reasons, code, **args):
        card = api(f"/work/{item}")["card"]
        assert card["actions"][name] == dict(allowed=False, reasons=reasons), card
        before = snapshot()
        w.change(item, name, error=code, **args)
        assert snapshot() == before

    parent = w.new(requiresReview=True)
    child = w.new(parent=parent)
    check(parent, "complete", ["review_required", "unfinished_children"], "unfinished_children")
    w.dep(parent, w.new())
    check(parent, "complete", ["invalid_transition", "review_required", "open_blockers",
                               "unmet_dependencies", "unfinished_children"], "invalid_transition")
    check(parent, "start", ["open_blockers", "unmet_dependencies"], "open_blockers")
    check(parent, "cancel", ["unfinished_children"], "unfinished_children", reason="skip")
    w.change(child, "complete")
    w.change(child, "archive", "archive")
    check(child, "start", ["task_archived"], "task_archived", reason="again")
    check(child, "complete", ["task_archived", "invalid_transition"], "task_archived")
    report = dict(type="new", result="Done", verification="Checked")
    for required in (False, True):
        i = w.new(requiresReview=required)
        card = api(f"/work/{i}")["card"]
        assert card["actions"]["submit"]["allowed"]
        assert card["actions"]["complete"]["allowed"] == (not required)
        if required:
            check(i, "complete", ["review_required"], "review_required")
        w.change(i, "start")
        stale = dict(item=i, expectedVersion=card["version"], clientMutationId=f"old-{i}",
                     action=dict(type="start"))
        before = snapshot()
        assert w.c.call("work_execute", **stale)["error"]["code"] == "version_conflict"
        assert snapshot() == before
        rid = w.change(i, "submit", report=report)["result"]["reportId"]
        assert api(f"/work/{i}")["card"]["actions"]["accept"]["allowed"]
        w.change(i, "accept", reportId="other", error="invalid_report")
        w.change(i, "withdraw_review", reason="new scope")
        w.change(i, "update", "plan", patch=dict(expectedOutcome="Changed"))
        assert not w.get(i, "current_report")["current"]
        actions = api(f"/work/{i}")["card"]["actions"]
        assert actions["submit"]["allowed"] and not actions["accept"]["allowed"]
        before = snapshot()
        w.change(i, "submit", report=dict(type="existing", reportId=rid), error="invalid_report")
        assert snapshot() == before
        w.change(i, "submit", report=report)


def fixtures(w):
    for n in range(3):
        w.call("knowledge_create", key=f"doc-{n}", title="Café", body="Intro\nТочный ответ running",
               clientMutationId=f"doc-{n}")
        item = w.new("Café", description="Intro\nТочный ответ running")
    w.change(item, "complete")
    w.change(item, "archive", "archive")
    doc = dict(key="doc-2", expectedVersion=1)
    token = w.call("knowledge_archive", action="preview", **doc)["preview"]["token"]
    w.call("knowledge_archive", action="archive", **doc, token=token, clientMutationId="hide")
    parent = w.new("Calendar")
    for label in ("one", "skip", "one"):
        child = w.new("Calendar", parent=parent, priority="high", labels=[label, "two"],
                      plannedStartDate="2026-02-01", plannedDurationHours=25)
        w.change(child, "start")
    actor = w.get(child)["assigneeUserId"]
    filters = dict(query="CAL", parent=parent, statuses=["planned", "in_progress"],
                   priorities=["low", "high"], assigneeUserId=actor, labels=["ONE", "two"],
                   schedule={"type":"period", "from":"2026-02-02", "to":"2026-02-03"})
    for sort in ("manual", "created_desc", "priority_desc", "activity_desc", "updated_desc"):
        first = w.find(**filters, sort=sort, limit=1)
        last = w.find(**filters, sort=sort, limit=1, after=first["nextCursor"])
        ids = [r["item"] for r in first["items"] + last["items"]]
        assert ids == ([child-2, child] if sort == "manual" else [child, child-2]), ids
        assert last["nextCursor"] is None
    assert not w.find(**dict(filters, assigneeUserId=None))["items"]
    assert not w.find(query="Café\nIntro")["items"]
    return item


def searches(w, item):
    results = []
    for scope in ("work", "knowledge"):
        def search(q, **kwargs):
            return w.call("project_search", query=q, scope=scope, **kwargs)
        expected = sorted([item-2, item-1], key=str) if scope == "work" else ["doc-0", "doc-1"]
        for q in ('"точный ответ"', 'достаточно', 'ТОЧНЫЙ', 'Cafe\u0301', 'runnign', 'runs'):
            hits = search(q, limit=50)["items"]
            results.append(hits)
            if q == 'достаточно':
                assert not hits
                continue
            assert [r.get("item", r.get("key")) for r in hits] == expected, hits
            assert all(r["approximate"] == (q == "runnign") for r in hits)
            if q == "ТОЧНЫЙ":
                fragment = dict(line=2, text="Точный ответ running")
                if scope == "work":
                    fragment.update(field="description", offset=0)
                assert all(r["fragment"] == fragment for r in hits)
            first = search(q, limit=1)
            last = search(q, limit=1, after=first["nextCursor"])
            assert first["items"] + last["items"] == hits and last["nextCursor"] is None
        archived = search("café", lifecycle="archived")["items"]
        field, hidden = ("item", item) if scope == "work" else ("key", "doc-2")
        assert len(archived) == 1 and archived[0]["archived"] and archived[0][field] == hidden
        all_hits = search("café", lifecycle="all")["items"]
        assert len(all_hits) == 3 and archived[0] in all_hits
        assert {r[field] for r in all_hits if not r["archived"]} == set(expected)
        results.append(all_hits)
    assert not w.find(query="runnign")["items"]
    return results


def limits(w):
    for tool, args, maximum in [("work_find", {}, 100), ("knowledge_read", {"view":"catalog"}, 50),
                                ("project_search", dict(scope="work", query="café"), 50)]:
        first = w.call(tool, **args, limit=1)
        field = "records" if tool == "knowledge_read" else "items"
        assert first["nextCursor"] and len(first[field]) == 1
        page = w.call(tool, **args, limit=maximum)
        assert 1 < len(page[field]) <= maximum and page[field][:1] == first[field]
        for n in (0, maximum+1):
            assert w.c.call(tool, **args, limit=n)["error"]["code"] == "invalid_limit"
        assert w.c.call(tool, **args, after="bad")["error"]["code"] == "invalid_cursor"
    cursor = w.find(limit=1)["nextCursor"]
    assert w.c.call("work_find", limit=1, after=cursor, query="other")["error"]["code"] == "invalid_cursor"
    w.new("Invalidate cursor")
    assert w.c.call("work_find", limit=1, after=cursor)["error"]["code"] == "invalid_cursor"


def run(cmd, env, root):
    def snapshot():
        path = root / "state.gz"
        cli(cmd, env, "storage", "backup", "--file", path)
        with gzip.open(path) as stream:
            rows = stream.read()
        path.unlink()
        return rows

    cli(cmd, env, "project", "init", "--name", "Comparisons")
    with serve(cmd, env, root) as (_, _, api), Client(cmd, env) as client:
        w = Work(client)
        assert len(matrix(w, api)) == 54
        guards(w, api, snapshot)
        batch_views(w)
        item = fixtures(w)
        limits(w)
        expected = searches(w, item)
        replay = dict(item=w.new(), expectedVersion=1, action=dict(type="complete"), clientMutationId="finish")
        result = w.call("work_execute", **replay)
    before = snapshot()
    with Client(cmd, env) as client:
        assert Work(client).call("work_execute", **replay) == dict(result, replayed=True)
        assert client.call("work_execute", **dict(replay, action=dict(type="start")))["error"]["code"] == "idempotency_conflict"
    assert snapshot() == before
    cli(cmd, env, "storage", "reindex")
    with Client(cmd, env) as client:
        assert searches(Work(client), item) == expected
    archive = root / "backup.gz"
    cli(cmd, env, "storage", "backup", "--file", archive)
    restored = [BIN, "--sqlite", root/"copy.db"]
    cli(restored, ENV, "storage", "restore", "--file", archive)
    with Client(restored, ENV) as client:
        assert searches(Work(client), item) == expected
    assert cli(cmd, env, "storage", "doctor")["ok"]
    print(cmd[1], "54 Web/MCP decisions, combined guards, unchanged backups, filters, cursors, replay, search before/after reindex and restore passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        run([BIN, "--sqlite", Path(tmp)/"source.db"], ENV, Path(tmp))
    if args.both:
        with tempfile.TemporaryDirectory() as tmp, postgres(Path(tmp)) as (cmd, env, _):
            run(cmd, env, Path(tmp))
