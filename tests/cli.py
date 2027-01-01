"""End-to-end terminal acceptance. Run from any directory with TEST_4DT set."""
import argparse
import json
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile

from experiment import BIN, ENV, ROOT, Client, postgres, knowledge_ids, record


class Terminal:
    def __init__(self, root, env=ENV):
        self.root = root
        self.cwd = root / "My Application"
        self.cwd.mkdir()
        home = root / "home"
        home.mkdir()
        self.env = dict(env, HOME=str(home), USERPROFILE=str(home))

    def call(self, *args, status=0, data=None, env=None, machine=True):
        argv = [BIN, *map(str, args)]
        if machine:
            argv.append("--json")
        p = subprocess.run(argv, cwd=self.cwd, env=self.env if env is None else env,
                           input=data if isinstance(data, bytes) else (data or "").encode(),
                           capture_output=True, timeout=25)
        assert p.returncode == status, (args, p.returncode, p.stderr, p.stdout[:320])
        assert not (p.stdout if status else p.stderr), (args, p)
        raw = p.stderr if status else p.stdout
        if not machine:
            return raw
        value = json.loads(raw)
        if status:
            assert set(value) == {"error"}
            error = value["error"]
            assert re.fullmatch("[a-z][a-z0-9_]*", error["code"])
            assert error["kind"] and type(error["retryable"]) is bool
            return error
        return value

    def __call__(self, path, *args, **kw):
        return self.call(*path.split(), *args, **kw)

    def view(self, item, kind, **options):
        read = dict(item=item, read=dict(type=kind, **options))
        return self("work read", "--input", "-", data=json.dumps(dict(items=[read])))["items"][0]

    def change(self, path, item, *args, **kw):
        version = self("work get", item)["card"]["version"]
        return self("work " + path, item, "--expected-version", version, *args, **kw)


def discover(t, web):
    assert t("--version", machine=False).strip() == b"4dt 0.1.0"
    help_text = t("--help", machine=False)
    assert b"schema" in help_text and b"knowledge" in help_text
    catalog = t("schema")
    assert catalog["version"] == "0.1.0"
    paths = {cmd["path"] for cmd in catalog["commands"]}
    # An omitted public command cannot be detected by iterating only the returned schema.
    groups = {
        "project": "get,history,init,restore apply,restore preview,resume,trust,update",
        "storage": "backup,doctor,reindex,restore,status,verify",
        "knowledge": ("archive apply,archive list,archive preview,children,create,export,get,history,"
                      "import apply,import preview,link,list,outline,parents,read,references,restore,"
                      "revision,tree,unarchive,unlink,update"),
        "work": ("accept,archive,blocker answer,blocker ask,blocker external,blocker resolve,cancel,"
                 "comment,complete,create,dependency,epic-move,get,link,list,move,progress,read,report,"
                 "return-to-plan,rework,start,submit existing,submit new,unarchive,unlink,update,withdraw-review"),
    }
    expected = {"mcp", "search"} | {f"{group} {op}" for group, names in groups.items() for op in names.split(",")}
    if web:
        expected.add("web")
    assert paths == expected, ("CLI paths", "missing", expected - paths, "unexpected", paths - expected)
    assert len(paths) == len(catalog["commands"]), "duplicate CLI path"
    root = help_text.decode()
    assert bool(re.search(r"(?m)^ +web\s", root)) == web
    parents = {"": root}
    for path in sorted({path.rsplit(" ", 1)[0] for path in paths if " " in path} | set(groups)):
        parent, _, name = path.rpartition(" ")
        help_text = t(path, "--help", machine=False).decode()
        description = help_text.split("Usage:", 1)[0].strip()
        assert description and f"{name} {description}" in " ".join(parents[parent].split()), path
        assert "Commands:" in help_text and "--json" in help_text
        parents[path] = help_text
    for cmd in catalog["commands"]:
        path = cmd["path"]
        assert t("schema " + path)["commands"] == [cmd]
        help_text = t(path, "--help", machine=False).decode()
        for arg in cmd["arguments"]:
            if not arg["positional"]:
                assert arg["name"] in help_text, (path, arg)
            if "field" in arg:
                assert arg["field"] in cmd["input"]["properties"]
        t(path, "--unknown", status=2)
    assert not list(t.cwd.iterdir())
    print("Help + schema + invalid flags:", len(paths), "commands", flush=True)


