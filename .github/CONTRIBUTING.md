# Contributing to 4DreamTeam Core

For the Rust library or a local CLI and MCP build, follow [BUILDING.md](../docs/BUILDING.md).

## Pull requests

We welcome pull requests. Every change requires review before it can be merged. Please make sure you have the right to submit your changes and preserve any required third-party notices.

We accept contributions under [Apache-2.0](../LICENSE). Section 5 applies to contributions you intentionally submit for inclusion in Core. You retain your copyright. We do not require a separate contributor license agreement (CLA), a Developer Certificate of Origin (DCO) sign-off or a transfer of exclusive rights to the team.

## GitHub Actions

When changing a workflow's `uses` references, run [`gh actions-lock`](https://github.com/github/gh-actions-lock) from the repository root. Review the workflow and [actions.lock](workflows/actions.lock) together, then run `gh actions-lock --verify`. Include both files in the same pull request.

## Linux checks

Run from the Core root as an unprivileged user with the [build tools](../docs/BUILDING.md#setup), rustfmt, Clippy and Python 3.11+ with SQLite and assertions enabled. Use Cargo's default target directory and leave `TEST_4DT` unset so the tests find `target/release/4dt`. For `--both` install PostgreSQL server tools. Put the intended `pg_config` on PATH and check that its `--bindir` contains `initdb`, `pg_ctl`, `createdb` and `psql`. Tests create disposable databases in private directories. PostgreSQL uses a local Unix socket and disables TCP.

```sh
set -eu
cargo fmt --check
cargo fmt --manifest-path tests/consumer/Cargo.toml --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo build --release --locked
cargo test --release --locked
cargo test --release --locked --lib --no-default-features
cargo test --locked --release --no-default-features --features web-api
RUSTDOCFLAGS="-D warnings" cargo doc --locked --release --no-deps
python3 -B tests/docs.py --both
python3 -B tests/sqlite_resolution.py
for suite in foundation knowledge work standalone recovery cli_contract cli consumer
do
    python3 -B "tests/$suite.py" --both
done
python3 -B tests/experiment.py --both --large --samples 10
python3 -B tests/scale.py --both --tasks 1000 --samples 5
```

The separate minimum-Rust job builds all four profiles with Rust 1.94.0 and runs the external SQLite host. It also compares CLI catalogs and checks [Work history and recovery](../tests/report_order.py) in both directions between builds with and without `serde_json/preserve_order`. To reproduce it, install that toolchain with `rustup toolchain install 1.94.0 --profile minimal` and run the [job commands](workflows/check.yml) with `RUSTUP_TOOLCHAIN=1.94.0` in a separate shell.

The stable job checks [downstream SQLite resolution](../tests/sqlite_resolution.py) with a fresh lockfile and with `libsqlite3-sys` previously locked to 0.30.1 or 0.39.0. This test needs registry access or a populated Cargo cache. Cargo only resolves the old bindings and never builds them.

Omit `--both` for SQLite only. The foundation suite checks MCP discovery and dispatch and runs the otherwise ignored PostgreSQL embedded test inside a private cluster. Recovery runs `tests/project.py` and `tests/work_history.py`. It mutates synthetic copies, recomputes checksums and checks that failed restores leave no schema. Run these modules through `python3 -B tests/recovery.py --both`. Run `tests/web_behavior.py` through `python3 -B tests/web.py --both` with a Web build. Python checks stop if assertions are disabled.

For larger synthetic read and transfer checks try `--tasks 10000` or `--tasks 100000`. The largest fixture includes a million events. Use MCP to measure write costs. The experiment suite also accepts `--samples 50`. Use a short private TMPDIR path with several GiB free and allow time for the database restores.

When changing [documentation](../README.md#documentation), keep all eight README versions aligned. Run the [CLI quick starts](../tests/cli.py) and [executable examples](../tests/docs.py) to check the resulting project data. Report sensitive issues [privately](SECURITY.md).

Include a regression test for every behavioral fix. Identify the requirement, demonstrate the failure and verify the observable outcome. For a rejected write, check the error code and confirm that the data is unchanged. Exercise both databases and check the actual MCP response. Keep host identity outside tool arguments. Changes to durable data must cover restore, failure rollback and compatibility. Keep personal data, credentials and local database files out of test cases and patches.

Use the [synthetic Web checks](../docs/WEB.md#reproduce-the-checks-on-linux) for HTTP and cross-transport replay. Allow loopback access and install `jsonschema>=4.18,<5` to compare live `tools/list` schemas with requests. The [Linux workflow](workflows/check.yml) uses a separate target directory for Web.
