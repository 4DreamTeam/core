"""End-to-end Knowledge scenarios on ephemeral databases via the release CLI and MCP."""
import argparse
import gzip
import json
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from experiment import BIN, ENV, Client, postgres, record, cli


def create(c, key, **kwargs):
    title = kwargs.pop("title", key)
    result = c.call("knowledge_create", key=key, title=title, clientMutationId="create-"+key, **kwargs)
    assert result == {"key": key, "version": 1, "replayed": False}, result


def change(c, key, version, mid, **patch):
    return c.call("knowledge_update", key=key, expectedVersion=version, clientMutationId=mid,
                  reason="Review", patch=patch)


def replace(*pairs):
    return {"operations": [dict(op="replace", old=old, new=new) for old, new in pairs]}


def search(c, query, **opts):
    return c.call("project_search", scope="knowledge", query=query, **opts)["items"]


def check_listed(page, meta):
    row = next(r for r in page["records"] if r["key"] == meta["key"])
    assert row["version"] == meta["version"]
    assert row["updatedAtMs"] == meta["updatedAtMs"]


def document(c):
    body = "# Глава\nвыпуск 🚀\n## Внутри\n```\n# код\n```\n# Дубль\nа\n# Дубль\nб\n# Итог\nработает"
    create(c, "guide", title="  Руководство  ", summary="  Новая сборка ", body=body,
           tags=[" X ", "Ｘ", "РЕЛИЗ", "релиз"])
    create(c, "empty")
    create(c, "range", body="строка\n"*1000)
    assert record(c, "empty")["totalLines"] == 0
    meta = record(c, "guide")
    check_listed(c.call("knowledge_read"), meta)
    assert meta["title"] == "Руководство" and meta["summary"] == "Новая сборка"
    assert meta["tags"] == ["x", "релиз"] and meta["totalLines"] == 12
    records = c.call("knowledge_read", records=[
        {"key": "guide", "body": {"expectedVersion": 1, "sections": [
            "Итог", "Глава", "Внутри", {"startLine": 7, "lineCount": 1}]}},
        {"key": "absent"}, {"key": "empty", "body": "outline"},
        {"key": "range", "body": {"expectedVersion": 1, "sections": [{"startLine": 1, "lineCount": 1000}]}}
    ])["records"]
    assert [s["startLine"] for s in records[0]["sections"]] == [1, 11], records[0]
    assert records[0]["sections"][0]["endLine"] == 7
    assert records[1]["error"] == "resource_unavailable" and records[2]["headings"] == []
    assert records[3]["sections"][0]["endLine"] == 1000
    for part, err in [("Дубль", "ambiguous_heading"), ("код", "heading_not_found"),
                      ({"startLine": 0, "lineCount": 1}, "body_range_out_of_bounds"),
                      ({"startLine": 13, "lineCount": 2}, "body_range_out_of_bounds")]:
        assert record(c, "guide", body={"expectedVersion": 1, "sections": [part]})["error"] == err
    assert record(c,"range")["totalLines"] == 1001
    last=record(c,"range",body={"expectedVersion":1,"sections":[{"startLine":1000,"lineCount":4}]})
    assert last["sections"]==[{"startLine":1000,"endLine":1001,"content":"строка\n"}]
    before = record(c, "guide", body="full")
    assert before["body"]["content"] == body
    for patch, code in [
        (dict(bodyPatch=replace(("выпуск", "updated"), ("absent", "fail"))), "patch_not_found"),
        (dict(bodyPatch=replace(("Дубль", "ambiguous"))), "patch_ambiguous"),
        (dict(title="Bad\ntitle"), "invalid_title"),
        (dict(tags=list(map(str, range(51)))), "too_many_tags"),
        (dict(body="я"*131073), "invalid_body"),
        (dict(body="all", bodyPatch=replace(("выпуск","fail"))), "invalid_input"),
        ({}, "empty_change"),
    ]:
        response = change(c, "guide", 1, "edit", **patch)
        assert response.get("error", {}).get("code") == code, (code, response)
        assert record(c, "guide", body="full") == before, ("partial edit", code)
    patch = dict(bodyPatch=replace(("выпуск", "проверка"), ("работает","running tests")), summary=None)
    assert change(c, "guide", 1, "edit", **patch)["version"] == 2
    assert change(c, "guide", 1, "edit", **patch)["replayed"]
    assert change(c, "guide", 1, "stale", title="Bad")["error"]["code"] == "version_conflict"
    edited = record(c, "guide")
    assert edited["summary"] is None
    assert edited["updatedAtMs"] > meta["updatedAtMs"]
    check_listed(c.call("knowledge_read"), edited)
    check_listed(c.call("knowledge_read", view="catalog"), edited)
    assert record(c, "guide", body={"expectedVersion": 1, "sections": ["Итог"]})["error"] == "version_conflict"
    assert not search(c, '"выпуск"')
    for term in ("проверкой", "runs", '"running tests"', "РЕЛИЗ", "РУКОВОДСТВО"):
        assert search(c, term)[0]["key"] == "guide", term
    assert search(c, "runnign")[0]["approximate"]
    assert not search(c, '"tests running"')
    assert not search(c, 'релиз absent')
    history = dict(key="guide", action="list", limit=1)
    page = c.call("knowledge_activity", **history)
    assert page["items"][0]["action"] == "updated"
    assert c.call("knowledge_activity", **history, after=page["nextCursor"])["items"][0]["action"] == "created"
    snapshot = c.call("knowledge_activity", action="get_revision", key="guide", version=1)
    assert snapshot["record"]["body"] == body
    restored = c.call("knowledge_activity", action="restore", key="guide", sourceVersion=1, expectedVersion=2,
                      clientMutationId="restore", reason="Undo")
    assert restored["version"] == 3
    assert search(c, '"выпуск"')[0]["fragment"]["line"] == 2
    assert not search(c, "running")
    return records[0]