def sqlite_paths(t):
    nested = t.cwd / "nested"
    (nested / "subdir").mkdir(parents=True)
    (t.cwd / "shortcut").symlink_to("nested/subdir", target_is_directory=True)
    name = "team #1 %20 ? проект.sqlite"
    alias = Path("shortcut/..") / name
    sibling = t("project init", "--sqlite", name, "--name", "Sibling")
    expected = t("project init", "--sqlite", alias, "--name", "Project")
    assert expected["projectId"] != sibling["projectId"]
    assert (t.cwd / alias).samefile(nested / name)
    for path in [alias, t.cwd / alias, Path("nested/subdir/..") / name]:
        assert t("project resume", "--sqlite", path)["project"] == expected
        env = dict(t.env, FOURDT_SQLITE=str(path))
        assert t("project resume", env=env)["project"] == expected
    t("work create", "--sqlite", alias, "--title", "Target")
    assert t("work list", "--sqlite", nested / name)["items"][0]["title"] == "Target"
    assert not t("work list", "--sqlite", name)["items"]
    assert t("project resume", "--sqlite", name)["project"] == sibling
    backup = t.root / "backup.4dt"
    t("storage backup", "--sqlite", alias, "--file", backup)
    t("storage restore", "--sqlite", alias.with_name("new.sqlite"), "--file", backup)
    assert not (t.cwd / "new.sqlite").exists()
    assert t("project resume", "--sqlite", nested / "new.sqlite")["project"] == expected
    (t.cwd / "dangling").symlink_to("absent")
    before = set(t.cwd.rglob("*"))
    t("work create", "--sqlite", Path("missing/..") / name, "--title", "Bad", status=1)
    for bad in ["missing/../new.sqlite", "dangling", "absent/", "absent/."]:
        t("project init", "--sqlite", bad, "--name", "Bad", status=1)
    assert set(t.cwd.rglob("*")) == before
    assert not t("work list", "--sqlite", name)["items"]
    print("SQLite symlink traversal, explicit selection, creation and restore passed")


def selection(t):
    call = t.call
    base = t.cwd
    assert t("project get", status=1)["code"] == "project_not_found"
    assert b"project init" in t("project get", status=1, machine=False)
    assert t("project init", "--name", "", status=1)["code"] == "invalid_name"
    assert not (base / ".4dt").exists()
    first = t("project init", "--name", "First")
    assert first == t("project init", "--name", "First")
    assert t("project init", "--name", "Different", status=1)["code"] == "initialization_conflict"
    folder = base / ".4dt"
    assert (folder / ".gitignore").read_text() == "*\n"  # config, database and every sidecar
    db = folder / "project.sqlite"
    other = t.root / "other file.db"
    call("--sqlite", other, "project", "init", "--name", "Other")
    nested = base / "child"
    nested.mkdir()
    t.cwd = nested
    assert t("project resume")["project"]["projectId"] == first["projectId"]
    assert t("project init", "--name", "Child")["projectId"] != first["projectId"]
    assert call("--sqlite", db, "project", "get")["name"] == "First"
    assert t("project get", env=dict(t.env, FOURDT_SQLITE=str(other)))["name"] == "Other"
    for bad in [dict(FOURDT_SQLITE=""), dict(FOURDT_POSTGRES="0"), dict(FOURDT_POSTGRES="1"),
                dict(FOURDT_SQLITE=str(other), FOURDT_POSTGRES="1")]:
        env = dict(t.env, **bad)
        assert t("work create", "--title", "Bad", env=env, status=1)["code"] == "invalid_database", bad.keys()
        assert call("--sqlite", db, "project", "get", env=env)["name"] == "First"
    secret = "do-not-leak-password"
    env = dict(t.env, FOURDT_POSTGRES_URL="postgres://me:"+secret+"@nohost/db")
    assert t("project get", env=env)["name"] == "Child"
    denied = t("project get", "--postgres", env=env, status=1)
    assert denied["code"] == "invalid_database" and secret not in str(denied)
    missing = t.root / "missing"
    assert t("project get", "--sqlite", missing, status=1)["code"] == "database_unavailable"
    assert not missing.exists()
    for flags in [("--sqlite", db), ("--sqlite="+str(db),), ("--postgres",)]:
        call(*flags, "work", "create", "--sqlite", other, "--title", "Bad", status=2)
    config = nested / ".4dt/config.toml"
    original = config.read_text()
    for raw in ["", "postgres = false", 'sqlite = ""', original*2, original+"postgres = true", "run = 1"]:
        config.write_text(raw)
        assert t("work create", "--title", "Bad", status=1)["code"] == "invalid_config"
    config.write_text('sqlite = "../../.4dt/project.sqlite"\n')
    assert t("work create", "--title", "Bad", status=1)["code"] == "untrusted_project"
    assert t("project trust", "--sqlite", other, status=1)["code"] == "untrusted_project"
    config.write_text(original)
    own = config.parent / "project.sqlite"
    own.rename(own.with_suffix(".original"))
    own.symlink_to(other)
    assert t("work create", "--title", "Bad", status=1)["code"] == "untrusted_project"
    own.unlink()
    shutil.copyfile(other, own)
    assert t("work create", "--title", "Bad", status=1)["code"] == "untrusted_project"
    clone = t.root / "clone"
    shutil.copytree(nested, clone)
    t.cwd = clone
    shutil.copytree(t.root / "home/.fourdt-trust", clone / ".fourdt-trust")
    assert t("project get", status=1)["code"] == "untrusted_project"
    t("project trust", "--sqlite", clone / ".4dt/project.sqlite")
    assert t("project get")["name"] == "Other"
    local = clone / ".4dt"
    (local / "config.toml").rename(local / "linked")
    (local / "config.toml").symlink_to("linked")
    assert t("work create", "--title", "Bad", status=1)["code"] == "invalid_config"
    for path in [db, other, own, local / "project.sqlite"]:
        assert not t("work list", "--sqlite", path)["items"]
    print("Selection, nested init, invalid sources, trust, symlinks and secret handling passed", flush=True)


