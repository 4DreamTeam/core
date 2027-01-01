"""Executable HTTP v1 and MCP examples against the same disposable project."""
import argparse
from copy import deepcopy
import gzip
import itertools
import json
from pathlib import Path
import select
import sqlite3
import tempfile

from jsonschema import Draft202012Validator
from experiment import BIN, ENV, META, Client, postgres, cli
from web import serve
from cli_contract import process


class Checked(Client):
    """Compare the advertised schemas to calls on the actual stdio transport."""
    def __init__(self, cmd, env):
        super().__init__(cmd, env)
        self.validators = {}
        self.examples = {}
        for name, schema in self.schemas.items():
            Draft202012Validator.check_schema(schema)
            self.validators[name] = Draft202012Validator(schema)

    def example(self, name, data, valid=True):
        validator = self.validators[name]
        assert validator.is_valid(data) == valid, (name, data, list(validator.iter_errors(data)))
        r = self.call(name, **data)
        if valid:
            self.examples.setdefault(name, deepcopy(data))
        else:
            assert r == {"error":dict(code="invalid_input", kind="invalid", retryable=False)}, (name, data, r)
        return r

    def reject_identity_fields(self):
        assert self.examples.keys() == self.validators.keys(), self.validators.keys() - self.examples.keys()
        for name, example in self.examples.items():
            for field in ("project", "projectId", "actorId"):
                self.example(name, {**example, field: "other"}, False)
        print("Each of 18 accepted argument shapes rejects each host identity field")

    def raw(self, params, protocol=False):
        self.index += 1
        params = '{"_meta":' + json.dumps(META) + ',' + params[1:]
        frame = '{"jsonrpc":"2.0","id":%d,"method":"tools/call","params":%s}' % (self.index, params)
        self.p.stdin.write(frame + "\n")
        self.p.stdin.flush()
        assert select.select([self.p.stdout], [], [], 10)[0]
        r = json.loads(self.p.stdout.readline())
        assert r["id"] == self.index and r["jsonrpc"] == "2.0"
        assert ("error" in r) == protocol and ("result" in r) != protocol
        if protocol:
            assert r["error"]["code"] == -32602 and "result" not in r
        else:
            result = r["result"]
            assert result["resultType"] == "complete"
            assert result["isError"] and result["structuredContent"] == json.loads(result["content"][0]["text"])
            assert result["structuredContent"]["error"]["code"] == "invalid_input"


