# Build Core from source

Choose one path after [setup](#setup).

- [Run the CLI and connect an MCP client](#cli-and-mcp) for a local project. The default build includes both in one executable, `4dt`.
- [Use the library from Rust](#rust-library) for an application that opens its own project. The Cargo package is `fourdt-core`. Import it as `fourdt_core` in Rust. This example disables the default `standalone` feature.

Core ships as source. Both paths work without UI assets, a cloud service or a separate SQLite installation.

## Setup

Use stable Rust with Cargo and the native build tools below. The C compiler builds bundled SQLite. Cargo needs access to crates.io on first use unless the required packages and index are cached. Keep [Cargo.lock](../Cargo.lock) with [Cargo.toml](../Cargo.toml).

| Platform | Install | Check in your shell |
| --- | --- | --- |
| Linux | Rust via [rustup](https://rustup.rs/), GCC or Clang, linker, archiver and C development headers (e.g. `build-essential` on Ubuntu) | In a POSIX shell run `cc --version` and `ar --version` |
| macOS | Xcode Command Line Tools (`xcode-select --install`), then Rust via rustup | In Terminal run `xcode-select -p` and `cc --version` |
| Windows x64 | Visual Studio Build Tools with Desktop development with C++, MSVC and a Windows SDK, then Rust via rustup with the x64 MSVC toolchain | In Developer PowerShell for VS targeting x64 run `Get-Command cl.exe, link.exe, lib.exe` and check `rustc -vV` for `x86_64-pc-windows-msvc` |

Core requires Rust 1.94 or newer (edition 2024). Linux x86-64 builds were checked on Ubuntu 26.04.1 with GCC 15.2.0 and Rust/Cargo 1.94.0 and 1.101.0. The full release checks use stable Rust. The macOS and Windows instructions have not been tested on those systems.

The locked build uses SQLx 0.9.1 and `libsqlite3-sys` 0.40.0 with bundled SQLite 3.54.1. The version reported by a system SQLite tool may differ. For a host with its own lockfile, see [Rust dependencies](RUST.md#dependencies).

### Get the source

Install Git and check it with `git --version`. From a writable parent directory, clone Core and print the current commit ID.

```sh
git clone https://github.com/4dreamteam/core
cd core
git rev-parse HEAD
```

To build a specific revision, replace `COMMIT_ID` in `git switch --detach COMMIT_ID` with the full commit ID you chose. Run `git rev-parse HEAD` again to check the result.

Start either path in `core`, next to `Cargo.toml`. The commands assume Cargo's default target directory and native target. Check each command succeeds before continuing. These checks and the Cargo commands work in both POSIX shells and PowerShell.

```sh
rustc --version
cargo --version
```

## CLI and MCP

Build in `core` with the locked dependencies.

```sh
cargo build --locked --release
```

**Linux and macOS**

```sh
./target/release/4dt --version
./target/release/4dt --help
```

**Windows PowerShell**

```powershell
.\target\release\4dt.exe --version
.\target\release\4dt.exe --help
```

Expect `4dt 0.1.0`. Help lists `project`, `knowledge`, `work`, `storage`, `search`, `schema` and `mcp`. Keep the executable at a stable path for your client. Cleaning the target directory removes it.

### Install the CLI from source

Run `cargo install --path . --locked` from Core in a POSIX shell or PowerShell. To keep the installation separate, add `--root DIR` with a writable private path. Use `DIR/bin/4dt` or `DIR\bin\4dt.exe`. Add that bin directory to the current PATH if desired. See [CLI.md](CLI.md) to start in a project directory or inspect schemas without a database. The commands below use the binary in the build directory directly.

### Create a project once

Use a fresh file in a private directory outside the checkout. For an existing project, skip to [reopen](#reopen-a-project) and set the paths to your installation. Core does not upgrade incompatible databases. [Back up and test recovery](STORAGE.md#back-up-verify-and-recover) before changing versions.

**Linux and macOS**, from `core`

```sh
umask 077
app="$PWD/target/release/4dt"
dir="$HOME/.local/share/4dt"
mkdir -p "$dir"
db="$dir/demo.sqlite"
"$app" --sqlite "$db" project init --name "Demo" --brief "Plan the next release" --json
```

**Windows PowerShell**, from `core`

```powershell
$app = (Resolve-Path .\target\release\4dt.exe).Path
$dir = Join-Path $env:LOCALAPPDATA '4dt'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$db = Join-Path $dir 'demo.sqlite'
& $app --sqlite $db project init --name 'Demo' --brief 'Plan the next release' --json
```

Save the `projectId` and `actorId` from the JSON result. A new project starts at version 1.

### Reopen a project

Run these checks now and on subsequent starts. Use the same shell or repeat the variable assignments above from `core`, leaving out `project init`. Substitute your existing paths if they differ.

**Linux and macOS**

```sh
"$app" --sqlite "$db" storage status --json
"$app" --sqlite "$db" storage doctor --json
printf '%s\n' "$app" "$db"
```

**Windows PowerShell**

```powershell
& $app --sqlite $db storage status --json
& $app --sqlite $db storage doctor --json
$app
$db
```

Check `project.name` and both IDs under `project` in `storage status`. Expect `"ok":true` from `storage doctor`. The last two paths are the executable and database for the client.

### Connect over stdio

Choose a client supporting MCP 2026-07-28 over stdio. Use the two absolute paths from the previous step for [MCP client configuration and persistence checks](MCP.md#connect-over-stdio). The client starts `4dt` itself. To work from a terminal alone follow [the CLI guide](CLI.md).

## Rust library

Build the library alone with `cargo build --locked --lib --no-default-features`. Continue to [the sibling Rust application](RUST.md#rust-library) for a complete, runnable example.

## Optional tools

- **Local PostgreSQL** requires a dedicated empty local database and a role allowed to create a schema. See [connection settings](STORAGE.md#local-postgresql). SQLite needs no server.
- **Linux test suite** adds rustfmt, Clippy, Python 3.11+ with SQLite and assertions enabled, jsonschema 4.18–4.x for schema tests, local PostgreSQL server tools and loopback access for Web checks. See [contributor checks](../.github/CONTRIBUTING.md).
- **Web** requires a compatible UI bundle and a separate build with `web`. See [WEB.md](WEB.md) for the bundle and synthetic tests.