def examples(t):
    def execute(commands):
        replies = []
        for app, *args in commands:
            data = None
            if app == "printf":
                assert args[1:3] == ["|", "4dt"], args
                data = subprocess.check_output(["printf", "--", args[0]], cwd=t.cwd, env=t.env)
                app, *args = args[2:]
            assert app == "4dt", app
            result = t.call(*args, machine=False, data=data)
            if "--json" in args:
                replies.append(json.loads(result))
            else:
                assert result.strip() and b"\x1b" not in result
        return replies

    # Exercise each distinct example once. The walkthrough uses the CLI guide's own project.
    guide = ROOT / "docs/CLI.md"
    groups = {}
    for path in [guide, ROOT / "README.md", *(ROOT / "docs/i18n").glob("README.*.md")]:
        text = path.read_text(encoding="utf-8")
        match = re.search(r"<!-- cli-start -->\s*```sh\s*\n(.*?)\n```", text, re.S)
        assert match, ("missing runnable CLI example", path)
        commands = tuple(tuple(shlex.split(line)) for line in match[1].splitlines() if line.strip())
        groups.setdefault(commands, []).append(path.name)
    for index, (commands, sources) in enumerate(groups.items()):
        t.cwd = t.root / f"example-{index}"
        t.cwd.mkdir()
        resume, work = execute(commands)
        assert resume["project"]["name"] == "My Application" and not resume["work"], sources
        task, = work["items"]
        assert (task["item"], task["title"], task["status"]) == (1, "Review project architecture", "planned"), sources
        assert t("knowledge get overview", "--markdown", machine=False) == b"# Example\nFile contents\n", sources
        cmd = [BIN, "--sqlite", t.cwd / ".4dt/project.sqlite"]
        with Client(cmd, t.env) as client:
            assert record(client, "overview")["title"] == "Project Overview", sources
        if guide.name not in sources:
            continue
        blocks = re.findall(r"^```sh\s*\n(.*?)\n```", guide.read_text(encoding="utf-8"), re.M | re.S)
        walkthrough, = [block for block in blocks if "4dt work report " in block]
        outline, read, card, saved, batch = execute(shlex.split(line) for line in walkthrough.splitlines() if line.strip())
        assert [h["title"] for h in outline["headings"]] == ["Example"]
        row, = read["records"]
        assert row["key"] == "overview" and [part["content"] for part in row["sections"]] == ["# Example"]
        assert card["card"]["knowledge"] == ["overview"] and card["card"]["status"] == "planned"
        assert t("project get")["importantKnowledge"] == [dict(key="overview", position=0)]
        result, history = batch["items"]
        report = result["report"]
        assert report["reportId"] == saved["result"]["reportId"] and report["current"]
        assert report["result"] == "Checked" and report["verification"] == "Tests passed"
        assert history["activity"][0]["event"] == "reported" and len(history["activity"]) == 5
        material, = report["materials"]
        ids = knowledge_ids(cmd, t.env)
        assert (material["key"], material["recordId"], material["version"], material["textVersion"]) == (
            "overview", ids["overview"], 1, 1), material
    print("Runnable quick starts and CLI walkthrough passed", flush=True)


def formats(t, body=None):
    # Insert the switches at every argument boundary, including ancestors.
    for op, tail in (("get", ["guide"]), ("revision", ["guide", "--version=1"])):
        args = ["knowledge", op, *tail]
        for pos in range(2, len(args) + 1):
            markdown = [*args[:pos], "--markdown", *args[pos:]]
            if body is not None:
                assert t.call(*markdown, machine=False) == body.encode()
            for idx in range(len(markdown) + 1):
                raw = t.call(*markdown[:idx], "--json", *markdown[idx:], status=2, machine=False)
                assert json.loads(raw)["error"]["code"] == "invalid_input"
        if body is not None:
            for pos in range(len(args) + 1):
                data = json.loads(t.call(*args[:pos], "--json", *args[pos:], machine=False))
                assert (data["body"]["content"] if op == "get" else data["record"]["body"]) == body
    print("JSON/Markdown conflicts and separate formats" if body is not None else
          "JSON/Markdown conflicts without a project", "passed", flush=True)


def card_limits(t, item):
    for count in (None, 0, 1, 10, 11):
        args = [] if count is None else ["--recent-activity", count]
        view = dict(type="card")
        if count is not None:
            view["recentActivity"] = count
        rows = [dict(item=item, read=view), dict(item=item, read=dict(type="plan"))]
        row, plan = t("work read", "--items", json.dumps(rows))["items"]
        assert plan["plan"]["item"] == item
        if count in (0, 11):
            error = t("work get", item, *args, status=1)
            assert error["code"] == row["error"] == "invalid_activity_limit"
            assert error["kind"] == "invalid" and error["retryable"] is False
            assert error["hint"] == row["hint"] and {"1", "10"} <= set(re.findall(r"\d+", row["hint"]))
            text = t("work get", item, *args, status=1, machine=False).decode()
            assert error["code"] in text and error["hint"] in text
        else:
            assert t("work get", item, *args) == row
            if count is None:
                assert "activity" not in row
            else:
                assert len(row["activity"]) == count
    print("Single and batch cards, recentActivity omitted/0/1/10/11 passed", flush=True)