def variants(c, state):
    """Check each action schema and reach Core with a valid shape and absent target."""
    before = state()
    report = dict(result="done", verification="tests", materials=[dict(type="knowledge", key="doc")])
    commands = {
        "work_execute": [
            dict(type="start"), dict(type="report", report=report),
            dict(type="submit", report=dict(report, type="new")),
            dict(type="submit", report=dict(type="existing", reportId="absent")),
            dict(type="accept", reportId="absent"), dict(type="rework", reportId="absent", feedback="x"),
            dict(type="complete"), dict(type="withdraw_review", reason="x"),
            dict(type="return_to_plan", reason="x"), dict(type="cancel", reason="x")],
        "work_blocker": [
            dict(type="create", blocker=dict(type="input_required", question="Why?")),
            dict(type="create", blocker=dict(type="external", reason="x", resolutionCondition="ready")),
            dict(type="resolve", blockerId="absent", resolution="done"),
            dict(type="answer", blockerId="absent", body="answer")],
        "work_plan": [
            dict(type="update", patch=dict(description=None)),
            dict(type="move", parent=None, placement=dict(type="last"), expectedOrders=[dict(parent=None, version=1)]),
            dict(type="epic_move", plannedStartDate=None, placement=dict(type="first"), expectedEpicOrderVersion=1),
            dict(type="dependency", operation="add", dependsOn=2)],
        "work_archive": ["archive", "restore"],
    }
    for tool, actions in commands.items():
        for action in actions:
            data = dict(item=999, action=action, expectedVersion=1, clientMutationId="absent")
            assert c.example(tool, data)["error"]["code"] == "resource_unavailable"
            if isinstance(action, dict):
                c.example(tool, dict(data, action=dict(action, extra=True)), False)
            else:
                c.example(tool, dict(data, action={"type":action}), False)
    for kind in ["plan", "card", "activity", "reports", "blockers", "current_report", "references",
                 "dependencies", "dependents", "children", "report", "blocker", "blocker_answers"]:
        read = dict(type=kind)
        if kind == "report":
            read["reportId"] = "absent"
        if kind.startswith("blocker") and kind != "blockers":
            read["blockerId"] = "absent"
        row = c.example("work_get", dict(items=[dict(item=999, read=read)]))["items"][0]
        assert row["error"] == "resource_unavailable"
    for field in ["recordId", "version", "textVersion"]:
        value = "98997814-9cc7-43af-ba53-2b6ab4c416e3" if field == "recordId" else 1
        material = dict(type="knowledge", key="doc", **{field:value})
        action = dict(type="report", report=dict(report, materials=[material]))
        c.example("work_execute", dict(item=1, action=action, expectedVersion=1, clientMutationId="forge"), False)
    for kind, fields in [("add", dict(kind="references", **{"from":dict(type="work", item=999)},
                                      to=dict(type="knowledge", key="doc"))),
                         ("remove", dict(relationId="absent"))]:
        data = dict(action=dict(type=kind, **fields), clientMutationId="absent")
        assert c.example("project_relation_update", data)["error"]["code"] == "resource_unavailable"
    for action in ["add", "remove"]:
        data = dict(action=action, key="doc", parentKey="absent", expectedVersion=0, clientMutationId="absent")
        assert c.example("knowledge_link", data)["error"]["code"] == "resource_unavailable"
    assert c.example("project_resume", dict(view="project"))["project"]["version"] == 1
    for scope in ["knowledge", "work"]:
        hits = c.example("project_search", dict(scope=scope, query="doc"))
        assert [hit["key"] for hit in hits["items"]] == (["doc"] if scope == "knowledge" else [])
    for schedule in [dict(type="epics", month=None), dict(type="period", **{"from":"2026-01-01"}, to="2026-01-02"),
                     dict(type="unscheduled")]:
        assert c.example("work_find", dict(schedule=schedule))["items"] == []
    for view in ["parents", "children", "references"]:
        row, = c.example("knowledge_read", dict(records=[dict(key="doc", view=view)]))["records"]
        assert row["key"] == "doc" and row["items"] == [] and row["nextCursor"] is None
    assert state() == before
    print("Work actions, selectors, schedules, grants, relation and edge variants matched tools/list")


def raw_inputs(api, c, state):
    before = state()
    stale = dict(patch={"brief":"stale"}, reason="Test", expectedVersion=2, clientMutationId="raw")
    assert c.example("project_update", stale)["error"]["code"] == "version_conflict"
    for params in ['{"name":"work_create","extra":true}',
                   '{"name":"work_create","name":"work_create"}',
                   '{"name":"work_create","arguments":{},"arguments":{}}']:
        c.raw(params, True)
    for raw in ['[]', 'null', '{"title":"x","title":"x","clientMutationId":"raw"}']:
        c.raw('{"name":"work_create","arguments":' + raw + '}')
    for patch in ['{"title":"x","title":"x"}','["title",null,[],null,null]',
                  '{"tags":["x"],"bodyPatch":{"operations":[{"op":"replace","old":"a","old":"a","new":"b"}]}}']:
        raw = '{"patch":'+patch+',"expectedVersion":1,"clientMutationId":"raw"}'
        api("/knowledge/doc", raw.encode(), "PATCH", 400)
        c.raw('{"name":"knowledge_update","arguments":{"key":"doc",'+raw[1:]+'}')
    for path in ["?foo=1","/history?before=1&before=1","/revision?version=1&before=2",
                 "/search?q=first&query=last&scope=work","/search?q=x&%71=y&scope=knowledge",
                 "/knowledge/doc?view=graph&key=doc", "/work/1?read=%7B%22type%22:%22plan%22,%22type%22:%22plan%22%7D"]:
        api(path, status=400)
    api("/work?x=1", dict(title="x", clientMutationId="raw"), status=400)
    api("/work", b'{"title":"x","title":"x","clientMutationId":"raw"}', status=400)
    assert api("/work", {}, status=415, **{"Content-Type":"text/plain"})["error"]["code"] == "unsupported_media_type"
    api("/work", {}, status=415, **{"Content-Type":"application/json; charset=utf-16"})
    stale = api("/work", {}, status=409, **{"X-4dt-Build":"old"})
    assert stale["error"] == dict(code="stale_client", kind="conflict", retryable=False)
    for data in [dict(representation=1), dict(includeDescendants="false"), dict(includeDescendants=None),
                 dict(representation=None), dict(other=False)]:
        api("/knowledge/doc/export", data, status=400)
    for field, value in [("name", "Denied"), ("language", "de"), ("requireReviewByDefault", True)]:
        c.example("project_update", dict(patch={"brief":"x",field:value},reason="bad",expectedVersion=1,
                                         clientMutationId="raw"), False)
    c.example("work_get", {"items":[[1,{"type":"plan"}]]}, False)
    c.example("work_get", {"items":[{"item":1,"read":{"type":"plan","after":"x"}}]}, False)
    c.example("knowledge_read", dict(records=[dict(key="doc")], view="catalog"), False)
    assert state() == before
    print("Raw JSON, protocol, query, MIME, export and full state comparison passed")


