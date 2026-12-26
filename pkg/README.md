# Drewh Movies in Blood

Run commands from the repository root. `make dev` builds the application
and its embedded web UI in Docker. `make test` runs `pkg/check.sh` and the
Linux regression suite. See the [development guide](../README.md) for
Jellyfin, test accounts and the other Make targets.

## Packages

| Package | Responsibility |
| --- | --- |
| `cli`, `tui` | `cli.main` entry point, administration commands and terminal UI |
| `daemon` | Engine, HTTP server, playback, SQLite migrations and job ownership |
| `auth`, `jellyfin`, `library` | Accounts and sessions, Jellyfin API, private library imports |
| `core`, `host` | Shared types, wire formats, system and filesystem access |
| `fetch`, `search`, `samples` | HTTP, catalogues, sources and fixture recording/replay |
| `torrents` | Integration with the pinned `vendor/btorrent` submodule |
| `web`, `wasm`, `assets` | Browser UI, WebAssembly build and asset embedding |

## Build and tests

`workspace.blood` pins the compiler. [The Dockerfile](../docker/Dockerfile)
installs Blood and LLVM 20, fetches locked dependencies, runs
`pkg/wasm/build.sh` and embeds the result with `pkg/assets/embed.sh`.
`development` and `release` use the same source. `pkg/web/assets/app.css`
is committed; see `pkg/web/app.css` for the Tailwind rebuild instructions.

For focused work with the pinned toolchain installed locally:

```sh
git submodule update --init vendor/btorrent
blood pkg fetch
pkg/check.sh
blood test pkg/daemon
```

`pkg/check.sh` checks every application package. `blood build cli.main`
checks only the code reachable from that entry point. Keep tests next to
the code in `*_tests.blood`. The Docker test runner mounts
[`tests/fixtures`](../tests/fixtures) read-only: `core` contains formatting
cases, `daemon` has hardware and media samples, `search` holds recorded
responses and `cli` has command and API snapshots. Tests under
`pkg/cli/tests` that launch an executable require `TORRENTIAL_PROGRAM`.

## Conventions

- Define shared wire types in `core`. Derive `core.Wire` when possible.
  For custom encoding, see `core/job.blood` and `core/json_tests.blood`.
  Keep enum words in `core.codec` and quote user input with `core.text.quoted`.
- Declare effects with `needs` so tests can substitute services for files,
  time and network access. Fuzz readers of untrusted network data.
- Slices are views. Clone when ownership is needed, and avoid copying whole
  constant arrays on a hot path. Use `std.SecureMap` for untrusted keys.
- `@core.Wire(omit_empty: true)` expects an optional value for booleans.
  Flatten a struct, or use a tagged enum; see `core/job.blood`.
- Guard platform-specific externs with `if std.os.target() is .X { … }`.
  An early return alone does not exclude an extern from other builds.
- `Task.cancel` cancels the enclosing scope, including siblings. Give a
  task that can finish independently its own scope.

For database changes, follow [the migration and embedded database
instructions](../docs/deployment.md#upstream-updates).
