"""Read Work history across builds with and without serde_json/preserve_order."""
import argparse
import json
import subprocess
from pathlib import Path
import tempfile

from experiment import Client, ENV, cli, postgres
from work_history import check_state, damaged, seed


def catalog(binary):
    return json.loads(subprocess.check_output([binary, "schema", "--json"], env=ENV, timeout=20))


def reverse_keys(obj):
    entries = list(obj.items())
    obj.clear()
    obj.update(reversed(entries))


def commands(writer, reader, database, env):
    # Exercise every named task command across serializers with reordered inputs.
    with Client([writer, *database], env) as c:
        item = c.call("work_create", title="Retry", clientMutationId="retry-task")["item"]
        saved = []

        def send(tool, version, action):
            request = dict(item=item, action=action, clientMutationId=f"retry-{len(saved)}")
            if version is not None:
                request["expectedVersion"] = version
            name = "work_" + tool
            result = c.call(name, **request)
            assert result["item"] == item and result["changed"] and not result["replayed"], result
            saved.append((name, request, result))
            return result

        assert item != 1
        send("plan", 1, dict(type="update", patch=dict(title="Revised", description="Text")))
        assert send("activity", None, dict(type="comment", body="Seen"))["version"] == 2
        send("activity", 2, dict(type="progress", summary="Working", nextStep="Review"))
        blocked = send("blocker", 3, dict(type="create", blocker=dict(type="input_required", question="Ready?")))
        send("blocker", 4, dict(type="resolve", blockerId=blocked["blockerId"], resolution="Yes"))
        send("execute", 5, dict(type="start"))
        send("execute", 6, dict(type="complete"))
        send("archive", 7, "archive")
        send("archive", 8, "restore")
        history = dict(items=[dict(item=item, read=dict(type="activity"))])
        before = c.call("work_get", **history)
        assert len(before["items"][0]["activity"]) == len(saved) + 1

    def reorder(value):
        if isinstance(value, dict):
            return {k: reorder(v) for k, v in reversed(value.items())}
        return value

    with Client([reader, *database], env) as c:
        for name, request, result in saved:
            assert c.call(name, **reorder(request)) == dict(result, replayed=True), name
        name, request, _ = saved[0]
        c.reject(name, "idempotency_conflict", **dict(request, expectedVersion=2))
        assert c.call("work_get", **history) == before
    print(database[0], writer.name, "->", reader.name, "nine exact retries, conflict, unchanged history")


def check(root, writer, reader, database, env):
    source = [writer, *database]
    expected = seed(source, env)
    archive = root / "history.4dt"
    cli(source, env, "storage", "backup", "--file", archive)
    check_state([reader, *database], env, expected)
    cli([reader], ENV, "storage", "verify", "--file", archive)
    target = [reader, "--sqlite", root / "restored.sqlite"]
    cli(target, ENV, "storage", "restore", "--file", archive)
    check_state(target, ENV, expected)

    # Repack equivalent JSON with the original report hash and a fresh archive checksum.
    row = dict(item=3, ordinal=1)
    raw, _ = damaged(archive.read_bytes(), "work_reports", row, "data",
                     lambda report: reverse_keys(report["materials"][0]))
    raw, _ = damaged(raw, "work_reports", row, "basis_snapshot",
                     lambda basis: reverse_keys(basis["definition"]))
    raw, _ = damaged(raw, "work_reviews", dict(item=1), "decision", reverse_keys)
    reordered = root / "reordered.4dt"
    reordered.write_bytes(raw)
    cli([reader], ENV, "storage", "verify", "--file", reordered)
    commands(writer, reader, database, env)
    print(database[0], writer.name, "->", reader.name, "history, replay and restore passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("default", type=Path)
    parser.add_argument("ordered", type=Path)
    parser.add_argument("--both", action="store_true")
    args = parser.parse_args()
    # Object keys may move, but argument lists and all other arrays must match.
    assert catalog(args.default) == catalog(args.ordered), "CLI catalog differs across serializers"
    print("CLI catalogs match")
    for writer, reader in [(args.default, args.ordered), (args.ordered, args.default)]:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            check(root, writer, reader, ["--sqlite", root / "history.sqlite"], ENV)
        if args.both:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                with postgres(root) as (cmd, env, _):
                    check(root, writer, reader, cmd[1:], env)