def page_limits(t, item, question):
    inputs = {c["path"]: c["input"]["properties"] for c in t("schema")["commands"] if c["input"]}

    def bounds(properties, maximum):
        limit = properties["limit"]
        assert limit["type"] == "integer"
        assert (limit.get("minimum"), limit.get("maximum"), limit.get("default")) == (1, maximum, 20), limit
        for n in (None, 0, 1, maximum, maximum + 1):
            yield n, n is None or limit["minimum"] <= n <= limit["maximum"]

    commands = {"work list": [], "search": ["Pagecheck"], "knowledge list": [],
                "knowledge archive list": [], "knowledge history": ["guide"],
                "knowledge parents": ["guide"], "knowledge children": ["guide"],
                "knowledge references": ["guide"]}
    assert {path for path, props in inputs.items() if "limit" in props} == commands.keys()
    # More than one default page, in each independent search scope.
    for i in range(21):
        title = f"Pagecheck {i}"
        t("work create", "--title", title)
        t("knowledge create", f"page-{i}", "--title", title)
    for path, args in commands.items():
        for n, valid in bounds(inputs[path], 100 if path == "work list" else 50):
            flags = [] if n is None else ["--limit", n]
            result = t(path, *args, *flags, status=0 if valid else 1)
            if not valid:
                assert result["code"] == "invalid_limit", (path, n, result)
            elif path == "search":
                for scope in ("knowledge", "work"):
                    assert len(result[scope]["items"]) == min(n or 20, 21)
                    assert t(path, *args, "--scope", scope, *flags) == result[scope]
            elif path in ("work list", "knowledge list") and n in (None, 1):
                assert len(result["items" if path == "work list" else "records"]) == (n or 20)

    reads = inputs["work read"]["items"]["items"]["properties"]["read"]["oneOf"]
    pages = [v["properties"] for v in reads if "limit" in v["properties"]]
    assert len(pages) == 8
    for props in pages:
        kind = props["type"]["const"]
        for n, valid in bounds(props, 100):
            view = dict(type=kind)
            if kind == "blocker_answers":
                view["blockerId"] = question
            if n is not None:
                view["limit"] = n
            rows = [dict(item=item, read=view), dict(item=item)]
            row, card = t("work read", "--items", json.dumps(rows))["items"]
            assert card["card"]["item"] == item
            assert (kind in row if valid else row["error"] == "invalid_limit"), (kind, n, row)

    record = inputs["knowledge read"]["records"]["items"]["properties"]
    for view in ("parents", "children", "references"):
        for n, valid in bounds(record, 50):
            request = dict(key="guide", view=view)
            if n is not None:
                request["limit"] = n
            rows = [request, dict(key="second")]
            row, note = t("knowledge read", "--records", json.dumps(rows))["records"]
            assert note["title"] == "Review"
            assert ("items" in row if valid else row["error"] == "invalid_limit"), (view, n, row)
    print("Schema and runtime limits: 8 commands, 8 Work and 3 Knowledge batch views passed", flush=True)


def invalid(t):
    before = t("work list")
    for raw in [b"", b"\xff", b"[]", b'{"title":"x","title":"y"}',
                b'{"title":"x","extra":true}', b'{"title":"x","labels":[{"a":1,"a":2}]}']:
        t("work create", "--input", "-", data=raw, status=2)
    t("work create", "--title", "A", "--title", "B", status=2)
    t("work create", "--input", "no-such-file", status=1)
    t("work get", "not-a-number", status=2)
    t("search text", "--after", "cursor", status=2)
    t("search text", "--scope", "work", "--work-after", "cursor", status=2)
    t("work create", "--title", "X", "--file", "-", "--input", "-", status=2)
    # No stdin is available to implicit prompts. Explicit EOF cannot become an empty JSON object.
    closed = subprocess.run([BIN, "work", "create", "--input", "-", "--json"],
                            stdin=subprocess.DEVNULL, capture_output=True, env=t.env, cwd=t.cwd, timeout=10)
    assert closed.returncode == 2 and not closed.stdout and json.loads(closed.stderr)["error"]["code"] == "invalid_input"

    t("work create", "--title", "A", "--input", "-", data='{"title":"A"}', status=2)
    t("work create", "--file", "-", "--input", "-", status=2)
    t("work create", "--title", "X", "--file", "-", data=b"\xff", status=2)
    t("work create", "--title", "X", "--json", status=2)
    t("work start 1", status=2)
    t("work progress 1", "--summary", "bad", status=2)
    t("work comment 1", "--expected-version", 1, "--body", "bad", status=2)
    t("work submit existing 1", "--expected-version", 1, "--result", "bad", status=2)
    t("knowledge get x", "--markdown", status=2)
    t("knowledge import apply", "--plan-hash", "x", "--file", "-", "--resolutions", "-", status=2)
    t("mcp", status=2)
    t("project-update", status=2)
    assert t("work list") == before


