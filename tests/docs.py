"""Check the published examples against disposable local projects on Linux."""
import argparse
from contextlib import contextmanager
from http.client import HTTPConnection
import json
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.parse import urlsplit

from cli import Terminal
from experiment import BIN, Client, ROOT, postgres, knowledge_ids


DOCS = ROOT / "docs"


def text(path):
    return path.read_text(encoding="utf-8")


def page(name):
    return text(DOCS / (name + ".md"))


def sample(name, label, language="sh"):
    pattern = rf"<!-- {label} -->\s*```{language}\n(.*?)\n```"
    matches = re.findall(pattern, page(name), re.S)
    assert len(matches) == 1, (name, label)
    return matches[0]


@contextmanager
def project(pg):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        if pg:
            with postgres(root) as (cmd, env, _):
                yield Terminal(root, dict(env, FOURDT_POSTGRES="1")), cmd
        else:
            t = Terminal(root)
            yield t, [BIN, "--sqlite", t.cwd / ".4dt/project.sqlite"]


VARIABLE = re.compile(r"\$(?:([A-Za-z_]\w*)|\{([A-Za-z_]\w*)\})", re.ASCII)


def example_argv(line, variables):
    """Split one 4dt example, expanding only supplied outputs while quotes are known."""
    args, word = [], []
    quote = None
    i = 0
    while i < len(line):
        char = line[i]
        i += 1
        if char == quote:
            quote = None
        elif not quote and char in "'\"":
            quote = char
            word.append("")  # Preserve an empty quoted argument.
        elif not quote and char in " \t":
            if word:
                args.append("".join(word))
                word.clear()
        elif quote != "'" and char == "\\":
            assert i < len(line), "Incomplete escape in example"
            if quote and line[i] not in '"\\$`':
                word.append("\\")
            word.append(line[i])
            i += 1
        elif quote != "'" and char == "$":
            match = VARIABLE.match(line, i - 1)
            assert match, f"Unsupported expansion in example: {line[i-1:]}"
            name = match[1] or match[2]
            assert name in variables, f"Missing example output: {name}"
            word.append(variables[name])
            i = match.end()
        else:
            word.append(char)
    assert not quote, "Unclosed quote in example"
    if word:
        args.append("".join(word))
    return args


def commands(t, doc, label, **variables):
    """Run the marked 4dt commands directly, without a shell."""
    replies = []
    for line in sample(doc, label).splitlines():
        app, *args = example_argv(line, variables)
        assert app == "4dt"
        raw = t.call(*args, machine=False)
        replies.append(json.loads(raw) if "--json" in args else raw)
    return replies


def sessions(t, cmd):
    file = t.cwd / "AGENTS.md"
    initial = sample("AI-AGENTS", "agent-mcp", "markdown") + "\n"
    file.write_text(initial, encoding="utf-8")
    first, _, summary, doc, task, link, before = commands(t, "AI-AGENTS", "session-one")
    assert first["version"] == 1 and before["version"] == summary["project"]["version"] == 2
    assert before["userInstructions"] == "List the open checks."
    assert first["brief"] == "Verify the release checklist"
    assert summary["project"]["projectId"] == first["projectId"] and doc and task and link
    # Resolve the child process command once and keep the connection file unchanged.
    config = t.cwd / "connection.json"
    config.write_text(json.dumps([str(p) for p in cmd]), encoding="utf-8")
    existing = config.read_bytes()
    update, = commands(t, "AI-AGENTS", "session-update")
    assert update["changed"] and update["version"] == 3
    assert config.read_bytes() == existing and text(file) == initial

    with Client(json.loads(config.read_bytes()), t.env) as client:
        def call(tool, label):
            return client.call(tool, **json.loads(sample("AI-AGENTS", "session-" + label, "json")))
        second = call("project_resume", "resume")
        state = second["project"]
        assert all(state[k] == first[k] for k in ("projectId", "actorId", "brief", "name"))
        assert state["version"] == 3 and state["name"] == "Atlas"
        assert state["userInstructions"] == "Read the checklist. Ask before starting a task."
        pin, = state["importantKnowledge"]
        assert pin["key"] == "checklist" and pin["version"] == 1
        task, = second["work"]
        assert task["item"] == 1 and task["status"] == "planned", task
        card, refs = call("work_get", "task")["items"]
        assert card["card"]["title"] == "Check release" and card["card"]["version"] == 1
        assert card["card"]["knowledge"] == [refs["references"][0]["key"]] == ["checklist"]
        assert call("knowledge_read", "outline")["records"][0]["headings"][0]["title"] == "Checks"
        assert call("knowledge_read", "section")["records"][0]["sections"][0]["content"] == "# Checks"
    assert text(file) == initial and config.read_bytes() == existing
    print("CLI to new stdio session, same IDs, unchanged files, rules v2 -> v3, "
          "planned item 1 and linked checklist v1 passed", flush=True)