def history(api, c, state):
    patch = dict(expectedVersion=1, patch=dict(summary=None, tags=[], body="changed"), clientMutationId="raw")
    assert api("/knowledge/doc", patch, "PATCH", **{"Content-Type":"application/json; charset=utf-8"})["version"] == 2
    assert api("/knowledge/doc")["summary"] is None and api("/knowledge/doc")["tags"] == []
    route = "/knowledge/doc/activity"
    restore = dict(action="restore", clientMutationId="rewind", expectedVersion=2)
    before = state()
    for bad in [dict(restore, version=1), dict(restore, sourceVersion="bad",version=1),
                dict(restore,sourceVersion=1,version=1),dict(restore,sourceVersion=None),
                dict(action="get_revision"),dict(action="list",version=1),dict(action="history"),
                dict(action="revision", version=1),dict(action="get_revision",version=1,reason="no")]:
        api(route, bad, status=400)
        c.example("knowledge_activity", dict(bad,key="doc"), False)
    api("/knowledge/doc", dict(patch,key="doc"), "PATCH", 400)
    assert state() == before
    restore.update(sourceVersion=1)
    assert c.example("knowledge_activity",dict(restore,key="doc"))["version"] == 3
    assert api(route,restore)["replayed"]
    for args in [dict(action="list",limit=2), dict(action="get_revision", version=1,charOffset=0)]:
        assert api(route,args) == c.example("knowledge_activity",dict(args,key="doc"))
    assert len(api(route,dict(action="list"))["items"]) == 3
    assert api("/knowledge/doc?body=full")["body"]["content"] == "a"
    rows = c.example("knowledge_read",dict(records=[dict(key="doc"),dict(key="absent")]))["records"]
    assert rows[0]["version"] == 3 and rows[1]["error"] == "resource_unavailable"
    rows = c.example("knowledge_read", dict(records=[dict(key="doc",view="parents",after="bad"),
                                                       dict(key="absent")]))["records"]
    assert rows[0]["error"] == "invalid_cursor" and rows[1]["error"] == "resource_unavailable"
    print("Knowledge sourceVersion, revision paging, clearing, exact replay and partial rows passed")


