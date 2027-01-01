"""One-shot process contract, independent of Web. All data is synthetic."""
import argparse
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile

from experiment import BIN, ENV, Client, postgres, record


def process(cmd, env, *args, exit_code=0, stdin=None):
    p = subprocess.run([*cmd, "--json", *args], input=stdin, env=env, capture_output=True, timeout=20, text=True)
    assert p.returncode == exit_code, (args, p.returncode, p.stderr)
    if exit_code == 0:
        assert not p.stderr
        return json.loads(p.stdout)
    assert not p.stdout
    error = json.loads(p.stderr)["error"]
    assert "type" not in error and type(error["retryable"]) is bool
    assert error["kind"] and error["code"].islower() and "SQL" not in p.stderr
    if exit_code == 2:
        assert error["code"] == "invalid_input", (args, error)
    return error


def check(root, cmd, env):
    def run(*args, **kwargs):
        return process(cmd, env, *args, **kwargs)
    run("project", "init", "--name", "Test")
    file = root/"guide.json"
    for flags in [("storage", "verify", "--file", file), ("knowledge", "export", "--file", file, "--single"),
                  ("knowledge", "import", "preview", "--file", file, "--plan-hash", "x"),
                  ("knowledge", "import", "apply", "--file", file), ("knowledge", "import", "apply", "--file", file, "--plan-hash", "x", "--single"),
                  ("knowledge", "import", "apply", "--file", file, "--mutation-id", "x")]:
        run(*flags, exit_code=2)
    with Client(cmd, env) as c:
        assert c.call("knowledge_create", key="guide", title="Old", clientMutationId="add")["version"] == 1
        run("knowledge", "export", "--file", file, "--root", "guide", "--single")
        assert c.call("knowledge_update", key="guide", expectedVersion=1, patch={"title":"New"},
                      clientMutationId="edit")["version"] == 2
    preview = ("knowledge", "import", "preview", "--file", file)
    plan = run(*preview)["planHash"]
    choices = root/"choices.json"
    def apply_args(plan):
        return ("knowledge", "import", "apply", "--file", file, "--plan-hash", plan, "--mutation-id",
                "apply", "--resolutions", choices)
    for invalid in ['{"guide":{"action":"skip"},"guide":{"action":"overwrite"}}',
                    '{"guide":{"action":"overwrite","action":"overwrite"}}',
                    '{"guide":{"action":"skip","key":"other"}}',
                    '{"guide":["overwrite"]}']:
        choices.write_text(invalid)
        run(*apply_args(plan), exit_code=2)
        assert run(*preview)["planHash"] == plan
    for data, reason in [({"unknown": {"action":"skip"}}, "resolution_required"),
                         ({"guide": {"action":"overwrite"}, "unknown": {"action":"skip"}}, "unexpected_resolution")]:
        choices.write_text(json.dumps(data))
        assert run(*apply_args(plan), exit_code=1)["code"] == reason
        assert run(*preview)["planHash"] == plan
    choices.write_text('{"guide":{"action":"overwrite"}}')
    patch = ("project", "update", "--expected-version", "1", "--input", "-")
    for invalid in ['[]', '{"brief":null}', '{"brief":"x","brief":"x"}', '{"importantKnowledge":[["guide",0]]}']:
        run(*patch, stdin=invalid, exit_code=2)
    assert run("project", "get")["version"] == 1
    assert run(*patch, stdin='{"brief":"ok"}')["version"] == 2
    stale = run(*patch, "--mutation-id", "conflict", stdin='{"brief":"b"}', exit_code=1)
    assert stale == dict(code="version_conflict", kind="conflict", retryable=False,
                         currentVersion=2, versionTarget="project", mutationId="conflict")
    with Client(cmd, env) as c:
        assert c.call("knowledge_update", key="guide", expectedVersion=2, patch={"title":"Later"},
                      clientMutationId="later")["version"] == 3
    assert run(*apply_args(plan), exit_code=1)["code"] == "stale_plan"
    with Client(cmd, env) as c:
        assert record(c, "guide")["title"] == "Later"
    args = apply_args(run(*preview)["planHash"])
    applied = run(*args)
    assert applied["updated"] == 1 and not applied["replayed"]
    assert run(*args) == dict(applied, replayed=True)
    with Client(cmd, env) as c:
        guide = record(c, "guide")
    assert (guide["title"], guide["version"]) == ("Old", 4)
    assert run("project", "get")["brief"] == "ok"
    req = ("--source-version", "1", "--expected-version", "2")
    token = run("project", "restore", "preview", *req)["token"]
    assert run("project", "restore", "apply", *req, "--token", token, "--mutation-id", "restore")["version"] == 3
    if cmd[1] == "--sqlite":
        with sqlite3.connect(cmd[2]) as lock:
            lock.execute("BEGIN IMMEDIATE")
            err = run("project", "update", "--expected-version", "3", "--mutation-id", "busy",
                      "--brief", "retry", exit_code=1)
            assert err == dict(code="storage_busy", kind="temporary", retryable=True, mutationId="busy")
    current = run("project", "get")
    assert (current["brief"], current["version"]) == ("", 3)
    assert run("storage", "doctor")["ok"]
    print(cmd[1], "CLI 0/1/2, strict files, preview, stale plan, apply, replay and Project restore passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    opts = parser.parse_args()
    process([BIN], ENV, "status", exit_code=2)
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        db = root/"db"
        process([BIN], ENV, "--postgres", "--sqlite", db, "storage", "status", exit_code=2)
        assert process([BIN, "--sqlite", db], ENV, "storage", "status", exit_code=1)["code"] == "database_unavailable"
        bad = root/"bad.4dt"
        bad.write_bytes(b"not a backup")
        assert process([BIN], ENV, "storage", "verify", "--file", bad, exit_code=1)["code"] == "invalid_backup"
        check(root, [BIN, "--sqlite", db], ENV)
    if opts.both:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with postgres(root) as (cmd, env, _):
                check(root, cmd, env)