def walkthroughs(pg, web):
    print("PostgreSQL" if pg else "SQLite", flush=True)
    with project(pg) as (t, cmd):
        sessions(t, cmd)
    with project(pg) as (t, _):
        *_, past, plan = commands(t, "PROJECT", "project-history")
        assert past["knowledge"][0]["version"] == 1 and past["knowledge"][0]["currentVersion"] == 2
        assert not plan["archived"] and plan["target"]["name"] == "Atlas"
        _, now, body = commands(t, "PROJECT", "project-apply", token=plan["token"])
        assert now["revision"]["restoredFrom"] == 2 and now["project"]["version"] == 4
        assert now["knowledge"][0]["version"] == 2 and body == b"Run all tests"
    with project(pg) as (t, _):
        *_, summary, submitted, current = commands(t, "WORK", "direct-review")
        assert summary["workSummary"]["done"] == 1
        assert submitted["item"] == 2 and submitted["version"] == 3 and submitted["status"] == "review"
        report = current["items"][0]["report"]
        assert report["current"] and not report["review"]
        assert report["reportId"] == submitted["result"]["reportId"] and report["result"] == "Project opened"
        _, result = commands(t, "WORK", "direct-accept", report=report["reportId"])
        assert result["card"]["status"] == "done"
    with project(pg) as (t, cmd):
        *_, saved = commands(t, "WORK", "evidence")
        spec_id = knowledge_ids(cmd, t.env)["spec"]
        out = commands(t, "WORK", "evidence-check", report=saved["result"]["reportId"])
        assert out[1]["items"][0]["report"]["current"]
        assert out[4]["card"]["knowledge"] == ["spec"] and out[5]["items"][0]["item"] == 1
        report = out[7]["items"][0]["report"]
        assert report["review"]["type"] == "accept" and report["reportId"] == saved["result"]["reportId"]
        material, = report["materials"]
        assert material == dict(type="knowledge", key="spec", label="Invoice CSV", recordId=spec_id,
                                version=3, textVersion=3), material
        assert out[6] == b"id,total,currency,date" and out[8] == b"id,total,currency"
        assert t("knowledge get spec")["version"] == 4
        assert t("storage doctor")["ok"]
    with project(pg) as (t, _):
        *_, combined, phrase, typo, literal = commands(t, "SEARCH", "search")
        assert [r["key"] for r in combined["knowledge"]["items"]] == ["spec"]
        assert [r["item"] for r in combined["work"]["items"]] == [1]
        assert phrase["items"][0]["key"] == "spec"
        assert typo["items"][0]["approximate"] and literal["items"][0]["item"] == 1
    with project(pg) as (t, _):
        _, created, repeat, partial = commands(t, "ERRORS", "retries")
        assert created["item"] == 1 and not created["replayed"] and repeat == dict(created, replayed=True)
        assert [row["item"] for row in t("work list")["items"]] == [1]
        assert partial["items"][0]["error"] == "invalid_activity_limit"
        assert partial["items"][1]["plan"]["item"] == created["item"]
    with project(pg) as (t, cmd):
        t("project init", "--name", "Demo")
        frames = sample("MCP", "mcp-stdio", "jsonl").splitlines()
        assert [json.loads(line)["method"] for line in frames] == ["server/discover", "tools/list", "tools/call"]
        for line in frames:
            proc = subprocess.run([*cmd, "mcp"], input=line + "\n", env=t.env, text=True,
                                  capture_output=True, timeout=10, check=True)
            reply = json.loads(proc.stdout)
            assert reply["id"] == json.loads(line)["id"]
            result = reply["result"]
            assert result["resultType"] == "complete"
            if reply["id"] == 1:
                assert result["supportedVersions"] == ["2026-07-28"]
            elif reply["id"] == 2:
                assert len(result["tools"]) == 18
            else:
                assert result["structuredContent"] == t("project resume")
        with Client(cmd, t.env) as client:
            for operation, tool in [("create", "knowledge_create"), ("outline", "knowledge_read"),
                                    ("section", "knowledge_read"), ("update", "knowledge_update")]:
                args = json.loads(sample("KNOWLEDGE", "knowledge-" + operation, "json"))
                reply = client.call(tool, **args)
                if tool == "knowledge_read":
                    row, = reply["records"]
                    assert row["key"] == "guide" and row["version"] == 1, row
                    if operation == "outline":
                        assert [h["title"] for h in row["headings"]] == ["Plan", "Checks"], row
                    else:
                        assert [s["content"] for s in row["sections"]] == ["# Plan", "## Checks\nRun tests"], row
                else:
                    assert reply["key"] == "guide" and reply["version"] == (1 if operation == "create" else 2)
            assert t("knowledge get guide", "--markdown", machine=False) == b"# Plan\nBuild\n## Checks\nTest both databases"
            args, = re.findall(r"^```json\n(.*?)\n```", page("PROJECT"), re.S | re.M)
            assert client.call("project_update", **json.loads(args))["version"] == 2
            state = t("project get")
            assert state["brief"] == "Prepare release" and state["importantKnowledge"] == [dict(key="guide", position=0)]
            assert state["userInstructions"] == "Check evidence against the original report."
            # Extract only executable tool/JSON pairs, independently of headings.
            steps = re.findall(r"`(\w+)`\s*\|\s*`(\{[^`\n]*\})`", page("WORK"))
            replies = []
            for tool, raw in steps:
                if "REPORT_ID" in raw:
                    raw = raw.replace("REPORT_ID", replies[-1]["items"][0]["report"]["reportId"])
                reply = client.call(tool, **json.loads(raw))
                assert "error" not in reply, (tool, reply)
                replies.append(reply)
            created, started, resume, submitted, read, accepted = replies
            assert created["item"] == 1 and started["status"] == "in_progress"
            assert resume["project"]["name"] == "Demo" and resume["work"][0]["item"] == 1
            report = read["items"][0]["report"]
            assert submitted["status"] == "review" and report["reportId"] == submitted["result"]["reportId"]
            assert report["current"] and report["result"] == "Project opened"
            assert accepted["status"] == "done" and t("work get 1")["card"]["status"] == "done"
    if web:
        http_example(pg)
    print("Project restore, direct completion, review, live v4 vs cited v3, "
          "search, retries, row errors and MCP edits passed", flush=True)


