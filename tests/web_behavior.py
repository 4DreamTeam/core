"""Standalone contracts shared by the loopback HTTP host, CLI and MCP stdio."""
from concurrent.futures import ThreadPoolExecutor
import json
import subprocess
from urllib.parse import quote

from experiment import cli


def failure(result, kind, code, current=None, *, target="project"):
    expected = dict(code=code, kind=kind, retryable=kind == "temporary")
    if current is not None:
        expected["currentVersion"] = current
        expected["versionTarget"] = target
    assert result == {"error": expected}, (result, expected)


def project(api, client, cmd, env):
    def patch(data, status=200):
        return api("", data, "PATCH", status)
    start = api("")
    assert start["version"] == 3 and start == cli(cmd, env, "project", "get")
    for bad in [None, {}, ["A", True, "brief", "de", "test", []], {"importantKnowledge":[["test", 0]]},
                {"name": None}, {"name": 0}, {"language": "123"}, {"brief": None},
                {"requireReviewByDefault": 1}, {"importantKnowledge": None}, {"name": "X", "unknown": 1},
                {"importantKnowledge": [dict(key="test", position=1, version=2)]}]:
        patch(dict(expectedVersion=3, patch=bad, clientMutationId="both"), 400)
    assert api("") == start
    mandatory = api("/work", dict(title="Mandatory", requiresReview=True, clientMutationId="mandatory"))["item"]
    assert api(f"/work/{mandatory}")["card"]["requiresReview"]
    data = dict(expectedVersion=3, patch=dict(name="A", language="ru", requireReviewByDefault=True),
                clientMutationId="both")
    saved = patch(data)
    assert saved["changedFields"] == ["name", "language", "requireReviewByDefault"]
    assert api("/revision?version=4")["revision"]["reason"] == ""
    current = dict(start, **data["patch"], version=4)
    assert api("") == current
    for bad in [dict(name="B"), dict(userInstructions="Other"), dict(name="A", brief="x")]:
        failure(patch(dict(data, patch=bad, clientMutationId="again"), 409), "conflict", "version_conflict", 4)
    failure(patch(dict(data, expectedVersion=4), 409), "conflict", "idempotency_conflict")
    assert not patch(dict(data, expectedVersion=4, clientMutationId="noop"))["changed"]
    assert api("") == current
    assert len(api("/history")["items"]) == 4
    required = api("/work", dict(title="Required", clientMutationId="required"))["item"]
    assert api(f"/work/{required}")["card"]["requiresReview"]
    easy = api("/work", dict(title="Easy", requiresReview=False, clientMutationId="easy"))["item"]
    close = dict(expectedVersion=1, action=dict(type="complete"), clientMutationId="close")
    assert api(f"/work/{required}/execute", close, status=400)["error"]["code"] == "review_required"
    assert api(f"/work/{easy}/execute", close)["status"] == "done"
    assert not api("/work/1")["card"]["requiresReview"]
    edit = dict(expectedVersion=4, patch=dict(userInstructions="Other"), reason="Apply", clientMutationId="fix")
    assert patch(edit)["version"] == 5
    assert client.call("project_update", **edit)["replayed"]
    assert api("") == dict(current, version=5, userInstructions="Other")
    edit = dict(expectedVersion=5, patch=dict(brief="From MCP"), reason="Sync", clientMutationId="mcp")
    assert client.call("project_update", **edit)["version"] == 6
    assert patch(edit)["replayed"]
    failure(patch(dict(edit, reason="Different"), 409), "conflict", "idempotency_conflict")
    args = [*cmd, "--json", "project", "update", "--expected-version", "6", "--name", "CLI",
            "--mutation-id", "cli"]
    web = dict(expectedVersion=6, patch=dict(name="HTTP"), clientMutationId="http")
    with ThreadPoolExecutor(2) as pool:
        other = pool.submit(subprocess.run, args, env=env, capture_output=True, timeout=15)
        result = patch(web, (200, 409))
        proc = other.result()
    if proc.returncode == 0:
        assert json.loads(proc.stdout)["version"] == 7 and not proc.stderr
        failure(result, "conflict", "version_conflict", 7)
    else:
        assert proc.returncode == 1 and not proc.stdout
        error = json.loads(proc.stderr)["error"]
        assert error["code"] == "version_conflict" and error["currentVersion"] == 7, error
        assert result["changed"] and result["version"] == 7
    assert api("") == dict(current, version=7, name="HTTP" if proc.returncode else "CLI",
                         userInstructions="Other", brief="From MCP")
    assert patch(data) == dict(saved, replayed=True)
    print(cmd[1], "Project validation, conflict, explicit retry, CLI/HTTP race, Work and bidirectional replay passed")
    transports(api, client, cmd, env)


