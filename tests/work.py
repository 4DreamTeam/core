"""Work acceptance through real MCP stdio, always in a new local database."""
import argparse
import json
import itertools
import subprocess
import tempfile
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor

from experiment import BIN, ENV, Client, postgres, cli, schema_objects


class Work:
    def __init__(self, c):
        self.c = c
        self.ids = itertools.count()

    def call(self, name, **args):
        r = self.c.call(name, **args)
        assert "error" not in r, (name, args, r)
        return r

    def get(self, i, kind="card", **kwargs):
        row, = self.call("work_get", items=[dict(item=i, read=dict(type=kind, **kwargs))])["items"]
        assert row["item"] == i and "error" not in row, row
        if kind == "card":
            assert row["card"]["item"] == i
        return row["report" if kind == "current_report" else kind]

    def find(self, **args):
        return self.call("work_find", **args)

    def new(self, title="Check", **kw):
        return self.call("work_create", title=title, clientMutationId=f"new-{next(self.ids)}", **kw)["item"]

    def change(self, i, action, tool="execute", error=None, **opts):
        cmd = dict(item=i, clientMutationId=f"mut-{next(self.ids)}")
        if action == "progress":
            cmd["expectedVersion"] = opts.pop("expectedVersion")
        elif tool != "activity":
            cmd["expectedVersion"] = self.get(i)["version"]
        cmd["action"] = action if tool == "archive" else dict(type=action, **opts)
        r = self.c.call("work_"+tool, **cmd)
        if error:
            assert r.get("error", {}).get("code") == error, (cmd, r, error)
        else:
            assert "error" not in r, (cmd, r)
        return r

    def dep(self, i, target, op="add", **kw):
        return self.change(i, "dependency", "plan", operation=op, dependsOn=target, **kw)

    def pages(self, i, kind, **args):
        results, after, seen = [], None, set()
        while True:
            read = dict(type=kind, limit=7, **({"after":after} if after else {}), **args)
            row, = self.call("work_get", items=[dict(item=i, read=read)])["items"]
            assert row["item"] == i and len(row[kind]) <= read["limit"], row
            results.extend(row[kind])
            after = row["nextCursor"]
            if not after:
                return results
            assert row[kind] and after not in seen, ("pagination stalled", i, kind, len(results))
            seen.add(after)


def settings(w, cmd, env):
    first = w.new()
    explicit = w.new(requiresReview=True)
    assert not w.get(first)["requiresReview"] and "complete" in w.get(first)["nextStep"]
    assert w.get(explicit)["requiresReview"] and "complete" not in w.get(explicit)["nextStep"]
    assert w.change(first, "complete")["status"] == "done"
    w.change(explicit, "complete", error="review_required")
    report = dict(type="new", result="Done", verification="Checked")
    for item in (explicit, w.new()):
        review = w.change(item, "submit", report=report)
        assert review["status"] == "review"
        assert w.change(item, "accept", reportId=review["result"]["reportId"])["status"] == "done"
    def race(name):
        return subprocess.run([*cmd, "--json", "project", "update", "--expected-version", "1", "--name", name, "--require-review-by-default", "true",
                               "--mutation-id", name], env=env, capture_output=True, timeout=10)
    with ThreadPoolExecutor(2) as pool:
        pair = list(pool.map(race, ["A", "B"]))
    assert sorted(r.returncode for r in pair) == [0, 1], pair
    lost = json.loads(next(r.stderr for r in pair if r.returncode))["error"]
    assert lost["code"] == "version_conflict" and lost["currentVersion"] == 2, lost
    state = cli(cmd, env, "project", "get")
    assert state["name"] == ("B" if pair[0].returncode else "A") and state["version"] == 2
    assert w.call("project_resume")["project"]["version"] == 2
    required = w.new()
    assert w.get(required)["requiresReview"] and not w.get(first)["requiresReview"]
    assert not w.get(w.new(requiresReview=False))["requiresReview"]
    args = ["--source-version", "1", "--expected-version", "2"]
    plan = cli(cmd, env, "project", "restore", "preview", *args)
    cli(cmd, env, "project", "restore", "apply", *args, "--token", plan["token"], "--mutation-id", "reset-default")
    assert w.get(required)["requiresReview"] and not w.get(w.new())["requiresReview"]
    print(cmd[1], "Project default, overrides, direct closure, voluntary and required review, concurrent writers and restore passed")


