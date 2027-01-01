# Embedding Standalone Web assets

Core is one Rust package. The default build includes the CLI and MCP stdio. The library and the shared HTTP handlers (`web-api`) also work without a UI. Only the `web` feature reads static files. It enables both `standalone` and `web-api`.

## Build and run

Use a trusted, finished Standalone bundle. Keep it unchanged during the build. The commands below run from the Core package directory in a POSIX shell with the default target directory.

```sh
export FOURDT_UI_DIR="/absolute/path/to/Standalone bundle"
cargo build --locked --release --features web --bin 4dt
app="$PWD/target/release/4dt"
cd "$(mktemp -d)" || exit 1
"$app" --sqlite demo.sqlite project init --name Demo
"$app" --sqlite demo.sqlite web
```

Use a private working directory and a fresh database. Anyone with the printed loopback URL has owner access. Keep it out of logs. After a successful build the executable runs without the bundle, UI sources, Node or Bun. If a build fails, discard any earlier executable for that test.

An explicit `FOURDT_UI_DIR` takes priority. Empty or invalid values fail the build. Unset the variable to use `../ui/dist/standalone`. Both the default and relative overrides resolve against Core's `CARGO_MANIFEST_DIR`. Use a Unicode directory path without line breaks. Spaces and non-ASCII characters in this path are supported. Cargo watches the variable and bundle directory, including additions and removals. As with other Cargo inputs, keep modification times current when replacing files.

## Standalone bundle v1

The root contains exactly three regular files and two directories.

- `index.html` is UTF-8 and contains the marker `4dt-standalone-v1` as a separate token, for example `<meta name="application-name" content="4dt-standalone-v1">`. Use root-relative URLs so direct links such as `/projects/local/knowledge/test/edit` can load the same page.
- `licenses.txt` contains the notices for the distributed client.
- `assets/` and `brand/` contain regular files directly inside them. Both `brand/icon.svg` and `brand/logo.svg` are required even when the page does not reference them. Include all scripts, styles, fonts and images needed offline.
- `manifest.json` is UTF-8 JSON used only at build time. Do not list it. The host returns HTTP 404 for `/manifest.json`.

Use exact case and forward slashes. Each file under the two directories has a single ASCII name made of letters, digits, dots, underscores and hyphens. No leading dot, nested directory, absolute path, backslash, drive prefix, URL escape, query or fragment is allowed. Names must also be unique ignoring ASCII case. The part before the first dot must not be CON, PRN, AUX, NUL, COM0–COM9 or LPT0–LPT9 in any case. No links, special files, hidden files or build leftovers belong in the bundle.

### Direct references from index.html

Each local `<script src>` and stylesheet `<link href>` must resolve to a file in both the bundle and the manifest. Core also checks link targets ending in `.js` or `.css`, including module preloads. Removing a referenced file and regenerating the manifest still fails the build. The diagnostic names the missing URL or required brand file.

Use literal root-relative URLs, for example `<script type="module" src="/assets/main.js"></script>` and `<link rel="stylesheet" href="/assets/main.css">`. For lookup Core strips the leading slash and ignores any query or fragment in the URL. The manifest path is always the plain file name relative to the bundle root. URLs with a scheme or a leading `//` are outside this check. Standalone must work offline.

This check covers generated start tags with ordinary HTML attributes. It does not render the page, expand HTML character references, follow JavaScript imports, or inspect CSS dependencies. The UI producer must verify those dependencies and test the running client.

### HTTP resources

Core serves the listed bytes at `/` followed by the relative path, in a table sorted by URL. Extensions are lowercase.

| Extension | Content-Type |
| --- | --- |
| .html | text/html; charset=utf-8 |
| .txt | text/plain |
| .js | text/javascript |
| .css | text/css |
| .woff | font/woff |
| .woff2 | font/woff2 |
| .svg | image/svg+xml |
| .png | image/png |

### Manifest

The top-level object has exactly four fields. All fields are required. Duplicate keys and unknown fields are errors.

| Field | JSON type | Required value |
| --- | --- | --- |
| `formatVersion` | integer | 1 |
| `profile` | string | `standalone` |
| `httpApiVersion` | integer | 1 |
| `files` | array of objects | Each payload file exactly once, in any order |

Each entry has exactly two strings, `path` (relative to the bundle root) and `sha256` (64 lowercase hexadecimal digits over the final raw file bytes). Write the manifest last. Recalculate digests after any change, including line endings. These checks detect inconsistency. They cannot establish the publisher's identity or verify client behavior. The package version is independent of both version fields.

Example generated by [the synthetic test](../tests/web_bundle.py) with `fixture("example")`. The binary test data is intentionally minimal.