def transports(api, client, cmd, env):
    for i, first_http in enumerate([False, True]):
        key = f"cross-{i}"
        api("/knowledge", dict(key=key, title="First", clientMutationId=key))
        for action in ["update", "restore"]:
            args = dict(expectedVersion=1 if action == "update" else 2, clientMutationId=f"{key}-{action}")
            if action == "update":
                args.update(patch=dict(title="Second"))
                def http():
                    return api("/knowledge/" + key, args, "PATCH")
                def mcp():
                    return client.call("knowledge_update", key=key, **args)
            else:
                def http():
                    return api(f"/knowledge/{key}/activity", dict(args, action="restore", sourceVersion=1))
                def mcp():
                    return client.call("knowledge_activity", key=key, action="restore", sourceVersion=1, **args)
            first, second = (http, mcp) if first_http else (mcp, http)
            saved = first()
            assert saved["replayed"] is False and second() == dict(saved, replayed=True)
            args["reason"] = "Changed"
            failure(mcp(), "conflict", "idempotency_conflict")
        events = api(f"/knowledge/{key}/activity", dict(action="list"))["items"]
        assert len(events) == 3 and all(e["reason"] == "" for e in events)
    # A text-only edit leaves the Project untouched.
    assert api("")["version"] == 7
    token = api("/knowledge/archive", dict(action="preview", key="test", expectedVersion=2))["preview"]
    assert token["projectVersion"] == 7 and token["removedPins"] == ["test"]
    archive = dict(action="archive", key="test", expectedVersion=2, clientMutationId="cut")
    assert api("/knowledge/archive", dict(archive, token=token["token"]))["archivedCount"] == 1
    assert client.call("knowledge_archive", **archive, token=token["token"])["replayed"]
    assert api("")["importantKnowledge"] == []
    ref = dict(expectedVersion=8, sourceVersion=7)
    plan = api("/restore/preview", ref)
    assert plan["archived"] == ["test"]
    assert plan == cli(cmd, env, "project", "restore", "preview", "--source-version", "7",
                       "--expected-version", "8")
    assert api("/revision?version=7") == cli(cmd, env, "project", "get", "--version", "7")
    assert api("/history?before=8") == cli(cmd, env, "project", "history", "--before", "8")
    restore = dict(ref, token=plan["token"], clientMutationId="back")
    assert api("/restore", restore, status=400)["error"]["code"] == "archive_confirmation_required"
    restore.update(returnArchived=True)
    assert api("/restore", restore)["version"] == 9
    assert api("/restore", restore)["replayed"]
    failure(api("/restore", dict(restore, clientMutationId="stale-restore"), status=409), "conflict", "version_conflict", 9)
    binding = api("/revision?version=9")["knowledge"][0]
    assert binding["version"] == 4 and binding["textVersion"] == 2
    assert api("/knowledge/test/activity", dict(action="get_revision", version=binding["textVersion"]))["record"]["body"] == "MCP edit"
    print(cmd[1], "HTTP <-> MCP update and text restore, pin removal, confirmation and Project restore passed")


def check_material(api, report, note_id):
    material, = report["materials"]
    assert material["recordId"] == note_id, (
        "test recordId", "expected", note_id, "received", material["recordId"])
    assert material == dict(type="knowledge", key="test", label="Note",
                            version=4, textVersion=2, recordId=note_id), material
    text = api("/knowledge/test/activity", dict(action="get_revision", version=material["textVersion"]))
    assert text["record"]["body"] == "MCP edit"
    assert api("/knowledge/test?body=full")["body"]["content"] == "Fresh"


