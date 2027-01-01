"""Regression checks for the Standalone contract on disposable databases."""
import argparse
import json
import tempfile
from pathlib import Path
from experiment import BIN, ENV, Client, postgres, cli, schema_objects
from work import Work


def moves(w):
    p, q = w.new("First"), w.new("Second")
    a = w.new("Deliverable", parent=p)
    d = w.new("Consumer")
    w.change(a, "complete")
    w.dep(d, a)
    w.change(d, "submit", report=dict(type="new", result="ok", verification="tests"))
    def move(old, new):
        orders = [dict(parent=i, version=w.find(parent=i, sort="manual")["orderVersion"])
                  for i in (old, new)]
        w.change(a, "move", "plan", parent=new, placement=dict(type="last"), expectedOrders=orders)
    def snapshot():
        card = w.get(d)
        card.pop("orderVersion")  # Moving to the root changes its list version.
        return card, w.get(d, "current_report"), w.pages(d, "activity")
    before = snapshot()
    versions = [w.get(i)["basisVersion"] for i in (p, q)]
    move(p, q)
    assert snapshot() == before, "reparenting invalidated a consumer of an unchanged result"
    assert [w.get(i)["basisVersion"] for i in (p, q)] == [v+1 for v in versions]
    move(q, None)
    move(None, p)
    assert snapshot() == before
    shared = w.new("Both paths")
    w.dep(shared, p)
    w.dep(shared, q)
    v = w.get(shared)["basisVersion"]
    move(p, q)
    assert w.get(shared)["basisVersion"] == v+1
    w.change(a, "start", reason="more work")
    assert not w.get(d)["result"]["reportCurrent"]


def lookup(w):
    for k, title in [("first", "cobalt red"), ("second", "cobolt blue")]:
        w.call("knowledge_create", key=k, title=title, clientMutationId=k)
        w.new(title)
    for scope in ["knowledge", "work"]:
        def find(query):
            return w.call("project_search", scope=scope, query=query)["items"]
        hits = find("cobalt blue")
        assert hits == find("blue cobalt") and len(hits) == 1 and hits[0]["approximate"]
        assert not find('"cobalt blue"')
        assert not find("cobalt red")[0]["approximate"]
    i = w.new("ПРОВЕРКА 50%_ok", priority="high")
    assert [t["item"] for t in w.find(query="верка 50%_", priorities=["high"],
                                      statuses=["planned"])["items"]] == [i]
    w.change(i, "update", "plan", patch=dict(title="edited"))
    assert not w.find(query="верка")["items"]
    for j in range(3):
        w.new("Exact prefix", labels=[f"marker{j}"])
    assert not w.find(query="prefix\nmarker")["items"]
    first=w.find(query="prefix",limit=2)
    last=w.find(query="prefix",limit=2,after=first["nextCursor"])
    assert len(first["items"])==2 and len(last["items"])==1 and not last["nextCursor"]


def sources(w):
    i = w.new("Sources")
    for n in range(11):
        assert "knowledgeTruncated" not in w.get(i)
        key = f"guide-{10+n}"
        w.call("knowledge_create", key=key, title=key, clientMutationId=key)
        w.call("project_relation_update", action={"type":"add", "kind":"references",
               "from":dict(type="work",item=i), "to":dict(type="knowledge",key=key)},
               clientMutationId=f"link-{n}")
    assert w.get(i)["knowledgeTruncated"] and len(w.get(i)["knowledge"]) == 10
    assert len(w.pages(i, "references")) == 11
    schema = w.c.schemas["knowledge_read"]
    records = schema["properties"]["records"]
    assert (records.get("minItems"), records.get("maxItems")) == (1, 10)
    assert "records" not in schema.get("required", [])
    batch = [dict(key=f"guide-{n}", body="outline") for n in range(10, 21)]
    for invalid in ([], batch, [batch[0], dict(key=batch[0]["key"], body="full")]):
        error = w.c.call("knowledge_read", records=invalid)["error"]
        assert error["code"] == "expected_1_to_10_unique_ids" and "10" in error["hint"]
    rows = [row for part in (batch[:10], batch[10:])
            for row in w.call("knowledge_read", records=part)["records"]]
    assert [row["key"] for row in rows] == [req["key"] for req in batch]

    selection = next(v["properties"]["sections"] for v in schema_objects(schema)
                     if "sections" in v["properties"])
    assert (selection["minItems"], selection["maxItems"]) == (1, 20)
    w.call("knowledge_create", key="lines", title="Lines", body="x\n" * 21, clientMutationId="lines")
    for count in (0, 1, 11, 20, 21):
        parts = [dict(startLine=i+1, lineCount=1) for i in range(count)]
        request = dict(key="lines", body=dict(expectedVersion=1, sections=parts))
        row, other = w.call("knowledge_read", records=[request, batch[0]])["records"]
        assert "headings" in other
        if 1 <= count <= 20:
            assert row["sections"][0]["endLine"] == count
        else:
            assert row["error"] == "invalid_sections"
    print(len(w.c.schemas), "MCP tools, records 10/11/duplicate, sections 0/1/11/20/21")

    views = schema_objects(w.c.schemas["work_get"])
    props = next(v["properties"] for v in views if "recentActivity" in v["properties"])
    activity = props["recentActivity"]
    assert (activity["minimum"], activity["maximum"]) == (1, 10)
    card = w.call("work_get", items=[dict(item=i)])["items"][0]
    assert card["card"]["item"] == i and "activity" not in card
    for count in (0, 1, 10, 11):
        req = dict(item=i, read=dict(type="card", recentActivity=count))
        row = w.call("work_get", items=[req])["items"][0]
        if count in (1, 10):
            assert len(row["activity"]) == count
        else:
            assert row["error"] == "invalid_activity_limit" and "10" in row["hint"]