```json
{
  "formatVersion": 1,
  "profile": "standalone",
  "httpApiVersion": 1,
  "files": [
    {"path": "index.html", "sha256": "37f19223899b4839243b5cb342b4b92da1bc137764879447e1b2c94b5744cb09"},
    {"path": "licenses.txt", "sha256": "29e38108d06973467913c3fee6c4d613e7fdbba0b8852b9d6889f7373913dd58"},
    {"path": "assets/main.js", "sha256": "15e42c2e47f384c3a6ff2d8ccd04e1cf8367d7d840493b202134e3fc652be9bf"},
    {"path": "assets/main.css", "sha256": "0ad3b4c3ac0c05cd4983db192e1125e5597f79457de7ac2905bb15a2a02d3640"},
    {"path": "assets/font.woff", "sha256": "7a6ba76febc0daef26cce8746b4100d0f2f3805ffabaffb400555c9b5f8f0d94"},
    {"path": "assets/font.woff2", "sha256": "b61dfd0536605f933d505784f7dc54fb3d6203171a21344ee47d88c1041f82ca"},
    {"path": "assets/image.png", "sha256": "0f4636c78f65d3639ece5a064b5ae753e3408614a14fb18ab4d7540d2c248543"},
    {"path": "brand/icon.svg", "sha256": "ec45689b115337518b69d849966737f76fd2a4c05379872a421e6853a4b0e7d3"},
    {"path": "brand/logo.svg", "sha256": "a7310a64fd310c34e54815e56851f77a58b7b592c6cc8c6470f223d8e12d9172"}
  ]
}
```

## Local session

The process binds a temporary port on `127.0.0.1`. Open the printed address privately. The random token lasts for that process only. Another tab can obtain a short-lived single-use ticket through an authorized tab. If the browser isolates tabs, reopen the original address. Local users with the URL act as the owner. For a dedicated [PostgreSQL](STORAGE.md#local-postgresql) project use `--postgres`.

The [local host](../src/web/mod.rs) keeps interface preferences separately in `4dt/interface.json` under the first applicable absolute directory from `XDG_CONFIG_HOME`, `APPDATA` or `HOME/.config`. Project language belongs to [Project](PROJECT.md). Backups use the private working directory. Verify and restore operate on the most recent backup in this process. Restore writes a new SQLite file. For other archives or PostgreSQL destinations use [the CLI](STORAGE.md#back-up-verify-and-recover).

Check navigation with the actual UI separately. In an edited form test staying in the editor and discarding the changes. Reload warnings depend on the browser. Do not rely on a draft surviving a reload. Check branch or graph, scroll position and focus when returning to Knowledge through tab history.

## HTTP v1 request boundary

Follow [Standalone authentication, routes and requests](HTTP.md#standalone-http-extensions) and [public errors](ERRORS.md). Embedded hosts handle [their own authorization and parsing](HTTP.md#host-responsibilities).

## Reproduce the checks on Linux

Use stable Rust, a C compiler, Python 3.11+ with assertions enabled, a writable temporary directory and permission to bind loopback. From a Core checkout alone, run

```sh
cargo fmt --check
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked --release
cargo test --locked --release --lib --no-default-features
cargo test --locked --release --no-default-features --features web-api
cargo build --locked --release --bin 4dt
python3 -B tests/web_bundle.py
```

The last command creates temporary bundles and an isolated copy of the build inputs for the default path test. It builds repeatedly with a common target, tests rejection cases, moves the resources away and exercises the binary over loopback with disposable SQLite databases. It includes [process isolation](../tests/processes.py). It uses a temporary target unless you export an absolute `CARGO_TARGET_DIR`. Choose a dedicated target because the test replaces its release executable.

To check a specific bundle, set `FOURDT_UI_DIR` as above. To generate the example instead, open a separate Bash shell in Core and run both blocks there. Exit that shell after testing to remove the temporary bundle and build directory.

```sh
set -e
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
export FOURDT_UI_DIR="$scratch/bundle"
export CARGO_TARGET_DIR="$scratch/web-target"
python3 -B -c 'import sys, os; sys.path.insert(0, "tests"); from web_bundle import fixture, write_bundle, Path; write_bundle(Path(os.environ["FOURDT_UI_DIR"]), fixture("example"))'
```

Then run

```sh
set -e
cargo clippy --locked --release --all-targets --features web -- -D warnings
cargo test --locked --release --features web
cargo build --locked --release --features web --bin 4dt
export TEST_4DT="${CARGO_TARGET_DIR:-$PWD/target}/release/4dt"
python3 -B tests/docs.py --both --web
python3 -B tests/web.py --both
python3 -B tests/processes.py
python3 -B tests/cli_contract.py --both
python3 -B tests/cli.py --both --web
python3 -B tests/public_api.py --both
python3 -B tests/structure.py --both
```

The public API test needs Python `jsonschema>=4.18,<5`. Use `--both` for disposable PostgreSQL. This requires `pg_config` and the server utilities, a non-root account and a temporary path short enough for a Unix socket.

## Joint UI checks

Run this scenario separately with the real client. Build the binary first from that client's v1 bundle. Use absolute paths. The suite runs both databases, so the PostgreSQL prerequisites above apply.

```sh
python3 -B tests/web_ui.py --bundle "$FOURDT_UI_DIR" \
  --ui-tests /path/to/ui --node /path/to/node
```

- `TEST_4DT` selects the built executable. It defaults to Core's `target/release/4dt`.
- `--bundle` selects the actual static files to compare byte for byte over HTTP. It must match the build input.
- `--ui-tests` selects a trusted UI test directory with `host_contract.py` (providing `verify`) and `standalone.mjs`, its supporting modules and installed dependencies. Supply the same client build at any location imported by those scripts. The existing DOM harness imports JS from its own `dist/standalone`. The scripts receive temporary owner credentials over stdin.
- `--node` selects a compatible Node executable. Omit it to look up `node` on PATH.

The joint suite exercises the two agent previews, concurrent HTTP/MCP writes, replay, conflict handling, activity pagination and the DOM flow. A synthetic bundle only tests the host and embedding contract. A client build without a v1 manifest must be updated by its producer before joint verification.