def cycle(t, pg):
    name = "Postgres" if pg else "SQLite"
    if pg:
        t("project init", "--postgres", "--name", name)
        folder = t.cwd / ".4dt"
        folder.mkdir()
        (folder / "config.toml").write_text("postgres = true\n")
        assert t("project get", status=1)["code"] == "untrusted_project"
        t("project trust", "--postgres")
        changed = t.env["FOURDT_POSTGRES_URL"].replace("/core_test?", "/other?")
        assert t("project get", env=dict(t.env, FOURDT_POSTGRES_URL=changed), status=1)["code"] == "untrusted_project"
        assert t("project get", env=dict(t.env, FOURDT_POSTGRES="1"))["name"] == name
    else:
        t("project init", "--name", name)
    t.cwd /= "sub directory"
    t.cwd.mkdir()
    assert t("project resume")["project"]["name"] == name
    status = t("storage status")
    assert status["backend"] == ("postgres" if pg else "sqlite")
    assert status["snapshotFormat"] == "fourdt.project/8" and status["project"]["name"] == name
    invalid(t)
    t("project update", "--expected-version", 1, "--language", "en", "--name", "Docs",
      "--brief", "Start", "--file", "-", "--require-review-by-default", "true", data="Read the guide\n")
    body = "# Guide\nПривет 🌿\n## Checks\nReview everything.\n\n"
    (t.cwd / "my guide.md").write_bytes(body.encode())
    note = t("knowledge create guide", "--title", "Review", "--file", "my guide.md")
    assert note["version"] == 1 and note["mutationId"]
    formats(t, body)
    read = dict(records=[dict(key="guide", body=dict(expectedVersion=1, sections=["Checks"])), dict(key="absent")])
    good, bad = t("knowledge read", "--input", "-", data=json.dumps(read))["records"]
    assert "Review" in good["sections"][0]["content"] and bad["error"] == "resource_unavailable"
    assert t("knowledge outline guide")["headings"]
    assert t("search Review", "--scope", "knowledge")["items"]
    pins = dict(importantKnowledge=[dict(key="guide", position=0)])
    assert t("project update", "--expected-version", 2, "--input", "-", data=json.dumps(pins))["version"] == 3
    simple = t("work create", "--title", "Review prerequisite", "--requires-review", "false")["item"]
    i = t("work create", "--title", "Review guide")["item"]
    change = t.change
    assert t("work get", i)["card"]["requiresReview"]
    before = t.view(i, "activity")
    assert change("complete", i, status=1)["code"] == "review_required"
    assert t.view(i, "activity") == before
    ref = t("work link", i, "--key", "guide")["relationId"]
    assert t.view(i, "references")["references"][0]["relationId"] == ref
    assert t("knowledge references guide")["items"][0]["item"] == i
    change("start", i, "--mutation-id", "start-guide")
    change("dependency", i, "--operation", "add", "--depends-on", simple)
    assert t("work get", i)["card"]["openBlockers"] == 1
    assert change("complete", simple)["status"] == "done"
    blocked = t("work get", i)["card"]
    assert blocked["status"] == "blocked" and not blocked["openBlockers"]
    change("start", i)
    progress = change("progress", i, "--summary", "Checked")
    assert t("work comment", i, "--file", "-", data="Evidence")["version"] == progress["version"]
    question = change("blocker ask", i, "--question", "Proceed?")["blockerId"]
    change("blocker answer", i, "--blocker-id", question, "--body", "Yes", "--resolve", "true")
    assert t("work get", i)["card"]["status"] == "blocked"
    assert t.view(i, "blocker_answers", blockerId=question)["blocker_answers"]
    change("start", i)
    report = dict(result="Ready", verification="Checked", materials=[dict(type="knowledge", key="guide")])
    rid = change("report", i, "--input", "-", data=json.dumps(report))["result"]["reportId"]
    t("knowledge update guide", "--expected-version", 1, "--file", "-", data="Review latest\n")
    change("submit existing", i, "--report-id", rid)
    saved = t.view(i, "current_report")["report"]
    assert saved["materials"][0]["textVersion"] == 1
    assert t("knowledge revision guide", "--version", 1, "--markdown", machine=False) == body.encode()
    assert t("knowledge get guide", "--markdown", machine=False) == b"Review latest\n"
    change("withdraw-review", i, "--reason", "Check")
    change("submit existing", i, "--report-id", rid)
    change("rework", i, "--report-id", rid, "--feedback", "Again")
    new = change("submit new", i, "--result", "Fixed", "--verification", "OK")["result"]["reportId"]
    assert change("accept", i, "--report-id", new)["status"] == "done"
    assert t("project resume")["workSummary"]["done"] == 2
    assert t.view(i, "report", reportId=rid)["report"]["review"]["feedback"] == "Again"
    events = t.view(i, "activity", limit=1)
    assert t.view(i, "activity", limit=1, after=events["nextCursor"])["activity"]
    assert t("work get", i)["card"]["status"] == "done"
    t("knowledge create second", "--title", "Review")
    results = t("search Review", "--limit", 1)
    more = t("search Review", "--limit", 1, "--knowledge-after", results["knowledge"]["nextCursor"],
             "--work-after", results["work"]["nextCursor"])
    for scope in ("work", "knowledge"):
        assert more[scope]["items"] != results[scope]["items"]
        assert t("search Review", "--scope", scope, "--limit", 1, "--after", results[scope]["nextCursor"]) == more[scope]
    print(name, "CLI only: context, evidence, review and independent pages passed", flush=True)
    card_limits(t, i)
    return i, question