def retry(api, client, note_id):
    from work import Work
    # Bootstrap the build header on each new process before the first write.
    before = api("/history")
    assert len(before["items"]) == 9
    task = api("/work", dict(title="Evidence", clientMutationId="evidence"))
    assert task["replayed"]
    item = task["item"]
    saved = client.call("work_execute", item=item, **evidence_command())
    assert saved["replayed"]
    w = Work(client)
    current = w.get(item, "current_report")
    assert current["reportId"] == saved["result"]["reportId"]
    assert current["review"]["type"] == "accept"
    read = quote(json.dumps(dict(type="report", reportId=current["reportId"])))
    assert api(f"/work/{item}?read={read}")["report"] == current
    check_material(api, current, note_id)
    assert len(w.pages(item, "activity")) == 4
    assert api("", dict(expectedVersion=5, patch=dict(brief="From MCP"), reason="Sync",
                        clientMutationId="mcp"), "PATCH")["replayed"]
    assert client.call("project_update", expectedVersion=4, patch=dict(userInstructions="Other"),
                       reason="Apply", clientMutationId="fix")["replayed"]
    assert api("/knowledge/cross-0", dict(expectedVersion=1, patch=dict(title="Second"),
                                         clientMutationId="cross-0-update"), "PATCH")["replayed"]
    assert client.call("knowledge_update", key="cross-1", expectedVersion=1, patch=dict(title="Second"),
                       clientMutationId="cross-1-update")["replayed"]
    assert api("/knowledge/cross-0/activity", dict(expectedVersion=2, action="restore", sourceVersion=1,
                                                  clientMutationId="cross-0-restore"))["replayed"]
    assert client.call("knowledge_activity", key="cross-1", expectedVersion=2, sourceVersion=1, action="restore",
                       clientMutationId="cross-1-restore")["replayed"]
    assert api("/history") == before
    for key in ["cross-0", "cross-1"]:
        assert len(api(f"/knowledge/{key}/activity", dict(action="list"))["items"]) == 3


def conflicts(api, client, cmd):
    def both(path, method, body, tool, args, version=None, code="version_conflict"):
        target = {"order_conflict":"order", "epic_order_conflict":"epic_order"}.get(code,
                 {"knowledge_update":"document", "knowledge_link":"edge"}.get(tool, "task"))
        failure(api(path, body, method, 409), "conflict", code, version, target=target)
        failure(client.call(tool, **args), "conflict", code, version, target=target)

    edit = dict(expectedVersion=1, patch={"title": "Stale"}, clientMutationId="doc")
    both("/knowledge/test", "PATCH", edit, "knowledge_update", dict(edit, key="test"), 2)
    body = quote('{"charOffset":0,"expectedVersion":1}')
    failure(api("/knowledge/test?body=" + body, status=409), "conflict", "version_conflict", 2, target="document")
    link = dict(parentKey="other", expectedVersion=0, clientMutationId="edge")
    absent = dict(link, clientMutationId="absent", expectedVersion=1)
    both("/knowledge/test/unlink", "POST", absent, "knowledge_link",
         dict(absent, key="test", action="remove"))
    assert api("/knowledge/test/link", link)["edgeVersion"] == 1
    stale = dict(link, clientMutationId="edge-add")
    both("/knowledge/test/link", "POST", stale, "knowledge_link", dict(stale, key="test", action="add"), 1)
    stale = dict(link, clientMutationId="edge-remove", expectedVersion=7)
    both("/knowledge/test/unlink", "POST", stale, "knowledge_link", dict(stale, key="test", action="remove"), 1)

    remove = dict(link, expectedVersion=1, clientMutationId="remove")
    assert api("/knowledge/test/unlink", remove)["edgeVersion"] == 2
    both("/knowledge/test/unlink", "POST", stale, "knowledge_link", dict(stale, key="test", action="remove"), 2)

    create = dict(title="Epic", isEpic=True, clientMutationId="epic")
    created = api("/work", create)
    assert client.call("work_create", **create) == dict(created, replayed=True)
    changed = dict(create, title="Other")
    both("/work", "POST", changed, "work_create", changed, code="idempotency_conflict")
    item = created["item"]
    path = f"/work/{item}"
    card = api(path)["card"]
    edit = dict(expectedVersion=0, patch={"title": "New"}, clientMutationId="card")
    both(path, "PATCH", edit, "work_plan", dict(item=item, expectedVersion=0, clientMutationId="card",
         action=dict(type="update", patch=edit["patch"])), card["version"])
    for op, field, fields in [
        ("move", "orderVersion", dict(parent=None, expectedOrders=[dict(parent=None, version=1)])),
        ("epic_move", "epicOrderVersion", dict(plannedStartDate=None, expectedEpicOrderVersion=1)),
    ]:
        assert card[field] > 1
        move = dict(expectedVersion=card["version"], clientMutationId=op,
                    action=dict(type=op, placement=dict(type="first"), **fields))
        http = dict(move, action={k:v for k,v in move["action"].items() if k != "type"})
        both(path + "/" + op.replace("_", "-"), "POST", http, "work_plan", dict(move, item=item),
             card[field], "order_conflict" if op == "move" else "epic_order_conflict")
    assert api(path)["card"] == card
    print(cmd[1], "HTTP/MCP document, edge, task, orders, replay and ID conflict passed")


