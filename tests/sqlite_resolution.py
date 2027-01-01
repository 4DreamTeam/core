"""Exercise Cargo resolution in a downstream project with its own lockfile."""
import json
from pathlib import Path
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = """[package]
name = "sqlite-consumer"
version = "0.0.0"
edition = "2024"
rust-version = "1.94"

[dependencies]
"""
CORE = f'fourdt-core = {{ path = {json.dumps(str(ROOT))}, default-features = false }}\n'


def version(path):
    packages = tomllib.loads((path / "Cargo.lock").read_text())["package"]
    selected, = [p["version"] for p in packages if p["name"] == "libsqlite3-sys"]
    return selected


def check(previous=None):
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp)
        (path / "src").mkdir()
        (path / "src/lib.rs").touch()
        manifest = path / "Cargo.toml"
        if previous:
            # Seed the lock without compiling or running the old SQLite.
            manifest.write_text(PACKAGE + f'libsqlite3-sys = "={previous}"\n')
            subprocess.run(["cargo", "generate-lockfile"], cwd=path, check=True)
            assert version(path) == previous
        manifest.write_text(PACKAGE + CORE)
        # Resolve normally, retaining compatible entries just like a downstream build.
        subprocess.run(["cargo", "tree", "-i", "libsqlite3-sys"], cwd=path, check=True)
        selected = version(path)
        print(f"previous {previous}" if previous else "fresh", "->", selected)
        assert tuple(map(int, selected.split("."))) >= (0, 39, 1), selected


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Enable Python assertions")
    check("0.30.1")
    check("0.39.0")
    check()