def calendar(w):
    def scheduled(day, hours, epic=False):
        i = w.new("Calendar", labels=["calendar"], plannedStartDate=day,
                  plannedDurationHours=hours, isEpic=epic)
        assert w.get(i, "plan")["plannedStartDate"] == day
        return i

    def items(schedule):
        args = dict(schedule=schedule, labels=["calendar"])
        rows = w.find(**args)["items"]
        page = w.find(**args, limit=1)
        pages = list(page["items"])
        while page["nextCursor"]:
            page = w.find(**args, limit=1, after=page["nextCursor"])
            pages.extend(page["items"])
            assert len(pages) <= len(rows)
        assert pages == rows
        return [row["item"] for row in rows]

    end = "10000-01-01"
    last = "9999-12-31"
    maximum = 9_007_199_254_740_991
    early = scheduled("0001-01-01", maximum)
    for day in ("0000-01-01", "1900-02-29", "2027-02-29", "2026-04-31", "2026-2-03",
                "2026-02-3", " 2026-02-03", "2026-02-03 ", "+2026-02-03", "-001-02-03",
                "2026-02-03T00:00:00Z", "2026-02-03+01:00", "2026-02-03x", end):
        w.c.reject("work_create", "invalid_date", title="Rejected", plannedStartDate=day,
                   clientMutationId=f"bad-{next(w.ids)}")
    for hours in (0, -1, maximum + 1):
        w.c.reject("work_create", "invalid_duration", title="Rejected", plannedDurationHours=hours,
                   clientMutationId=f"bad-{next(w.ids)}")
    epic = scheduled(last, 1, True)
    assert epic == early + 1
    before = w.get(epic, "plan"), w.pages(epic, "activity")
    w.change(epic, "update", "plan", error="invalid_duration",
             patch=dict(title="Rejected", plannedDurationHours=maximum + 1))
    w.change(epic, "update", "plan", error="invalid_date", patch=dict(plannedStartDate=end))
    w.change(epic, "epic_move", "plan", error="invalid_date", plannedStartDate=end,
             placement=dict(type="before", item=early), expectedEpicOrderVersion=w.get(epic)["epicOrderVersion"])
    assert before == (w.get(epic, "plan"), w.pages(epic, "activity"))
    assert not w.find(query="Rejected", labels=["calendar"])["items"]
    for start, stop, code in [(end, end, "invalid_date"), (last, last, "invalid_period"),
                              (last, "9999-12-30", "invalid_period"), (last, "10000-01-02", "invalid_date")]:
        w.c.reject("work_find", code, schedule={"type":"period", "from":start, "to":stop})
    for month in ("10000-01", "0000-01", "2026-2", "2026-13"):
        w.c.reject("work_find", "invalid_date", schedule=dict(type="epics", month=month))
    period = {"type":"period", "from":last, "to":end}
    assert set(items(period)) == {early, epic}
    assert items(dict(period, epicsOnly=True)) == [epic]
    assert items(dict(type="epics", month="9999-12")) == [epic]
    scheduled("2000-02-29", 1)
    pending = scheduled("2028-02-29", 1)
    scheduled("2026-01-31", 24)
    overlap = scheduled("2026-01-31", 25)
    inside = scheduled("2026-02-02", 1)
    scheduled("2026-03-01", 1)
    assert set(items({"type":"period", "from":"2026-02-01", "to":"2026-03-01"})) == {early, overlap, inside}
    w.change(pending, "update", "plan", patch=dict(plannedStartDate=None))
    assert w.get(pending)["plannedDurationHours"] == 1
    w.change(epic, "update", "plan", patch=dict(plannedDurationHours=None))
    assert set(items(dict(type="unscheduled"))) == {epic, pending}
    assert items(period) == [early]
    assert items(dict(type="epics", month="9999-12")) == [epic]