def transfer():
    with project(False) as (t, _):
        *_, plan = commands(t, "KNOWLEDGE", "transfer")
        assert plan["creates"] == ["guide"] and not plan["conflicts"]
        imported, record, again = commands(t, "KNOWLEDGE", "transfer-apply", hash=plan["planHash"])
        assert imported["created"] == record["version"] == 1
        assert record["body"]["content"] == "Build and test" and again["unchanged"] == ["guide"]
    print("Knowledge transfer v2 -> v1 and unchanged preview passed", flush=True)


def http_example(pg):
    from web import serve
    with project(pg) as (t, cmd):
        t("project init", "--name", "HTTP")
        with serve(cmd, t.env, t.cwd) as (url, _, api):
            origin = urlsplit(url)
            build = None

            def send(example):
                # Supply only the advertised placeholders. The example must carry the headers itself.
                nonlocal build
                head, _, body = example.partition("\n\n")
                first, *lines = head.splitlines()
                method, path, _ = first.split()
                headers = {}
                for line in lines:
                    name, value = line.split(":", 1)
                    headers[name] = (value.strip().replace("HOST", origin.netloc)
                                     .replace("TOKEN", origin.fragment.removeprefix("token="))
                                     .replace("BUILD", build or ""))
                connection = HTTPConnection(origin.netloc, timeout=15)
                try:
                    connection.request(method, path, body.encode() if body else None, headers)
                    result = connection.getresponse()
                    assert result.status == 200, (method, path, result.status)
                    build = result.getheader("X-4dt-Build")
                    return json.loads(result.read())
                finally:
                    connection.close()

            get, patch = re.findall(r"^```http\n(.*?)\n```", page("HTTP"), re.S | re.M)
            assert send(get)["version"] == 1 and build
            changed = send(patch)
            assert changed["changed"] and changed["version"] == 2
            current = api("/resume")["project"]
            assert current["brief"] == "Check the release" and current["version"] == 2, current
    print("Local HTTP read, update and resume passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    parser.add_argument("--web", action="store_true")
    options = parser.parse_args()
    transfer()
    walkthroughs(False, options.web)
    if options.both:
        walkthroughs(True, options.web)