def archives(api,c,state):
    route = "/knowledge/archive"
    for multi, flag, first in itertools.product([False,True], [None,False,True], ["http","mcp"]):
        key = f"doc-{int(multi)}-{str(flag).lower()}-{first}"
        api("/knowledge",dict(key=key,title=key,clientMutationId=key))
        if multi:
            child = key+"-child"
            api("/knowledge",dict(key=child,title=child,parentKeys=[key],clientMutationId=child))
            api("",dict(expectedVersion=api("")["version"],clientMutationId="pin-"+key,
                        patch=dict(importantKnowledge=[dict(key=child,position=0)])),"PATCH")
        preview = dict(action="preview",key=key,expectedVersion=1)
        plan = api(route,preview)["preview"]
        assert plan == c.example("knowledge_archive",preview)["preview"]
        assert len(plan["records"]) == 1 + multi
        apply = dict(preview,action="archive",clientMutationId="cut-"+key,token=plan["token"])
        before = state()
        if flag is None:
            for bad in [dict(preview,token="x"),dict(preview,clientMutationId="x"),
                        dict(preview,confirm=False),dict(preview,action="archive",token=apply["token"]),
                        dict(apply,confirm=False,cascade=True),dict(apply,cascadeToken="x"),
                        dict(apply,previewToken="x"),dict(apply,confirmCascade=True),
                        dict(apply,confirm=None),dict(apply,confirm="true"),dict(apply,confirm=1)]:
                api(route,bad,status=400)
                c.example("knowledge_archive",bad,False)
        else:
            apply.update(confirm=flag)
        declined = flag is False or (multi and flag is None)
        def http():
            return api(route,apply,status=400 if declined else 200)
        def mcp():
            return c.example("knowledge_archive",apply)
        one,two = (http,mcp) if first=="http" else (mcp,http)
        saved = one()
        if declined:
            assert saved == two() and saved["error"]["code"] == ("archive_declined" if flag is False else "cascade_confirmation_required")
            assert state() == before
            apply.update(confirm=True)
            declined = False
            saved = one()
        assert saved["archivedCount"] == 1+multi and two() == dict(saved,replayed=True)
        assert not api("")["importantKnowledge"]
        before = state()
        for data, code in [(dict(apply, confirm=False), "archive_declined"),
                           (dict(apply, confirm=False, cascade=True), "invalid_input")]:
            assert api(route, data, status=400)["error"]["code"] == code, data
            c.reject("knowledge_archive", code, **data)
        if flag is None and not multi:
            assert api(route,dict(apply,confirm=True),status=409)["error"]["code"] == "idempotency_conflict"
        assert state()==before
        undo = dict(action="restore",key=key,expectedVersion=2,clientMutationId="undo-"+key)
        assert api(route,undo)["version"] == 3
        assert c.example("knowledge_archive",undo)["replayed"]
        assert api("/knowledge/"+key)["children"] == []
    assert api(route,dict(action="list")) == c.example("knowledge_archive",dict(action="list"))
    api("/knowledge", dict(key="tree", title="Tree", clientMutationId="tree"))
    preview = dict(action="preview", key="tree", expectedVersion=1)
    token = api(route, preview)["preview"]["token"]
    api("/knowledge", dict(key="leaf", title="Leaf", parentKeys=["tree"], clientMutationId="leaf"))
    outdated = dict(preview, action="archive", token=token, confirm=True, clientMutationId="old-plan")
    before = state()
    error = api(route, outdated, status=409)
    assert error["error"]["code"] == "stale_plan" and c.example("knowledge_archive", outdated) == error
    current = c.example("knowledge_archive", preview)["preview"]
    assert len(current["records"]) == 2 and current["token"] != token and state() == before
    fresh = dict(outdated, token=current["token"], clientMutationId="fresh-plan")
    assert c.example("knowledge_archive", fresh)["archivedCount"] == 2
    assert api(route, fresh)["replayed"]
    print("Changed archive plan refused on HTTP and MCP, fresh token and ID accepted")
    print("Archive 2 sizes x 3 confirmations x 2 first transports, pins, replay and explicit decline passed")