def planning(w):
    criteria = [f"Проверка {n}" for n in range(21)]
    a = w.new("Тестирование документов", acceptanceCriteria=criteria, expectedOutcome="Running checks",
              description="Точный ответ\nDeploy core_worker", labels=["ops"], isEpic=True, priority="critical",
              plannedStartDate="2026-01-31", plannedDurationHours=25, requiresReview=True)
    b = w.new("Second epic", isEpic=True, plannedStartDate="2026-02-01",plannedDurationHours=24)
    c = w.new("Backlog", isEpic=True)
    assert w.get(a,"plan")["acceptanceCriteria"] == criteria
    assert w.find(query="ТОЧНЫЙ", priorities=["critical"], statuses=["planned"], labels=["OPS"])["items"][0]["item"]==a
    period = {"type":"period","from":"2026-02-01","to":"2026-02-02","epicsOnly":True}
    assert {r["item"] for r in w.find(schedule=period)["items"]} == {a,b}
    w.change(a,"update","plan",patch={"plannedDurationHours":24})
    assert [r["item"] for r in w.find(schedule=period)["items"]] == [b]
    for schedule in [dict(type="unscheduled",epicsOnly=True),dict(type="epics",month=None)]:
        assert [r["item"] for r in w.find(schedule=schedule)["items"]] == [c]
    v = w.get(a)["epicOrderVersion"]
    move = dict(plannedStartDate="2026-02-10",placement=dict(type="before",item=b),expectedEpicOrderVersion=v)
    w.change(a,"epic_move","plan",**move)
    w.change(a,"epic_move","plan",error="epic_order_conflict",**move)
    assert [r["item"] for r in w.find(schedule=dict(type="epics",month="2026-02"))["items"]] == [a,b]
    w.change(c,"update","plan",patch=dict(plannedDurationHours=5))
    w.change(c,"update","plan",patch=dict(plannedDurationHours=None))
    assert "plannedDurationHours" not in w.get(c) and w.get(c,"plan")["plannedDurationHours"] is None
    for q in ["документ","runs","core_worker",'"точный ответ"', "документоф"]:
        hits = w.call("project_search",scope="work",query=q)["items"]
        assert hits and hits[0]["ref"] == {"type":"work","item":a} and hits[0]["fragment"], (q,hits)
        assert hits[0]["approximate"] == (q=="документоф")
    assert not w.call("project_search",scope="work",query='"ответ точный"')["items"]
    cursor = w.find(limit=1)["nextCursor"]
    w.c.reject("work_find", "invalid_cursor", after=cursor, limit=1, archived=True)
    assert w.find(limit=1,after=cursor)["items"]
    w.new()
    w.c.reject("work_find", "invalid_cursor", after=cursor, limit=1)
    return a


def execution(w, i):
    x = w.change
    x(i,"complete",error="review_required")
    x(i,"start")
    x(i,"return_to_plan",reason="schedule")
    x(i,"start")
    report = dict(result="r1",verification="tests",materials=[dict(type="url",url="https://example.org")])
    r = x(i,"report",report=report)
    rid = r["result"]["reportId"]
    unchanged = x(i,"update","plan",patch=dict(priority="critical"))
    assert not unchanged["changed"] and unchanged["version"] == r["version"]
    changed = x(i,"update","plan",patch=dict(priority="low"))
    assert changed["basisVersion"] == r["basisVersion"] and changed["result"]["reportCurrent"]
    existing = dict(type="existing",reportId=rid)
    x(i,"submit",report=existing)
    x(i,"accept",reportId="wrong",error="invalid_report")
    x(i,"withdraw_review",reason="check")
    x(i,"submit",report=existing)
    x(i,"rework",reportId=rid,feedback="fix this")
    x(i,"submit",report=existing,error="invalid_report")
    assert w.get(i,"report",reportId=rid)["review"]["feedback"] == "fix this"
    r2 = x(i,"submit",report=dict(type="new",**report))["result"]["reportId"]
    stale = x(i,"update","plan",patch=dict(acceptanceCriteria=["changed"]))
    assert stale["status"] == "in_progress" and not stale["result"]["reportCurrent"]
    assert w.get(i)["primaryAttention"]=="report_outdated"
    x(i,"submit",report=dict(type="existing",reportId=r2),error="invalid_report")
    r3 = x(i,"submit",report=dict(type="new",**report))["result"]["reportId"]
    question = x(i,"create","blocker",blocker=dict(type="input_required",question="ready?"))["blockerId"]
    x(i,"answer","blocker",blockerId=question,resolve=True,body="yes")
    assert x(i,"start")["status"]=="review"
    old = x(i,"accept",reportId=r3)["cycleId"]
    assert w.get(i,"current_report")["review"]["type"]=="accept"
    x(i,"start",error="reason_required")
    assert x(i,"start",reason="more")["cycleId"] != old
    assert w.c.call("work_get",items=[dict(item=i,read=dict(type="current_report"))])["items"][0]["error"]=="resource_unavailable"
    x(i,"submit",report=dict(type="existing",reportId=r3),error="invalid_report")
    assert [e["reportId"] for e in w.get(i,"reports",cycleId=old)] == [r3,r2,rid]
    assert w.get(i,"report",reportId=r3)["current"] is False
    v = w.get(i)["version"]
    for n in range(24):
        assert x(i,"comment","activity",body=str(n))["version"]==v
    x(i,"progress","activity",summary="old",expectedVersion=v-1,error="version_conflict")
    assert x(i,"progress","activity",summary="ok",expectedVersion=v)["version"]==v+1
    history=w.pages(i,"activity")
    assert [e["seq"] for e in history]==list(range(len(history),0,-1))
    assert len(history)>40 and len({e["id"] for e in history})==len(history)
    assert w.pages(i,"activity",cycleId=old)==[e for e in history if e["cycleId"]==old]
    return [e["event"] for e in history]