def conflict(t, command, code, target, version):
    mutation = "stale-" + target
    args = (*command, "--mutation-id", mutation)
    assert t(*args, status=1) == dict(code=code, kind="conflict", retryable=False,
                                     versionTarget=target, currentVersion=version, mutationId=mutation)
    message = t(*args, status=1, machine=False).decode()
    for part in (code, f"{target}, current version {version}.", "new mutation ID", mutation):
        assert part in message, message


def knowledge_key_order(t):
    # Document keys that look like Work fields must keep their native map order.
    keys = ["alpha", "card", "delta", "item", "zulu"]
    t("project init", "--name", "Source")
    for key in keys:
        parent = [] if key == "alpha" else ["--parent-keys", '["alpha"]']
        t("knowledge create", key, "--title", key, *parent)

    preview = ("knowledge archive preview", "alpha", "--expected-version", 1)
    assert t(*preview)["preview"]["records"] == dict.fromkeys(keys, 1)
    archive = t(*preview, machine=False).decode()

    bundle = t.root / "export.json"
    t("knowledge export", "--file", bundle)
    target = ("--sqlite", t.root / "target.sqlite")
    t.call(*target, "project", "init", "--name", "Target")
    plan = t.call(*target, "knowledge", "import", "preview", "--file", bundle)
    apply = (*target, "knowledge", "import", "apply", "--file", bundle,
             "--plan-hash", plan["planHash"], "--mutation-id", "import-keys")
    imported = t.call(*apply, machine=False).decode()
    replay = t.call(*apply)
    assert replay["replayed"] and replay["keys"] == {k: k for k in keys}

    def block(text, name):
        lines = [line.split() for line in text.splitlines()]
        start = lines.index([name]) + 1
        return lines[start:start + len(keys)]

    actual = block(archive, "records"), block(imported, "keys")
    assert actual == ([[k, "1"] for k in keys], [[k, k] for k in keys]), actual
    print("Archive records and import keys retain document order", flush=True)


def card_text(t, item):
    title = "Résumé work_execute start\t🌿"
    event = "Keep work_execute start\x1b"
    t.change("update", item, "--title", title)
    t("work comment", item, "--body", event)
    plain = t("work get", item)
    card = plain["card"]
    assert card["item"] != card["version"] and card["title"] == title
    assert card["actions"] and "4dt work start" in card["nextStep"] and "activity" not in plain

    def check(text):
        lines = [line.strip() for line in text.splitlines()]
        start = lines.index("card") + 1
        for offset, key in enumerate(("item", "title", "status", "version")):
            assert lines[start + offset].split(maxsplit=1) == [key, str(card[key]).replace("\t", r"\t")]
        assert lines.index("actions") >= start + 4
        assert set(card).issubset(text.split()) and set(card["actions"]).issubset(lines)
        assert "invalid_transition" in text and "reasons" in lines
        if "activity" in lines:
            assert lines.index("activity") > lines.index("actions")
        assert card["nextStep"] in text and "\x1b" not in text

    text = t("work get", item, machine=False).decode()
    check(text)
    assert "activity" not in text.split()
    recent = t("work get", item, "--recent-activity", 1)
    text = t("work get", item, "--recent-activity", 1, machine=False).decode()
    check(text)
    escaped = event.replace("\x1b", r"\u{1b}")
    assert recent["card"] == card and len(recent["activity"]) == 1 and escaped in text
    rows = [dict(item=item, read=dict(type="card", recentActivity=1)),
            dict(item=item, read=dict(type="plan")), dict(item=99999)]
    args = ("work read", "--items", json.dumps(rows))
    good, plan, bad = t(*args)["items"]
    assert good == recent and plan == t.view(item, "plan") and bad["error"] == "resource_unavailable"
    text = t(*args, machine=False).decode()
    check(text)
    labels = text.split()
    assert escaped in text and labels.index("card") < labels.index("plan") < labels.index(bad["error"])
    print("Card fields, recent events, mixed batch and escaping passed", flush=True)