def response_budget(w):
    def full(keys):
        return w.c.call("knowledge_read", records=[dict(key=k, body="full") for k in keys])

    def oversized(keys):
        error = full(keys)["error"]
        assert error["code"] == "response_too_large"
        assert "charOffset=0" in error["hint"] and "nextChar" in error["hint"]

    # A single escaped record exceeds the shared reader's byte budget.
    w.call("knowledge_create", key="escaped", title="Escaped", body='"' * 262144,
           clientMutationId="escaped")
    oversized(["escaped"])
    keys = ["first-half", "second-half"]
    for key in keys:
        w.call("knowledge_create", key=key, title=key, body="a", clientMutationId=key)
    def size(data):
        return len(json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode())
    remaining = 524288 - size(full(keys)) + 2
    for n, key in enumerate(keys):
        # Include multi-byte UTF-8 and JSON escaping in the exact byte count.
        prefix = '界"\\' * 1024
        budget = remaining // 2 + n * (remaining % 2)
        chunk = prefix + "x" * (budget - (size(prefix) - 2))
        w.call("knowledge_update", key=key, expectedVersion=1, patch=dict(body=chunk),
               clientMutationId="fill-" + key)
    assert size(full(keys)) == 524288
    w.call("knowledge_update", key=key, expectedVersion=2, patch=dict(body=chunk + "x"),
           clientMutationId="extra-byte")
    # Only the outer records object pushes this over the MCP limit.
    oversized(keys)
    print("MCP structured JSON 524288 accepted, 524289 rejected, oversized reader hint preserved")


def changed_between_pages(w):
    text = "雪éА🦀e\u0301 " * 10000
    key = "mixed"
    w.call("knowledge_create", key=key, title=key, body=text, clientMutationId=key)
    def read(version, offset):
        request = dict(key=key, body=dict(expectedVersion=version, charOffset=offset))
        row, other = w.call("knowledge_read", records=[request, dict(key="stable")])["records"]
        assert other["version"] == 1
        return row
    w.call("knowledge_create", key="stable", title="Stable", clientMutationId="stable")
    first = read(1, 0)["body"]
    assert first["nextChar"] == 32768 and first["content"] == text[:32768]
    text = "new " + text
    w.call("knowledge_update", key=key, expectedVersion=1, patch=dict(body=text), clientMutationId="replace")
    stale = read(1, first["nextChar"])
    assert stale["error"] == "version_conflict" and stale["version"] == 2 and "body" not in stale
    result = ""
    while True:
        page = read(stale["version"], len(result))["body"]
        result += page["content"]
        if "nextChar" not in page:
            break
        assert page["content"] and page["nextChar"] == len(result), page["nextChar"]
    assert result == text


def pages(w):
    for key, body in [("long", '"' * 262144), ("unicode", "🦀" * 65536),
                      ("outline", "# Title\n"*9000)]:
        w.call("knowledge_create", key=key, title=key, body=body, clientMutationId=key)
        def read(mode):
            return w.call("knowledge_read", records=[dict(key=key,body=mode)])["records"][0]
        if key == "outline":
            r = read("outline")
            count = len(r["headings"])
            while r.get("nextHeading") is not None:
                assert r["headings"] and r["nextHeading"] == count <= 9000, (count, r["nextHeading"])
                r = read(dict(expectedVersion=1, headingOffset=r["nextHeading"]))
                count += len(r["headings"])
            assert count == 9000
        for historical in [False, True]:
            text, offset = "", 0
            while offset is not None:
                if historical:
                    r = w.call("knowledge_activity", action="get_revision", key=key,
                               version=1, charOffset=offset)["record"]["body"]
                else:
                    r = read(dict(expectedVersion=1, charOffset=offset))["body"]
                assert r["content"] and len(text) + len(r["content"]) <= len(body), (key, offset)
                text += r["content"]
                offset = r.get("nextChar")
                assert offset is None or offset == len(text), (key, offset, len(text))
            assert text == body
        assert read(dict(expectedVersion=2, charOffset=0))["error"] == "version_conflict"


def run(cmd,env):
    cli(cmd,env,"project", "init", "--name","Standalone")
    with Client(cmd,env) as c:
        w = Work(c)
        for test in [moves, lookup, sources, pages, response_budget, changed_between_pages]:
            test(w)
            print(cmd[1],test.__name__, "passed",flush=True)
    assert cli(cmd,env,"storage", "doctor")["ok"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="standalone-") as tmp:
        run([BIN,"--sqlite",Path(tmp)/"demo тест.sqlite"],ENV)
        if args.both:
            with postgres(Path(tmp)) as (cmd,env,_):
                run(cmd,env)