def graph(w):
    x = w.change
    p, q = w.new("Parent"), w.new("Other")
    a, b = w.new(parent=p), w.new(parent=p)
    x(p,"complete",error="unfinished_children")
    x(p,"cancel",reason="skip",error="unfinished_children")
    x(p,"submit",report=dict(type="new",result="x",verification="y"),error="unfinished_children")
    w.dep(a,q)
    initial = w.get(q)
    w.dep(q,p,error="work_cycle")
    assert w.get(q)==initial and not w.get(q,"dependencies")
    def order(parent):
        return dict(parent=parent,version=w.find(parent=parent,sort="manual")["orderVersion"])
    def siblings(parent):
        return [r["item"] for r in w.find(parent=parent,sort="manual")["items"]]
    current = [order(p)]
    x(b,"move","plan",parent=p,placement=dict(type="first"),expectedOrders=current)
    assert siblings(p)==[b,a]
    x(b,"move","plan",parent=q,placement=dict(type="last"),expectedOrders=current+[order(q)],error="order_conflict")
    assert siblings(p)==[b,a] and not siblings(q)
    x(a,"move","plan",parent=q,placement=dict(type="last"),expectedOrders=[order(p),order(q)],error="work_cycle")
    assert w.get(q)==initial
    x(b,"move","plan",parent=q,placement=dict(type="last"),expectedOrders=[order(p),order(q)])
    assert siblings(p)==[a] and siblings(q)==[b]
    assert w.get(q,"dependents")[0]["item"]==a and w.get(a,"dependencies")[0]["item"]==q
    assert w.get(a)["openBlockers"] == 1 and "work_blocker" not in w.get(a)["nextStep"]
    manual=x(a,"create","blocker",blocker=dict(type="external",reason="test",resolutionCondition="ok"))["blockerId"]
    hint=w.get(a)["nextStep"]
    assert w.get(a)["openBlockers"] == 2 and "work_blocker" in hint and "start" in hint
    x(a,"resolve","blocker",blockerId=manual,resolution="ok")
    bid = next(b["blockerId"] for b in w.get(a,"blockers") if b["type"]=="dependency")
    x(a,"resolve","blocker",blockerId=bid,resolution="x",error="automatic_blocker")
    x(a,"start",error="open_blockers")
    x(b,"complete")
    x(q,"cancel",reason="later")
    assert w.get(a)["primaryAttention"]=="dependency_cancelled"
    x(q,"start",reason="again")
    x(q,"complete")
    assert w.get(a)["primaryAttention"]=="blockers_cleared" and w.get(a)["status"]=="blocked"
    x(q,"start",reason="repeat")
    assert w.get(a,"blockers")[0]["previousBlockerId"]==bid
    w.dep(a,q,"remove")
    x(a,"start")
    x(a,"complete")
    x(p,"complete")
    x(a,"start",reason="reopen",error="ancestor_closed")
    x(p,"archive","archive",error="archive_children_first")
    x(a,"archive","archive")
    x(p,"archive","archive")
    x(a,"restore","archive",error="ancestor_closed")
    x(a,"comment","activity",body="x",error="task_archived")
    assert w.find(query="Parent",archived=True)["items"][0]["item"]==p
    assert w.call("project_search",scope="work",lifecycle="archived",query="Parent")["items"][0]["item"]==p
    x(p,"restore","archive")
    x(a,"restore","archive")
    assert w.get(p,"children")[0]["item"]==a
    root,left,right,top = [w.new() for _ in range(4)]
    for node in (left,right):
        w.dep(node,root)
        w.dep(top,node)
    before=w.get(top)
    x(root,"complete")
    assert w.get(top)["basisVersion"]==before["basisVersion"]+1
    x(left,"start")
    closed=x(left,"complete")
    w.dep(left,root,"remove")
    assert not w.get(left,"dependencies") and closed["outcomeVersion"]==w.get(left)["outcomeVersion"]
    w.dep(left,root,error="task_closed")
    x(left,"update","plan",patch=dict(title="Check"),error="task_closed")
    return [p,a,q,b]