def ordering(t, i):
    old = t("work get", i)["card"]
    assert t.change("start", i, status=1)["code"] == "reason_required"
    assert t.change("start", i, "--reason", "Reopen")["cycleId"] != old["cycleId"]
    t.change("return-to-plan", i, "--reason", "Adjust")
    bid = t.change("blocker external", i, "--reason", "Wait", "--resolution-condition", "Done")["blockerId"]
    t.change("blocker resolve", i, "--blocker-id", bid, "--resolution", "Done")
    t.change("start", i)
    t.change("cancel", i, "--reason", "Stop")
    t.change("archive", i)
    assert t("work list", "--archived", "true")["items"][0]["item"] == i
    t.change("unarchive", i)
    assert t.view(i, "activity", cycleId=old["cycleId"])["activity"]
    t("work unlink", "--relation-id", t.view(i, "references")["references"][0]["relationId"])
    assert not t("knowledge references guide")["items"]
    a, b = [t("work create", "--title", title, "--is-epic", "true")["item"] for title in ["Epic A", "Epic B"]]
    epic = t("work get", a)["card"]["epicOrderVersion"]
    t.change("epic-move", a, "--planned-start-date", "2026-02-10", "--placement", '{"type":"first"}',
             "--expected-epic-order-version", epic)
    t.change("update", a, "--labels", '["release"]', "--priority", "high")
    assert t("work list", "--labels", '["release"]')["items"][0]["item"] == a
    x, y = [t("work create", "--title", title, "--parent", b)["item"] for title in ["One", "Two"]]
    page = t("work list", "--parent", b, "--sort", "manual")
    move = dict(parent=b, placement=dict(type="first"), expectedOrders=[dict(parent=b, version=page["orderVersion"])])
    t.change("move", y, "--input", "-", data=json.dumps(move))
    order = ("work list", "--parent", b, "--sort", "manual")
    current = t(*order)
    before = t.view(x, "activity")
    conflict(t, ("work move", x, "--expected-version", 1, "--parent", b,
                 "--placement", '{"type":"first"}', "--expected-orders", json.dumps(move["expectedOrders"])),
             "order_conflict", "order", current["orderVersion"])
    assert t(*order) == current and t.view(x, "activity") == before
    print("Stale sibling order rejected without changes", flush=True)
    card_text(t, x)
    assert t.view(b, "children")["children"]
    items = t("work read", "--items", '[{"item":1},{"item":99999}]')["items"]
    assert items[0]["card"]["item"] == 1 and items[1]["error"] == "resource_unavailable"


def history(t):
    huge = "線" * 75000 + "\n"
    t("knowledge create child", "--title", "Evidence", "--parent-keys", '["guide"]', "--file", "-", data=huge)
    assert t("knowledge get child", "--markdown", machine=False) == huge.encode()
    t("knowledge create empty", "--title", "Empty", "--file", "-", data="")
    assert t("knowledge get empty", "--markdown", machine=False) == b""
    patch = dict(bodyPatch=dict(operations=[dict(op="replace", old="latest", new="new")]))
    t("knowledge update guide", "--expected-version", 2, "--body", "changed",
      "--input", "-", data=json.dumps(patch), status=2)
    assert t("knowledge get guide")["version"] == 2
    t("knowledge update empty", "--expected-version", 1, "--body", "latest")
    t("knowledge update empty", "--expected-version", 2, "--input", "-", data=json.dumps(patch))
    assert t("knowledge get empty", "--markdown", machine=False) == b"new"

    offset, chunks = 0, []
    while offset is not None:
        part = dict(key="child", body=dict(expectedVersion=1, charOffset=offset))
        page = t("knowledge read", "--records", json.dumps([part]))["records"][0]["body"]
        chunks.append(page["content"])
        assert page["content"] and page.get("nextChar", len(huge)) > offset, offset
        offset = page.get("nextChar")
    assert len(chunks) == 3 and "".join(chunks) == huge
    t("knowledge link child", "--parent-key", "second", "--expected-version", 0)
    assert len(t("knowledge parents child")["items"]) == 2
    assert t("knowledge children guide")["items"][0]["key"] == "child"
    assert t("knowledge list", "--view", "catalog", "--limit", 1)["nextCursor"]

    nodes = t("knowledge tree")["records"]
    assert [n["parents"] for n in nodes if n["key"] == "child"] == [["guide", "second"]]
    token = t("knowledge archive preview guide", "--expected-version", 2)["preview"]["token"]
    stale = t("knowledge unlink child", "--parent-key", "second", "--expected-version", 2, status=1)
    assert stale["code"] == "version_conflict" and stale["versionTarget"] == "edge", stale
    t("knowledge unlink child", "--parent-key", "second", "--expected-version", 1)
    assert t("knowledge archive apply guide", "--expected-version", 2, "--token", token,
             "--confirm", "true", status=1)["code"] == "stale_plan"
    plan = t("knowledge archive preview guide", "--expected-version", 2)["preview"]
    args = ["--expected-version", 2, "--token", plan["token"]]
    before = t("knowledge history guide")
    for extra, code in [([], "cascade_confirmation_required"), (["--confirm", "false"], "archive_declined")]:
        assert t("knowledge archive apply guide", *args, *extra, status=1)["code"] == code
        assert t("knowledge history guide") == before
        assert t("project get")["version"] == 3 and not t("knowledge archive list")["total"]
    assert t("knowledge archive apply guide", *args, "--confirm", "true")["archivedCount"] == 2
    req = ["--expected-version", 4, "--source-version", 3]
    restore = t("project restore preview", *req)
    assert restore["archived"] == ["guide"]
    req.extend(["--token", restore["token"]])
    assert t("project restore apply", *req, status=1)["code"] == "archive_confirmation_required"
    assert t("project get")["version"] == 4 and t("knowledge archive list")["total"] == 2
    t("project restore apply", *req, "--return-archived")
    assert t("knowledge get guide", "--markdown", machine=False) == b"Review latest\n"
    t("knowledge unarchive child", "--expected-version", 2)
    t("knowledge restore guide", "--source-version", 1, "--expected-version", 4)
    bundle = t.root / "transfer.gz"
    t("knowledge export", "--file", bundle, "--root", "guide", "--gzip")
    dest = t.root / "transfer.db"
    t("project init", "--sqlite", dest, "--name", "Import")
    preview = t("knowledge import preview", "--sqlite", dest, "--file", "-", data=bundle.read_bytes())
    args = ["--sqlite", dest, "--file", bundle, "--plan-hash", preview["planHash"], "--mutation-id", "import"]
    assert t("knowledge import apply", *args)["created"] == 1
    assert t("knowledge import apply", *args)["replayed"]
    assert t("knowledge get guide", "--sqlite", dest)["version"] == 1
    full = t.root / "backup.4dt"
    t("storage backup", "--file", full)
    assert t("storage verify", "--file", full, env=dict(t.env, FOURDT_SQLITE=""))["ok"]
    t("storage restore", "--file", full, status=2)
    restored = t.root / "recovered.sqlite"
    t("storage restore", "--sqlite", restored, "--file", full)
    denied = t("storage restore", "--sqlite", restored, "--file", full, status=1)
    assert denied["code"] == "restore_requires_empty_database"
    for cmd in ["project history", "knowledge history guide", "storage doctor"]:
        assert t(cmd, "--sqlite", restored) == t(cmd)
    print("Cycles, orders, graph, previews, historical bindings, transfer and full recovery passed", flush=True)