def work(api,c,state):
    for i in range(1,4):
        data=dict(title=f"Task {i}",clientMutationId=f"task-{i}")
        assert api("/work",data)["item"] == i
        assert c.example("work_create",data)["replayed"]
    path="/work/1/activity"
    progress=dict(expectedVersion=1,clientMutationId="step",action=dict(type="progress",summary="Started"))
    comment=dict(clientMutationId="message",action=dict(type="comment",body="Note"))
    before=state()
    no_version={k:v for k,v in progress.items() if k!="expectedVersion"}
    for invalid in [no_version,dict(no_version,action=dict(progress["action"],expectedVersion=1)),
                    dict(progress,action=dict(progress["action"],expectedVersion=1)),
                    dict(progress,action=dict(progress["action"],expectedVersion=9)),
                    dict(progress,expectedVersion=None),dict(comment,expectedVersion=1),
                    dict(comment,action=dict(comment["action"],expectedVersion=1))]:
        api(path,invalid,status=400)
        c.example("work_activity",dict(invalid,item=1),False)
    stale=dict(progress,expectedVersion=8)
    conflict=api(path,stale,status=409)
    assert c.example("work_activity",dict(stale,item=1))==conflict
    assert conflict["error"]["code"]=="version_conflict" and conflict["error"]["currentVersion"]==1
    assert state()==before
    first=api(path,progress)
    assert first["version"]==2 and c.example("work_activity",dict(progress,item=1))==dict(first,replayed=True)
    assert api(path,dict(progress,action=dict(progress["action"],summary="Changed")),status=409)["error"]["code"]=="idempotency_conflict"
    second=c.example("work_activity",dict(comment,item=1))
    assert second["version"]==2 and api(path,comment)==dict(second,replayed=True)
    next_step=dict(progress,expectedVersion=2,clientMutationId="next")
    assert c.example("work_activity",dict(next_step,item=1))["version"]==3
    assert api(path,next_step)["replayed"]
    events=c.example("work_get",dict(items=[dict(item=1,read=dict(type="activity"))]))["items"][0]["activity"]
    assert [(r["event"],r["version"]) for r in events]==[("progress",3),("comment",2),("progress",2),("created",1)]
    before=state()
    dep=dict(operation="add",dependsOn=3)
    for op,action in [("dependency-update",dep),("move",dict(parent=None,placement=dict(type="first"),expectedOrders=[])),
                      ("epic-move",dict(plannedStartDate=None,expectedEpicOrderVersion=1,placement=dict(type="last")))]:
        base=dict(clientMutationId="dep",expectedVersion=3)
        url="/work/1/"+op
        for bad in [dict(base,**action),dict(base,action=action,**action),dict(base,action=[action]),
                    dict(base,item=1,action=action),dict(base,action=dict(action,type="move")),
                    dict(base,action=dict(action,type={"dependency-update":"dependency","epic-move":"epic_move","move":"move"}[op]))]:
            api(url,bad,status=400)
    api("/work/1/dependency-update",dict(base,dependsOn=2,action=dict(dep,type="move")),status=400)
    assert state()==before
    call=dict(base,action=dep)
    r=api("/work/1/dependency-update",call)
    assert c.example("work_plan",dict(call,item=1,action=dict(dep,type="dependency")))==dict(r,replayed=True)
    assert api("/work/1")["card"]["openBlockers"]==1
    def order(parent):
        return dict(parent=parent,version=c.example("work_find",dict(parent=parent,sort="manual"))["orderVersion"])
    move=dict(parent=3,placement=dict(type="first"),expectedOrders=[order(None),order(3)])
    data=dict(action=move,clientMutationId="move",expectedVersion=api("/work/2")["card"]["version"])
    made=api("/work/2/move",data)
    assert c.example("work_plan",dict(data,item=2,action=dict(move,type="move")))==dict(made,replayed=True)
    assert api("/work/2")["card"]["parent"]==3
    print("Progress/comment matrix, versions, event order, dependency and move passed")
    return progress


def document_routes(api, c, state):
    """Action names are ordinary keys in document paths, including PATCH /archive."""
    def read(key):
        row = api(f"/knowledge/{key}?body=full")
        assert row == c.example("knowledge_read", dict(records=[dict(key=key, body="full")]))["records"][0]
        events = api(f"/knowledge/{key}/activity", dict(action="list"))
        assert events == c.example("knowledge_activity", dict(key=key, action="list"))
        parents = api(f"/knowledge/{key}")["parents"]
        return row["version"], row["body"]["content"], parents, events["items"]

    names = ("archive", "export", "import", "preview", "activity", "link", "unlink", "plain")
    for key in ("other", *names):
        created = api("/knowledge", dict(key=key, title=key, body="Original",
                      parentKeys=[] if key == "other" else ["other"], clientMutationId="create-" + key))
        assert created["version"] == 1
    other = read("other")
    assert other[:2] == (1, "Original")
    for key in names:
        path = "/knowledge/" + key
        initial = read(key)
        assert initial[:3] == (1, "Original", ["other"])
        patch = dict(expectedVersion=1, clientMutationId="conflict-" + key,
                     patch=dict(body="Changed via " + key))
        before = state()
        for supplied in ("other", key):
            error = api(path, dict(patch, key=supplied), "PATCH", 400)["error"]
            assert error["code"] == "invalid_input"
            assert state() == before and read(key) == initial and read("other") == other

        saved = api(path, patch, "PATCH")
        assert saved == dict(key=key, version=2, replayed=False)
        updated = read(key)
        assert updated[:3] == (2, patch["patch"]["body"], ["other"])
        event, *prior = updated[3]
        assert (event["action"], event["version"]) == ("updated", 2) and prior == initial[3]
        after = state()
        # Even a known mutation ID must not turn malformed input into a replay.
        for supplied in (key, "other"):
            assert api(path, dict(patch, key=supplied), "PATCH", 400)["error"]["code"] == "invalid_input"
        assert c.example("knowledge_update", dict(patch, key=key)) == dict(saved, replayed=True)
        assert state() == after and read(key) == updated and read("other") == other
        print("PATCH", key, "both duplicate keys refused, same ID committed v2 once, MCP replay unchanged")

    # A suffix selects the action, even if the document has the same name.
    before = state()
    add = dict(parentKey="plain", expectedVersion=0, clientMutationId="add-named-edge")
    remove = dict(parentKey="other", expectedVersion=1, clientMutationId="remove-named-edge")
    export = dict(representation="json")
    for operation, body in (("link", add), ("unlink", remove), ("activity", dict(action="list")),
                            ("export", export)):
        path = f"/knowledge/{operation}/{operation}"
        for supplied in (operation, "other"):
            assert api(path, dict(body, key=supplied), status=400)["error"]["code"] == "invalid_input"
    bundle = api("/knowledge/export/export", export)
    assert [r["key"] for r in bundle["records"]] == ["export"]
    assert state() == before
    assert api("/knowledge/link/link", add)["edgeVersion"] == 1
    assert api("/knowledge/unlink/unlink", remove)["edgeVersion"] == 2
    assert sorted(read("link")[2]) == ["other", "plain"] and read("unlink")[2] == []

    # The same URL with POST selects the archive action and takes its key from the body.
    route = "/knowledge/archive"
    preview = dict(action="preview", key="archive", expectedVersion=2)
    before = state()
    plan = api(route, preview)["preview"]
    archive = dict(preview, action="archive", token=plan["token"], clientMutationId="archive-by-name")
    assert api(route, dict(archive, confirm=False), status=400)["error"]["code"] == "archive_declined"
    assert state() == before
    assert api(route, archive)["archivedCount"] == 1
    assert c.example("knowledge_archive", archive)["replayed"]
    print("POST /knowledge/archive preview, decline, apply and replay for key archive passed")