def evidence_command():
    pin = dict(type="knowledge", key="test", label="Note")
    report = dict(result="Ready", verification="Verified", materials=[pin])
    return dict(expectedVersion=1, action=dict(type="report", report=report), clientMutationId="evidence-save")


def report_history(api, client, cmd, note_id):
    from work import Work
    w = Work(client)
    item = api("/work", dict(title="Evidence", clientMutationId="evidence"))["item"]
    path = f"/work/{item}"
    def view(kind, **kwargs):
        return api(path + "?read=" + quote(json.dumps(dict(type=kind, **kwargs))))
    def execute(data, status=200):
        return api(path + "/execute", data, status=status)
    save = evidence_command()
    report = save["action"]["report"]
    pin = report["materials"][0]
    for field in ("version", "textVersion", "recordId"):
        forged = dict(report, materials=[dict(pin, **{field: note_id if field == "recordId" else 1})])
        rejected = execute(dict(save, action=dict(type="report", report=forged)), 400)
        assert rejected["error"]["code"] == "invalid_input", rejected
    assert view("reports")["reports"] == [] and w.get(item)["version"] == 1
    saved = execute(save)
    rid = saved["result"]["reportId"]
    failure(execute(dict(save, clientMutationId="old-report"), 409), "conflict", "version_conflict", 2, target="task")
    failure(execute(dict(save, expectedVersion=2), 409), "conflict", "idempotency_conflict")
    # After the Project restore, state v4 still points to text v2.
    api("/knowledge/test", dict(expectedVersion=4, patch=dict(body="Fresh"),
                                clientMutationId="fresh"), "PATCH")
    assert client.call("work_execute", item=item, **save) == dict(saved, replayed=True)
    send = dict(clientMutationId="evidence-send", expectedVersion=2,
                action=dict(type="submit", report=dict(type="existing", reportId=rid)))
    sent = w.call("work_execute", item=item, **send)
    assert execute(send) == dict(sent, replayed=True)
    current = view("current_report")["report"]
    assert view("report", reportId=rid)["report"] == current == w.get(item, "current_report")
    check_material(api, current, note_id)
    accept = dict(expectedVersion=3, action=dict(type="accept", reportId=rid), clientMutationId="evidence-accept")
    assert execute(accept)["status"] == "done"
    assert w.call("work_execute", item=item, **accept)["replayed"]
    accepted = view("current_report")["report"]
    assert accepted["review"]["type"] == "accept" and accepted["materials"] == current["materials"]
    assert view("activity")["activity"] == w.pages(item, "activity")
    assert len(view("reports")["reports"]) == 1
    print(cmd[1], "HTTP/MCP report save, delayed submission, evidence, decision, conflicts and replay passed")


if __name__ == "__main__":
    raise SystemExit("Run these scenarios via python3 -B tests/web.py --both")