def parity(t, cmd):
    args = ("--title", "Shared command", "--mutation-id", "shared-create")
    created = t("work create", *args)
    item = created["item"]
    with Client(cmd, t.env) as c:
        assert c.call("work_create", title="Shared command", clientMutationId="shared-create")["replayed"]
        assert c.call("work_create", title="Other", clientMutationId="shared-create")["error"]["code"] == "idempotency_conflict"
        assert t.view(item, "activity")["activity"][0]["seq"] == 1
        assert len(t("work list", "--query", "Shared command")["items"]) == 1
        state = t("project get")
        for patch, reason, code in [(dict(name="Bad", brief="Bad"), "Test", "invalid_input"),
                                    (dict(brief="Bad"), "", "invalid_reason")]:
            c.reject("project_update", code, patch=patch, reason=reason,
                     expectedVersion=state["version"], clientMutationId="unauthorized")
        assert t("project get") == state
        assert c.call("work_activity", item=item, clientMutationId="hello",
                      action=dict(type="comment", body="Hello"))["version"] == 1
        assert t("work comment", item, "--body", "Hello", "--mutation-id", "hello")["replayed"]
        assert len(t.view(item, "activity")["activity"]) == 2
    def launch(title):
        p = subprocess.run([*cmd, "work", "update", str(item), "--expected-version", "1",
                            "--title", title, "--json"], cwd=t.cwd, env=t.env, capture_output=True, timeout=25)
        assert p.returncode in (0, 1) and not (p.stdout if p.returncode else p.stderr)
        return json.loads(p.stdout or p.stderr)
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(launch, ["Client A", "Client B"]))
    assert [r["error"]["code"] for r in results if "error" in r] == ["version_conflict"], results
    winner = "Client B" if "error" in results[0] else "Client A"
    card = t("work get", item)["card"]
    assert card["title"] == winner and card["version"] == 2, (winner, card)
    assert len(t.view(item, "activity")["activity"]) == 3
    before = t.view(item, "activity")
    conflict(t, ("work update", item, "--expected-version", 1, "--title", "Mine"),
             "version_conflict", "task", card["version"])
    fresh = t("work get", item)["card"]
    assert fresh == card and t.view(item, "activity") == before
    args = ("work update", item, "--expected-version", fresh["version"], "--title",
            fresh["title"] + " + Mine", "--mutation-id", "reconciled")
    saved = t(*args)
    after = t.view(item, "activity")
    assert saved["changed"] and not saved["replayed"] and len(after["activity"]) == 4
    assert t(*args) == dict(saved, replayed=True) and t.view(item, "activity") == after
    print("Stale task rejected, reconciled update and exact retry passed", flush=True)
    assert t("storage reindex")["reindexed"]
    assert t("storage doctor")["ok"]
    print("CLI/MCP both directions, replay, owner restrictions and two-client race passed", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    parser.add_argument("--web", action="store_true")
    options = parser.parse_args()
    for test in [lambda t: discover(t, options.web), formats, selection, sqlite_paths, examples, knowledge_key_order]:
        with tempfile.TemporaryDirectory() as tmp:
            test(Terminal(Path(tmp)))
    def run(t, cmd, pg):
        i, question = cycle(t, pg)
        ordering(t, i)
        history(t)
        parity(t, cmd)
        page_limits(t, i, question)
    with tempfile.TemporaryDirectory() as tmp:
        terminal = Terminal(Path(tmp))
        run(terminal, [BIN, "--sqlite", terminal.cwd / ".4dt/project.sqlite"], False)
    if options.both:
        with tempfile.TemporaryDirectory() as tmp:
            with postgres(Path(tmp)) as (cmd, env, _):
                run(Terminal(Path(tmp), env), cmd, True)


if __name__ == "__main__":
    main()