def link(c, child, parent, mid, version=0):
    return c.call("knowledge_link", key=child, parentKey=parent, action="remove" if version else "add",
                  expectedVersion=version, clientMutationId=mid)


def hierarchy(c, other):
    create(c,"a")
    create(c,"b", parentKeys=["a"])
    create(c,"c", parentKeys=["a"])
    create(c,"d", parentKeys=["b","c"])
    create(c,"outside")
    create(c,"shared", parentKeys=["a","outside"])
    assert record(c, "a")["childCount"] == 3
    assert record(c, "d")["parents"] == ["b","c"]
    assert link(c,"a","d","cycle")["error"]["code"] == "cycle"
    assert link(c,"d","b","rm",1)["edgeVersion"] == 2
    assert link(c,"d","b","add")["edgeVersion"] == 3
    assert link(c,"d","b","stale-edge",1)["error"]["code"] == "version_conflict"
    assert record(c,"d")["version"] == 1
    assert record(c,"d",view="parents")["items"][0] == {"key":"b","version":3}
    root = c.call("knowledge_read", limit=2)
    assert root["total"] == 5
    page = c.call("knowledge_read", after=root["nextCursor"])
    assert len(root["records"]) == 2 and len(page["records"]) == 3 and not page["nextCursor"]
    assert {x["key"] for x in root["records"] + page["records"]} == {"guide","empty","range","a","outside"}
    check_listed(page, record(c, "guide"))
    catalog = c.call("knowledge_read", view="catalog")
    assert catalog["total"] == 9
    check_listed(catalog, record(c, "d"))
    c.reject("knowledge_read", "invalid_cursor", view="catalog", after=root["nextCursor"])
    archive = dict(action="archive",key="a",expectedVersion=1)
    first = c.call("knowledge_archive", **dict(archive, action="preview"))["preview"]
    assert sorted(first["records"])==["a","b","c","d"]
    assert link(other,"d","outside","share")["active"]
    apply = dict(**archive,clientMutationId="cascade",token=first["token"],confirm=True)
    assert c.call("knowledge_archive", **apply)["error"]["code"] == "stale_plan"
    c.reject("knowledge_read", "invalid_cursor", after=root["nextCursor"])
    second = c.call("knowledge_archive", **dict(archive, action="preview"))["preview"]
    assert sorted(second["records"])==["a","b","c"]
    apply["token"]=second["token"]
    c.reject("knowledge_archive", "archive_declined", **dict(apply, confirm=False))
    assert c.call("knowledge_archive", action="list")["total"] == 0
    assert c.call("knowledge_archive", **apply)["archivedCount"]==3
    assert c.call("knowledge_archive", **apply)["replayed"]
    assert record(c,"d")["parents"]==["outside"]
    assert record(c,"shared")["parents"]==["outside"]
    assert record(c,"b")["error"]=="resource_unavailable"
    assert not search(c, "b")
    assert search(c, "b", lifecycle="archived")[0]["key"] == "b"
    archived = c.call("knowledge_archive", action="list")
    assert archived["total"] == 3
    assert {r["key"] for r in archived["records"]} == {"a", "b", "c"}
    assert all(isinstance(row["updatedAtMs"], int) and row["updatedAtMs"] > 0 for row in archived["records"])
    assert c.call("knowledge_archive",action="restore",key="b",expectedVersion=2,clientMutationId="undo-b")["version"]==3
    assert record(c,"b")["parents"]==[] and record(c,"b")["children"]==[]
    create(c,"left")
    create(c,"right")
    with ThreadPoolExecutor(2) as pool:
        x=pool.submit(link,c,"left","right","left-link")
        y=pool.submit(link,other,"right","left","right-link")
        results=[x.result(),y.result()]
    assert sum(r.get("active",False) for r in results)==1
    assert sum(r.get("error",{}).get("code")=="cycle" for r in results)==1
    child, parent = ("left", "right") if results[0].get("active") else ("right", "left")
    for reader in (c, other):
        leaf, root = record(reader, child), record(reader, parent)
        assert leaf["parents"] == [parent] and root["children"] == [child]
        assert leaf["children"] == root["parents"] == []
    return second["records"]


