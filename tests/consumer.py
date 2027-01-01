"""Test the crate as a path dependency outside its own package."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

from experiment import ROOT, postgres


def check(name, feature=None, diagnostic=None):
    args = ["cargo", "check", "--release", "--locked", "--message-format=json", "--bin", name]
    if feature:
        args.extend(["--features", "fourdt-core/" + feature])
    proc = subprocess.run(args, cwd=ROOT/"tests/consumer", text=True, capture_output=True)
    messages = [json.loads(line) for line in proc.stdout.splitlines()]
    assert messages and messages[-1]["reason"] == "build-finished", proc.stderr
    assert messages[-1]["success"] is (diagnostic is None), proc.stderr
    errors = [m["message"] for m in messages if m["reason"] == "compiler-message"
              and m["message"]["level"] == "error"]
    if diagnostic:
        assert proc.returncode and errors, proc.stderr
        for error in errors:
            assert (error["code"] or {}).get("code") == diagnostic, error["rendered"]
            member = {"admin": "verify_project", "graph": "inherit", "operator": "maintenance", "http": "web_api", "local": "local_tasks", "snapshot": "Task", "receipt": "answer", "requirements": "Requirements"}[name]
            assert any(s["is_primary"] and s["file_name"] == f"src/bin/{name}.rs"
                       and member in s["text"][0]["text"] for s in error["spans"]), error["rendered"]
            print(name, feature or "minimal", diagnostic, error["message"])
    else:
        assert not proc.returncode and not errors, (proc.stderr, errors)
        assert any(m["reason"] == "compiler-artifact" and m["target"]["name"] == name
                   and "bin" in m["target"]["kind"] for m in messages), name
        print(name, feature, "available")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--both", action="store_true")
    args = parser.parse_args()
    for example in ("owner", "host"):
        subprocess.run(["cargo", "run", "--locked", "--release", "--example", example],
                       cwd=ROOT/"tests/consumer", check=True)
    with tempfile.TemporaryDirectory() as tmp:
        def run(name, url=None):
            env = dict(os.environ, TMPDIR=tmp)
            env.pop("FOURDT_TEST_URL", None)
            if url:
                env["FOURDT_TEST_URL"] = url
            flags = ["--features", "fourdt-core/standalone"] if name == "operator" else []
            subprocess.run(["cargo", "run", "--locked", "--release", "--bin", name, *flags],
                           cwd=ROOT/"tests/consumer", env=env, check=True)
            assert not list(Path(tmp).iterdir()), "consumer left temporary files"
        run("operator")
        for name in ("core-consumer", "operator"):
            if args.both:
                with tempfile.TemporaryDirectory() as cluster:
                    with postgres(Path(cluster)) as (_, options, analyze):
                        run(name, options["FOURDT_POSTGRES_URL"])
                        analyze()
            elif name == "core-consumer":
                run(name)
    for feature in (None, "web-api", "standalone"):
        check("admin", feature, "E0599")
    check("local", diagnostic="E0599")
    check("local", "web-api", "E0599")
    check("local", "standalone")
    check("snapshot", diagnostic="E0603")
    check("receipt", diagnostic="E0616")
    check("requirements", diagnostic="E0603")
    check("graph", diagnostic="E0624")
    check("operator", diagnostic="E0432")
    check("http", diagnostic="E0433")
    check("http", "web-api")
    check("operator", "web-api", "E0432")
    check("operator", "standalone")
