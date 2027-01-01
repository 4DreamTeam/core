"""Independent Project and Knowledge history. Run by recovery.py on both engines."""
import json
from experiment import BIN, ENV, Client, cli, knowledge_ids


def exercise(cmd, env, directory):
    cli(cmd, env, "project", "init", "--name", "Test")
    def run(*args, **kw):
        return cli(cmd, env, *args, **kw)
    def revision(v):
        return run("project", "get", "--version", str(v))
    def preview(v, source):
        return run("project", "restore", "preview", "--source-version", str(source), "--expected-version", str(v))
    def restore(v, source, token, mid):
        return ["project", "restore", "apply", "--source-version", str(source), "--expected-version", str(v),
                "--token", token, "--mutation-id", mid]
    def edit(v, mid, **fields):
        return run("project", "update", "--expected-version", str(v), "--mutation-id", mid,
                   "--input", "-", stdin=json.dumps(fields))
    pins = [dict(key="a", position=1), dict(key="b", position=3)]
    with Client(cmd, env) as c:
        def text(key, version):
            return c.call("knowledge_activity", action="get_revision", key=key, version=version)["record"]["body"]
        def archive(key, v):
            req = dict(action="archive", key=key, expectedVersion=v)
            plan = c.call("knowledge_archive", **dict(req, action="preview"))["preview"]
            return plan, dict(req, token=plan["token"], clientMutationId=f"archive-{key}-{v}",
                              confirm=True)
        for key in ("a", "b", "c", "d", "e"):
            args = dict(parentKeys=["c"]) if key == "d" else {}
            assert c.call("knowledge_create", key=key, title=key, body=key, clientMutationId=key, **args)["version"] == 1
        identities = knowledge_ids(cmd, env)
        pin = dict(expectedVersion=1, patch=dict(importantKnowledge=pins[::-1]), reason="Order", clientMutationId="pins")
        assert c.call("project_update", **pin)["version"] == 2
        original = revision(2)
        assert original["project"]["importantKnowledge"] == pins
        assert [r["version"] for r in original["knowledge"]] == [1, 1]
        update = dict(key="a", expectedVersion=1, patch=dict(body="second", title="A2"), clientMutationId="a2")
        assert c.call("knowledge_update", **update)["version"] == 2
        assert text("a", 1) == "a" and run("project", "get")["version"] == 2
        assert c.call("project_resume")["project"]["importantKnowledge"][0]["title"] == "A2"
        plan, cut = archive("b", 1)
        assert plan["removedPins"] == ["b"] and plan["projectVersion"] == 2
        assert c.call("knowledge_archive", **cut)["archivedCount"] == 1
        assert run("project", "get")["importantKnowledge"] == pins[:1]
        assert text("b", 1) == "b"
        plan = preview(3, 2)
        assert plan["archived"] == ["b"] and plan["knowledge"][0]["currentVersion"] == 2
        assert plan["knowledge"][1]["archived"] and plan["knowledge"][0]["version"] == 1
        assert run("project", "get")["version"] == 3
        denied = restore(3, 2, plan["token"], "return")
        run(*denied, failure="archive_confirmation_required")
        assert preview(3, 2) == plan
        assert c.call("knowledge_update", key="a", expectedVersion=2, patch=dict(body="latest"),
                      clientMutationId="a3")["version"] == 3
        run(*denied, "--return-archived", failure="stale_plan")
        assert run("project", "get")["version"] == 3 and c.call("knowledge_archive", action="list")["total"] == 1
        task = c.call("work_create", title="Keep", clientMutationId="keep")["item"]
        c.call("work_execute", item=task, action=dict(type="complete"), expectedVersion=1, clientMutationId="done")
        tasks = c.call("work_get", items=[dict(item=task)])
        assert tasks["items"][0]["card"]["status"] == "done"
        back = restore(3, 2, preview(3, 2)["token"], "return") + ["--return-archived"]
        assert run(*back)["version"] == 4 and run(*back)["replayed"]
        assert c.call("work_get", items=[dict(item=task)]) == tasks
        new = revision(4)
        assert new["project"] == dict(original["project"], version=4)
        assert new["revision"]["restoredFrom"] == 2
        assert [(r["version"], r["textVersion"]) for r in new["knowledge"]] == [(3, 3), (3, 1)]
        assert text("a", 3) == "latest" and text("b", new["knowledge"][1]["textVersion"]) == "b"
        old = revision(2)
        assert old["project"] == original["project"] and old["revision"] == original["revision"]
        assert [dict(r, currentVersion=3) for r in original["knowledge"]] == old["knowledge"]
        noop = restore(4, 2, preview(4, 2)["token"], "unchanged")
        assert run(*noop) == dict(version=4, changed=False, changedFields=[], replayed=False, mutationId="unchanged")
        # Explicit text restoration is a separate Knowledge operation.
        old_remove = preview(4, 1)
        rewind = dict(action="restore", key="a", expectedVersion=3, sourceVersion=1, clientMutationId="text")
        assert c.call("knowledge_activity", **rewind)["version"] == 4
        run(*restore(4, 1, old_remove["token"], "stale-removal"), failure="stale_plan")
        remove = preview(4, 1)
        assert [r["key"] for r in remove["removedPins"]] == ["a", "b"]
        assert edit(4, "name", name="Only")["version"] == 5
        assert revision(5)["knowledge"][0]["version"] == 4 and revision(4)["knowledge"][0]["version"] == 3
        cascade = [dict(key=k, position=i) for i, k in enumerate(["c", "b", "d", "a"])]
        assert edit(5, "cascade-pins", importantKnowledge=cascade)["version"] == 6
        plan, stale = archive("c", 1)
        assert plan["removedPins"] == ["c", "d"]
        assert edit(6, "instructions", userInstructions="Notes")["version"] == 7
        assert c.call("knowledge_archive", **stale)["error"]["code"] == "stale_plan"
        assert run("project", "get")["importantKnowledge"] == cascade
        plan, cut = archive("c", 1)
        assert c.call("knowledge_archive", **cut)["archivedCount"] == 2
        assert c.call("knowledge_archive", **cut)["replayed"]
        assert revision(8)["project"]["importantKnowledge"] == cascade[1::2]
        assert revision(8)["revision"]["origin"] == "archive"
        assert revision(8)["revision"]["clientMutationId"] == cut["clientMutationId"]
        assert c.call("knowledge_archive", action="restore", key="c", expectedVersion=2, clientMutationId="unarchive")["version"] == 3
        assert run("project", "get")["importantKnowledge"] == cascade[1::2]
        _, other = archive("e", 1)
        assert c.call("knowledge_archive", **other)["archivedCount"] == 1
        assert run("project", "get")["version"] == 8
        cascade_back = restore(8, 7, preview(8, 7)["token"], "cascade-return") + ["--return-archived"]
        assert run(*cascade_back)["version"] == 9
        assert c.call("knowledge_read", records=[dict(key="d")])["records"][0]["parents"] == []
        assert run("project", "get")["importantKnowledge"] == cascade
    history = [revision(i) for i in range(1, 10)]
    for entry in history:
        assert [r["key"] for r in entry["knowledge"]] == [p["key"] for p in entry["project"]["importantKnowledge"]]
        for binding in entry["knowledge"]:
            assert binding["recordId"] == identities[binding["key"]], binding
    assert [r["revision"]["version"] for r in history] == list(range(1, 10))
    assert history[1]["revision"]["reason"] == "Order"
    assert history[4]["revision"]["changedFields"] == ["name"]
    assert history[4]["revision"]["reason"] == ""
    def check_replay(target, environment):
        assert knowledge_ids(target, environment) == identities, "Project restore changed document identities"
        with Client(target, environment) as c:
            for tool, request in [("project_update", pin), ("knowledge_update", update),
                                 ("knowledge_activity", rewind), ("knowledge_archive", cut)]:
                assert c.call(tool, **request)["replayed"]
            assert c.call("knowledge_update", **dict(update, reason="different"))["error"]["code"] == "idempotency_conflict"
        for args in [back, noop, cascade_back]:
            assert cli(target, environment, *args)["replayed"]
        assert cli(target, environment, "storage", "doctor")["projectVersion"] == 9
        assert [cli(target, environment, "project", "get", "--version", str(i)) for i in range(1, 10)] == history
    check_replay(cmd, env)
    backup = directory/"project.4dt"
    assert run("storage","backup", "--file", backup)["schemaVersion"] == 8
    assert cli([BIN], ENV, "storage", "verify", "--file", backup)["ok"]
    target = [BIN, "--sqlite", directory/"roundtrip.sqlite"]
    cli(target, ENV, "storage", "restore", "--file", backup)
    check_replay(target, ENV)
    print(cmd[1], "Project A/B, cancellation, stale plans, cascade, historical text, restart, backup, verify, restore, 9 revisions and replay passed")


if __name__ == "__main__":
    raise SystemExit("Run these scenarios via python3 -B tests/recovery.py --both")