def transfers(c, cmd, env, root):
    create(c,"tree")
    create(c,"branch",parentKeys=["tree"])
    create(c,"second",parentKeys=["tree"])
    create(c,"leaf",parentKeys=["branch","second"],body="payload")
    raw = root/"bundle.json"
    packed = root/"bundle.gz"
    cli(cmd,env,"knowledge", "export","--root","tree","--file",raw)
    cli(cmd,env,"knowledge", "export","--root","tree","--file",packed,"--gzip")
    bundle=json.loads(raw.read_bytes())
    assert len(bundle["records"])==4 and len(bundle["links"])==4
    assert json.loads(gzip.decompress(packed.read_bytes()))["records"]==bundle["records"]
    def preview(file, *args, failure=None):
        action = "apply" if "--plan-hash" in args else "preview"
        return cli(cmd, env, "knowledge", "import", action, "--file", file, *args, failure=failure)
    assert len(preview(packed)["unchanged"])==4
    c.reject("knowledge_create", "resource_unavailable", key="bad", title="invalid",
             parentKeys=["missing"], clientMutationId="bad")
    assert record(c,"bad")["error"]=="resource_unavailable"
    # Recreate the entire diamond under a different parent, keeping the shared leaf.
    tree=json.loads(raw.read_bytes())
    for r in tree["records"]:
        r["key"]="copy-"+r["key"]
    for pair in tree["links"]:
        for key in ("parentKey","childKey"):
            pair[key]="copy-"+pair[key]
    raw.write_text(json.dumps(tree))
    hash_value=preview(raw,"--parent","empty")["planHash"]
    original = raw.read_bytes()
    tree["exportedAt"] = tree["exportedAt"].removesuffix("+00:00") + "Z"
    raw.write_text(json.dumps(tree))
    assert preview(raw,"--parent","empty")["planHash"] != hash_value
    preview(raw,"--parent","empty","--plan-hash",hash_value,"--mutation-id","changed-time",failure="stale_plan")
    assert record(c,"copy-tree")["error"] == "resource_unavailable"
    raw.write_bytes(original)
    copied=preview(raw,"--parent","empty","--plan-hash",hash_value,"--mutation-id","copy")
    assert copied["created"]==4 and copied["linksCreated"]==5
    assert record(c,"copy-tree")["parents"]==["empty"]
    assert record(c,"copy-leaf")["parents"]==["copy-branch","copy-second"]
    def source(key):
        return {"key":key,"title":key,"tags":[],"body":"new body","summary":None}
    bundle["records"]=[source(k) for k in ["guide","leaf","a","tree","new"]]
    bundle["links"]=[]
    raw.write_text(json.dumps(bundle))
    plan=preview(raw)
    assert {r["kind"] for r in plan["conflicts"]}=={"same_location","different_location","archived"}
    choices=root/"resolutions.json"
    choices.write_text(json.dumps(dict(guide={"action":"overwrite"},leaf={"action":"rename","key":"leaf-copy"},
                                       a={"action":"skip"},tree={"action":"auto_suffix"})))
    def apply(plan, failure=None):
        return preview(raw,"--plan-hash",plan["planHash"],"--mutation-id","import",
                       "--resolutions", choices, failure=failure)
    assert change(c,"guide",3,"change",title="Changed")["version"]==4
    apply(plan, failure="stale_plan")
    plan=preview(raw)
    saved=choices.read_text()
    invalid=json.loads(saved)
    invalid["leaf"]={"action":"overwrite"}
    choices.write_text(json.dumps(invalid))
    apply(plan, failure="invalid_resolution")
    invalid["leaf"]={"action":"rename","key":"outside"}
    choices.write_text(json.dumps(invalid))
    apply(plan, failure="key_exists")
    assert record(c,"guide")["version"]==4
    assert record(c,"new")["error"]=="resource_unavailable"
    choices.write_text(saved)
    result=apply(plan)
    assert result["created"]==3 and result["updated"]==1 and result["skipped"]==1
    assert apply(plan)["replayed"]
    assert record(c,"leaf-copy")["version"]==1
    assert record(c,"tree-2")["version"]==1
    assert record(c,"guide")["version"]==5
    assert len(search(c,'"new body"'))==4
    first=c.call("project_search",scope="knowledge",query="new body",limit=2)
    next_page=c.call("project_search",scope="knowledge",query="new body",limit=2,after=first["nextCursor"])
    assert next_page["nextCursor"] is None
    assert len({r["key"] for r in first["items"]+next_page["items"]})==4
    c.reject("project_search", "invalid_cursor", scope="knowledge", query="other", after=first["nextCursor"])
    bundle["links"]=[dict(parentKey="new",childKey="guide"),dict(parentKey="guide",childKey="new")]
    raw.write_text(json.dumps(bundle))
    preview(raw, failure="cyclic_bundle")
    packed.write_bytes(gzip.compress(b"x"*(50*1024*1024+1)))
    preview(packed, failure="bundle_too_large")
    return result


def run(cmd,env,root):
    cli(cmd,env,"project", "init", "--name","Knowledge")
    with Client(cmd,env) as c, Client(cmd,env) as second:
        state=[document(c),hierarchy(c,second),transfers(c,cmd,env,root)]
    with Client(cmd,env) as c:
        assert record(c,"guide")["version"]==5
        assert len(search(c,'"new body"'))==4
        assert c.call("knowledge_archive",action="list")["total"]==2
    assert cli(cmd,env,"storage", "doctor")["ok"]
    print(cmd[1],"K1–K5, search, concurrency, restart passed")
    return state


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    args=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="knowledge-") as tmp:
        root=Path(tmp)
        first=run([BIN,"--sqlite",root/"core.sqlite"],ENV,root)
    if args.both:
        with tempfile.TemporaryDirectory(prefix="knowledge-") as tmp:
            root=Path(tmp)
            with postgres(root) as (cmd,env,_):
                assert first==run(cmd,env,root)
                print("Matching snapshots for sections, cascade and import")


if __name__=="__main__":
    main()