def questions(w):
    i=w.new()
    x=w.change
    x(i,"report",report=dict(result="r",verification="v"))
    x(i,"update","plan",patch=dict(description="new goal"))
    a,b=[x(i,"create","blocker",blocker=dict(type="input_required",question=s))["blockerId"] for s in ["A?","B?"]]
    e=x(i,"create","blocker",blocker=dict(type="external",reason="build",resolutionCondition="green"))["blockerId"]
    assert w.get(i)["openBlockers"]==3 and w.get(i)["primaryAttention"]=="input_required"
    assert w.get(i)["attention"]==[dict(type="input_required",count=2),dict(type="report_outdated")]
    x(i,"answer","blocker",blockerId=a,body="maybe")
    x(i,"answer","blocker",blockerId=a,body="yes",resolve=True)
    assert [r["body"] for r in w.get(i,"blocker_answers",blockerId=a)]==["yes","maybe"]
    assert w.get(i,"blocker",blockerId=a)["resolution"]["reason"]=="yes"
    x(i,"resolve","blocker",blockerId=b,resolution="ok")
    x(i,"resolve","blocker",blockerId=e,resolution="green")
    assert w.get(i)["status"]=="blocked" and w.get(i)["openBlockers"]==0
    x(i,"start")
    again=x(i,"create","blocker",blocker=dict(type="input_required",question="again?"),previousBlockerId=a)["blockerId"]
    x(i,"cancel",reason="stop")
    assert w.get(i,"blocker",blockerId=again)["resolution"]["type"]=="task_cancelled"


def references(w):
    i=w.new()
    w.call("knowledge_create",key="guide",title="Guide",clientMutationId="guide")
    refs=lambda: w.call("knowledge_read",records=[dict(key="guide",view="references")])["records"][0]["items"]
    x=w.change
    x(i,"comment","activity",body="bad",materials=[dict(type="url",url="file:///tmp/no")],error="invalid_url")
    materials=[dict(type="knowledge",key="guide"),dict(type="work",item=1)]
    x(i,"report",report=dict(result="yes",verification="ok",materials=materials))
    assert w.get(i,"current_report")["materials"][0]["key"]=="guide"
    assert w.get(i,"references")==[] and not refs()
    v=x(i,"complete")["version"]
    action={"type":"add","kind":"references","from":dict(type="work",item=i),"to":dict(type="knowledge",key="guide")}
    def link(mid):
        return w.call("project_relation_update",action=action,clientMutationId=mid)
    rid=link("link")["relationId"]
    assert link("link")["replayed"] and not link("again")["changed"]
    assert w.get(i)["version"]==v and w.get(i,"references")[0]["relationId"]==rid==refs()[0]["relationId"]
    w.call("project_relation_update",action=dict(type="remove",relationId=rid),clientMutationId="unlink")
    assert not w.get(i,"references") and not refs()
    assert link("relink")["relationId"]!=rid
    x(i,"archive","archive")
    w.c.reject("project_relation_update", "task_archived", action=action, clientMutationId="forbidden")
    x(i,"restore","archive")
    assert w.get(i)["knowledge"]==["guide"]
    return i