def imports(api,c,state,cmd,env,root):
    bundle=api("/knowledge/doc/export",dict(representation="json",includeDescendants=False))
    assert len(bundle["records"])==1
    bundle["records"][0]["body"]="imported"
    path=root/"transfer.json"
    path.write_text(json.dumps(bundle))
    def send(fields,preview=False,status=200,parent=None):
        data=b""
        for name,value in [("file",path.read_bytes()),*fields]:
            data+=f'--Boundary\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n'.encode()
            data+=(value if isinstance(value,bytes) else value.encode())+b"\r\n"
        base = "/knowledge" + (f"/{parent}" if parent else "") + "/import"
        return api(base+("/preview" if preview else ""),data+b"--Boundary--\r\n",
                   status=status,**{"Content-Type":"multipart/form-data; boundary=Boundary"})
    before=state()
    plan=send([],True)
    assert plan==cli(cmd,env,"knowledge", "import", "preview","--file",path)
    for parent in ("import", "preview"):
        scoped = send([], True, parent=parent)
        assert scoped == cli(cmd, env, "knowledge", "import", "preview", "--file", path, "--parent", parent)
        assert scoped["planHash"] != plan["planHash"]
        send([("parent", "other")], True, 400, parent=parent)
    fields=[("planHash",plan["planHash"]),("clientMutationId","transfer")]
    for extra in [fields, [("resolutions","[]")], [("file","{}")], [("other","x")]]:
        send(extra,True,400)
    send([],status=400)
    send(fields+fields,status=400)
    row='{"sourceKey":"doc","action":"overwrite"}'
    for invalid in ['['+row+','+row+']','[{"sourceKey":"doc","sourceKey":"doc","action":"skip"}]',
                    '[{"sourceKey":"doc","action":"skip","action":"overwrite"}]',
                    '[{"sourceKey":"doc","action":"skip","key":"bad"}]',
                    '[{"sourceKey":"unknown","action":"skip"}]']:
        send(fields+[("resolutions",invalid)],status=400)
    assert state()==before
    data=fields+[("resolutions","["+row+"]")]
    assert send(data)["updated"]==1
    assert send(data)["replayed"]
    choices=root/"choices.json"
    choices.write_text('{"doc":{"action":"overwrite"}}')
    assert cli(cmd,env,"knowledge", "import", "apply","--file",path,"--plan-hash",plan["planHash"],
               "--mutation-id","transfer","--resolutions",choices)["replayed"]
    assert api("/knowledge/doc")["version"]==4
    print("Multipart fields, resolution keys and HTTP to CLI receipt passed")


