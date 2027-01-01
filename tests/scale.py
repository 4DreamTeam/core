"""Opt-in, synthetic read/backup load. Never opens an existing installation."""
import argparse
import json
import math
from pathlib import Path
import sqlite3
import statistics
import subprocess
import tempfile
import time
import uuid

from experiment import BIN, ENV, Client, postgres, cli
from work import Work


def timed(cmd,env,*args):
    t=time.monotonic()
    res=subprocess.run([*cmd,"--json",*args],env=env,check=True,stdout=subprocess.PIPE,timeout=1800)
    print(cmd[1],args[0],round(time.monotonic()-t,2),"s",res.stdout.decode().strip(),flush=True)
    return json.loads(res.stdout)


def seed(cmd,n):
    # Use real MCP records as templates. Bulk SQL only models cardinality and
    # history, not the throughput or receipt volume of a million mutations.
    cli(cmd,ENV,"project", "init", "--name","Scale")
    with Client(cmd,ENV) as c:
        w=Work(c)
        w.new("Sample",description="Plan details. "*75)
        w.change(1,"comment","activity",body="Ready for review")
        w.call("knowledge_create",key="note-1",title="Source",body="# Guide\nRelease evidence",
               clientMutationId="source")
    with sqlite3.connect(cmd[-1]) as db:
        db.create_function('new_uuid', 0, lambda: str(uuid.uuid4()))
        db.executescript("""
        CREATE TEMP TABLE ids(n INTEGER PRIMARY KEY);
        CREATE TEMP TABLE seq(v INTEGER PRIMARY KEY);
        INSERT INTO seq VALUES(1),(2),(3),(4),(5),(6),(7),(8),(9),(10);
        """)
        db.executemany("INSERT INTO ids VALUES(?)",((i,) for i in range(1,n+1)))
        db.executescript("""
        CREATE TEMP TABLE template AS SELECT * FROM tasks WHERE item=1;
        CREATE TEMP TABLE log AS SELECT * FROM activity WHERE item=1;
        CREATE TEMP TABLE cycles AS SELECT n,new_uuid() AS cycle FROM ids;
        UPDATE cycles SET cycle=(SELECT cycle_id FROM log LIMIT 1) WHERE n=1;
        INSERT INTO tasks
          SELECT project_id,n,NULL,title,status,archived,n,epic_bucket,epic_position,priority,
              attention,last_activity,last_seq,updated_at,version,json_set(snapshot,'$.item',n,'$.cycleId',cycle),
              search_text,new_uuid(),assignee,updated_us FROM template CROSS JOIN cycles WHERE n>1;
        INSERT INTO work_terms SELECT project_id,n,term,weight FROM
          (SELECT * FROM work_terms WHERE item=1) CROSS JOIN ids WHERE n>1;
        CREATE TEMP TABLE first_cycle AS SELECT * FROM work_cycles;
        INSERT INTO work_cycles SELECT project_id,n,cycle,actor_id,opened_us,ended_us,reason,outcome
            FROM cycles CROSS JOIN first_cycle WHERE n>1;
        CREATE TEMP TABLE events AS SELECT n,v,cycle,new_uuid() AS eid FROM cycles CROSS JOIN seq;
        INSERT INTO activity SELECT project_id,n,v,cycle,
            json_set(event,'$.seq',v,'$.cycleId',cycle,'$.id',eid),eid,at_us,task_version,actor_id,report_hash
          FROM events JOIN log ON log.seq=min(v,2) WHERE n>1 OR v>2;
        UPDATE tasks SET last_seq=10;
        UPDATE work_orders SET version=(SELECT max(n)+1 FROM ids) WHERE group_id=0;
        UPDATE work_state SET next_item=(SELECT max(n)+1 FROM ids),generation=(SELECT max(n)*10 FROM ids);
        CREATE TEMP TABLE notes AS SELECT n,'note-'||n AS k FROM ids WHERE n<=(SELECT max(n)/10 FROM ids);
        CREATE TEMP TABLE note AS SELECT * FROM knowledge;
        CREATE TEMP TABLE revision AS SELECT * FROM knowledge_revisions;
        CREATE TEMP TABLE ev AS SELECT * FROM knowledge_events;
        CREATE TEMP TABLE terms AS SELECT * FROM knowledge_terms;
        UPDATE knowledge SET version=10;
        INSERT INTO knowledge SELECT project_id,k,title,body,summary,tags,outline,body_bytes,lines,created_ms,
            updated_ms,archived,10,new_uuid(),updated_us FROM note CROSS JOIN notes WHERE n>1;
        CREATE TEMP TABLE states AS SELECT n,k,v,new_uuid() AS eid,
            CASE WHEN v=1 THEN 'created' ELSE 'updated' END AS action_name
            FROM notes CROSS JOIN seq WHERE n>1 OR v>1;
        INSERT INTO knowledge_revisions SELECT project_id,k,v,
            json_set(snapshot,'$.key',k,'$.title',CASE WHEN v=10 THEN 'Source' ELSE 'Draft '||v END),
            action_name,v,eid,new_uuid(),at_us FROM revision CROSS JOIN states;
        INSERT INTO knowledge_events SELECT project_id,k,(n-1)*10+v,v,actor_id,at_ms,
            action_name,reason,details,eid,at_us FROM ev CROSS JOIN states;
        INSERT INTO knowledge_terms SELECT project_id,k,
            CASE WHEN term='1' THEN CAST(n AS TEXT) WHEN term='note-1' THEN k ELSE term END,weight
            FROM terms CROSS JOIN notes WHERE n>1;
        UPDATE projects SET generation=(SELECT max(n) FROM ids);
        ANALYZE;
        """)
        for table, size in (("tasks", n), ("activity", n*10), ("knowledge", n//10), ("knowledge_revisions", n)):
            assert db.execute(f"SELECT count(*) FROM {table}").fetchone() == (size,), table
    print("SQLite bytes",cmd[-1].stat().st_size,flush=True)


def measure(cmd,env,n,samples):
    with Client(cmd,env) as c:
        w=Work(c)
        def page():
            rows = w.find(limit=10)["items"]
            return (len(rows) == len({r["item"] for r in rows}) == 10
                    and all(1 <= r["item"] <= n and r["title"] == "Sample" for r in rows))
        calls=[
            ("resume",lambda:w.call("project_resume")["workSummary"]["planned"]==n),
            ("list",page),
            ("status_miss",lambda:not w.find(limit=10,statuses=["blocked"])["items"]),
            ("literal_miss",lambda:not w.find(limit=10,query="absent")["items"]),
            ("term_miss",lambda:not w.call("project_search",scope="work",query="absent",limit=10)["items"]),
            ("card",lambda:w.get(n)["title"]=="Sample"),
            ("activity",lambda:[r["seq"] for r in w.get(n,"activity",limit=10)] == list(range(10,0,-1))),
            ("catalog",lambda:w.call("knowledge_read",view="catalog",limit=10)["total"]==n//10),
        ]
        result={}
        for name,call in calls:
            assert call(),name
            values=[]
            for _ in range(samples):
                t=time.perf_counter_ns()
                assert call(),name
                values.append((time.perf_counter_ns()-t)/1e6)
            result[name]=[round(statistics.median(values),3),round(sorted(values)[math.ceil(.95*samples)-1],3)]
        print(cmd[1],n,"median/p95 ms",json.dumps(result),flush=True)


def run(root,n,both,samples):
    cmd=[BIN,"--sqlite",root/"scale.sqlite"]
    seed(cmd,n)
    measure(cmd,ENV,n,samples)
    file=root/"scale.4dt"
    state=timed(cmd,ENV,"storage", "backup","--file",file)
    assert state["activity"]==n*10 and state["knowledgeRevisions"]==n
    def restored(target, options):
        result = timed(target, options, "storage", "restore", "--file", file)
        for field in ("projectId", "tasks", "activity", "knowledgeRevisions", "nextItem"):
            assert result[field] == state[field], field
        assert result["tasks"] == n and result["nextItem"] == n+1
        with Client(target, options) as c:
            assert Work(c).get(n)["title"] == "Sample"
            key = f"note-{n//10}"
            row, = c.call("knowledge_read", records=[dict(key=key, body="full")])["records"]
            assert (row["key"], row["version"], row["body"]["content"]) == (key, 10, "# Guide\nRelease evidence")
    restored([BIN, "--sqlite", root/"restored.sqlite"], ENV)
    if both:
        with postgres(root) as (pg,env,analyze):
            restored(pg,env)
            analyze()
            measure(pg,env,n,samples)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--both",action="store_true")
    parser.add_argument("--tasks",type=int,choices=[500,1000,2000,4000,10000,100000],default=1000)
    parser.add_argument("--samples",type=int,default=21)
    opts=parser.parse_args()
    if opts.samples < 1:
        parser.error("Use a positive sample count")
    with tempfile.TemporaryDirectory(prefix="scale-") as tmp:
        run(Path(tmp),opts.tasks,opts.both,opts.samples)