def batch_views(w):
    i = w.new("View test", requiresReview=True, expectedOutcome="x"*501)
    card = w.get(i)
    assert card["outcomeTruncated"] and len(card["expectedOutcome"])==500
    assert "labels" not in card and "parent" not in card and "epicOrderVersion" not in card
    assert len(w.get(i,"plan")["expectedOutcome"])==501
    assert "start" in card["nextStep"]
    w.change(i,"start")
    ids = [w.change(i,"report",report=dict(result=r,verification="checked"))["result"]["reportId"]
           for r in ["one","two"]]
    assert "submit" in w.get(i)["nextStep"].lower()
    w.change(i,"submit",report=dict(type="existing",reportId=ids[1]))
    assert "rework" in w.get(i)["nextStep"]
    def view(kind, **kw):
        return dict(item=i,read=dict(type=kind,**kw))
    entries = [dict(item=i),view("plan"),view("current_report"),view("report",reportId=ids[0]),
               view("report",reportId=ids[1]),view("report",reportId="unknown"),view("activity",limit=1),
               view("reports",limit=1),view("references"),dict(item=i+40)]
    rows = w.call("work_get",items=entries)["items"]
    assert len(rows)==10
    assert rows[0]["card"]["version"]==rows[1]["plan"]["version"]
    assert rows[2]["report"]==rows[4]["report"] and rows[2]["report"]["current"]
    assert rows[3]["report"]["result"]=="one" and not rows[3]["report"]["current"]
    assert rows[5]["error"]==rows[9]["error"]=="resource_unavailable"
    assert rows[6]["nextCursor"] and rows[7]["nextCursor"] and not rows[8]["references"]
    bad = [[dict(item=i),view("card")],[view("card",recentActivity=1),view("card",recentActivity=2)],
           [view("report",reportId=ids[1])]*2,[view("activity",limit=5),view("activity",limit=1)]]
    for batch in bad:
        assert w.c.call("work_get",items=batch)["error"]["code"]=="duplicate_work_read"
    for batch in [[], entries+[view("blockers")]]:
        assert w.c.call("work_get",items=batch)["error"]["code"]=="expected_1_to_10_requests"
    mixed=w.call("work_get",items=[view("card",recentActivity=0),view("plan")])["items"]
    assert mixed[0]["error"]=="invalid_activity_limit" and mixed[1]["plan"]["item"]==i
    q = w.change(i,"create","blocker",blocker=dict(type="input_required",question="ok?"))["blockerId"]
    assert "work_blocker" in w.get(i)["nextStep"]
    w.change(i,"answer","blocker",blockerId=q,body="ok",resolve=True)
    assert "start" in w.get(i)["nextStep"] and "work_blocker" not in w.get(i)["nextStep"]
    assert w.change(i,"start")["status"]=="review"
    w.change(i,"accept",reportId=ids[1])
    assert "nextStep" not in w.get(i)
    w.change(i,"archive","archive")
    assert "nextStep" not in w.get(i)


def matrix(w, api=None):
    report = dict(result="ok",verification="ok")
    allowed = {"planned":{"start","submit","complete","cancel","report"},
               "in_progress":{"submit","complete","cancel","report","return_to_plan"},
               "blocked":{"start","cancel"},"review":{"accept","rework","withdraw_review","cancel"},
               "done":{"start"},"cancelled":{"start"}}
    destinations = {"start":"in_progress", "submit":"review", "accept":"done", "complete":"done",
                    "withdraw_review":"in_progress", "rework":"in_progress", "return_to_plan":"planned",
                    "cancel":"cancelled"}
    rows = []
    for state, actions in allowed.items():
        for name in ["start","report","submit","accept","rework","complete","withdraw_review","return_to_plan","cancel"]:
            i = w.new()
            if state == "in_progress":
                w.change(i,"start")
            elif state == "blocked":
                b = w.change(i,"create","blocker",blocker=dict(type="input_required",question="ok?"))
                w.change(i,"answer","blocker",body="ok",blockerId=b["blockerId"],resolve=True)
            elif state == "review":
                w.change(i,"submit",report=dict(type="new",**report))
            elif state == "done":
                w.change(i,"complete")
            elif state == "cancelled":
                w.change(i,"cancel",reason="skip")
            card = w.get(i)
            assert card["status"] == state and "actions" not in card
            if api:
                web = api(f"/work/{i}")["card"]
                decisions = web.pop("actions")
                assert web == card and len(decisions) == 9
                reasons = [] if name in actions else ["invalid_transition"]
                if name in ("accept", "rework") and state != "review":
                    reasons.append("invalid_report")
                assert decisions[name] == dict(allowed=name in actions, reasons=reasons), (state, name, decisions)

            rid = (card["result"] or {}).get("reportId") or "none"
            args = {"start":dict(reason="resume"),"report":dict(report=report),
                    "submit":dict(report=dict(type="new",**report)), "accept":dict(reportId=rid),
                    "rework":dict(reportId=rid,feedback="fix"),"complete":dict()}.get(name,dict(reason="pause"))
            r = w.change(i,name,error=None if name in actions else "invalid_transition",**args)
            now = w.get(i)
            if name in actions:
                expected = destinations.get(name, state)
                assert r["status"] == now["status"] == expected, (state, name, expected, r, now)
                assert now["version"] == card["version"] + 1, (state, name, now)
            else:
                assert now == card, ("forbidden action changed card", state, name)
            rows.append((state,name,now["status"],now["basisVersion"],now["outcomeVersion"],r.get("error")))
    return rows