def run(root,cmd,env):
    cli(cmd,env,"project", "init", "--name","Contracts")
    sequence=itertools.count()
    def state():
        # Compare all persisted rows, including generation, edges and receipts.
        path=root/f"state-{next(sequence)}.gz"
        cli(cmd,env,"storage", "backup","--file",path)
        tables={}
        for line in gzip.decompress(path.read_bytes()).splitlines()[1:-1]:
            if line.startswith(b"@"):
                table=tables[line]=[]
            else:
                table.append(line)
        populated = {k.split()[0] for k, rows in tables.items() if rows}
        assert {b"@knowledge", b"@receipts"} <= populated, populated
        return {k:sorted(v) for k,v in tables.items()}
    with serve(cmd,env,root) as (_,_,api), Checked(cmd,env) as c:
        api("")
        c.example("knowledge_create",dict(key="doc",title="Doc",summary="Clear",tags=["tag"],body="a",clientMutationId="doc"))
        variants(c,state)
        raw_inputs(api,c,state)
        history(api,c,state)
        progress=work(api,c,state)
        archives(api,c,state)
        document_routes(api, c, state)
        imports(api,c,state,cmd,env,root)
        before=state()
        c.reject_identity_fields()
        assert state() == before, "host identity injection changed the project"
        # The host must reject an oversized body, even with a supported MIME.
        api("/work",b" "* (12*1024*1024 + 1),status=413)
        assert state()==before
        if cmd[1] == "--sqlite":
            request = dict(title="After contention", clientMutationId="busy")
            next_item = cli(cmd, env, "storage", "doctor")["nextItem"]
            # A real driver error contains private text. No adapter may echo it
            # or reserve the command ID when the transaction aborts.
            diagnostic = "SELECT private_marker postgres://private_address"
            failure = dict(code="storage_error", kind="storage", retryable=False)
            with sqlite3.connect(cmd[2]) as setup:
                setup.execute(f"""CREATE TRIGGER reject_task BEFORE INSERT ON tasks
                                  BEGIN SELECT RAISE(ABORT, '{diagnostic}'); END""")
                try:
                    assert api("/work", request, status=500) == {"error":failure}
                    assert c.example("work_create", request) == {"error":failure}
                    assert process(cmd, env, "work", "create", "--title", request["title"],
                                   "--mutation-id", "busy", exit_code=1) == dict(failure, mutationId="busy")
                finally:
                    setup.execute("DROP TRIGGER reject_task")
            assert state() == before
            print("CLI 1, HTTP 500 and MCP storage_error redacted driver text and rolled back")
            with sqlite3.connect(cmd[2]) as lock:
                lock.execute("BEGIN IMMEDIATE")
                busy = api("/work", request, status=503)
                assert busy == {"error": dict(code="storage_busy", kind="temporary", retryable=True)}
                assert c.example("work_create", request) == busy
            assert state() == before
            created = c.example("work_create", request)
            assert created["replayed"] is False and created["item"] == next_item
            assert api("/work", request) == dict(created, replayed=True)
            print("HTTP 503 and MCP storage_busy left no receipt, exact retry and replay passed")
    backup=root/"state.gz"
    cli(cmd,env,"storage", "backup","--file",backup)
    from work_history import damaged, rejected
    for field, value in [("expectedVersion", 99), ("summary", "")]:
        bad = root/("bad-" + field + ".gz")
        content, _ = damaged(backup.read_bytes(), "activity", dict(item=1, seq=2), "event",
                             lambda e: e["details"].update({field:value}))
        bad.write_bytes(content)
        rejected([BIN], ENV, "invalid_progress", "storage", "verify", "--file", bad)
    restored=[BIN,"--sqlite",root/"restored.sqlite"]
    cli(restored,ENV,"storage", "restore","--file",backup)
    for target,options in [(cmd,env),(restored,ENV)]:
        with serve(target,options,root) as (_,_,api), Client(target,options) as c:
            api("")
            assert api("/work/1/activity",progress)["replayed"]
            assert c.call("work_activity",item=1,**progress)["replayed"]
        cli(target,options,"storage", "doctor")
    print(cmd[1],"progress after restart and backup recovery, doctor passed")


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--both",action="store_true")
    opts=parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp),[BIN,"--sqlite",Path(tmp)/"local.sqlite"],ENV)
    if opts.both:
        with tempfile.TemporaryDirectory() as tmp:
            with postgres(Path(tmp)) as (cmd,env,_):
                run(Path(tmp),cmd,env)