def response_budget(w, cmd, env):
    """Core counts rows. MCP additionally counts its items envelope."""
    items = [w.new(description="x" * 64000) for _ in range(8)]
    last = w.new(description="x")
    batch = [dict(item=i, read=dict(type="plan")) for i in [*items, last]]
    flags = ["work", "read", "--items", json.dumps(batch)]

    def size(data):
        return len(json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode())

    initial = w.call("work_get", items=batch)
    length = 1 + 524288 - size(initial)
    envelope = size(initial) - sum(map(size, initial["items"]))
    for extra in [0, 1, envelope, envelope + 1]:
        w.change(last, "update", "plan", patch=dict(description="x" * (length + extra)))
        if extra == 0:
            assert size(w.call("work_get", items=batch)) == 524288
        else:
            w.c.reject("work_get", "response_too_large", items=batch)
        if extra <= envelope:
            rows = cli(cmd, env, *flags)["items"]
            assert sum(map(size, rows)) == 524288 - envelope + extra
        else:
            cli(cmd, env, *flags, failure="response_too_large")
    assert len(w.get(last, "plan")["description"]) == length + envelope + 1
    print(cmd[1], "Work rows and MCP envelope each accepted 524288 bytes and rejected 524289")


def run(cmd,env):
    cli(cmd,env,"project", "init", "--name","Work")
    with Client(cmd,env) as c:
        w=Work(c)
        parent = next(view["properties"]["parent"] for view in schema_objects(c.schemas["work_plan"])
                      if {"version", "parent"} <= view["properties"].keys())
        assert "null" in parent["type"],parent
        settings(w,cmd,env)
        a=planning(w)
        history=execution(w,a)
        tasks=graph(w)
        questions(w)
        linked=references(w)
        batch_views(w)
        transitions=matrix(w)
        assert len(w.find(limit=100)["items"])>50
        first=w.call("work_get",items=[dict(item=a,read=dict(type="activity",limit=2))])["items"][0]
        mixed=w.call("work_get",items=[dict(item=a),dict(item=linked,read=dict(type="activity",limit=2,after=first["nextCursor"]))])["items"]
        assert "card" in mixed[0] and mixed[1]["error"]=="invalid_cursor"
        calendar(w)
        response_budget(w, cmd, env)
        counts=w.call("project_resume")["workSummary"]
    with Client(cmd,env) as c:
        w=Work(c)
        assert w.get(linked)["knowledge"]==["guide"]
        assert [e["event"] for e in w.pages(a,"activity")]==history
        assert w.call("project_resume")["workSummary"]==counts
    assert cli(cmd,env,"storage", "doctor")["ok"]
    print(cmd[1],"P3 W1–W6 R1 Work search, multi-view batches and guidance, 54 transitions, restart passed",counts)
    return history,tasks,transitions,counts


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--both",action="store_true")
    args=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="work-") as tmp:
        first=run([BIN,"--sqlite",Path(tmp)/"core.sqlite"],ENV)
    if args.both:
        with tempfile.TemporaryDirectory(prefix="work-") as tmp:
            with postgres(Path(tmp)) as (cmd,env,_):
                assert run(cmd,env)==first
                print("Matching transitions, versions, item numbers, history actions and counts")


if __name__=="__main__":
    main()
