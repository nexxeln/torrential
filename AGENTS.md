# Drewh Movies

Drewh Movies is a fork of Torrential adding multi-user support and Jellyfin integration.
See [PLAN.md](PLAN.md) for the roadmap and acceptance criteria.

The application is written in Blood. Use `blood guide` to learn it.
Ignore `crates/`, the old Rust implementation.

## Local development

Run commands from the current workspace root with Docker running.

- **Run `make dev` to start the stack and again after source changes.** There is
  no live reload. It builds the Blood application and embedded web UI, then
  recreates changed containers. No separate build or `make down` is required.
- Use `make status` to find the current URLs. Ports can change after a rebuild.
  Use the printed `*.localhost` hostnames to keep browser sessions separate.
- Use `make logs` to follow service logs. `make down` stops the stack and
  preserves its data.
- Each JJ workspace has its own Compose project, ports, state volume, and
  `.dev/` directory. Use the Make targets in your own workspace and leave
  other agents' stacks alone. Keep credentials and `.dev/` contents private.
- **Never run `make reset` without explicit user permission.** It deletes
  this workspace's state, credentials, and downloads.

Before declaring application changes complete, rebuild with `make dev`, run
`make smoke` against the running stack, and verify the changed behavior.
Use `make test` for the Linux regression suite, `make auth-test` for sign-in
and sessions, and `make jellyfin-test` for Jellyfin API changes. The last two
use disposable services; `make auth-test` uses the image built by `make dev`.
See [README.md](README.md) for prerequisites and additional commands.

## Authentication

Jellyfin verifies credentials. Drewh Movies links accounts by Jellyfin ID and
manages its own sessions. Device pairing is retired. `make dev` bootstraps
`drew` as the initial administrator. See [the manual testing guide](docs/auth-testing.md).

Keep web access admin-only until Phase 4 data isolation passes. Phase 5 covers
user provisioning and administration.

## Deployment and library

The deployment target is a Linux seedbox running Drewh Movies, Jellyfin, and
optional Prowlarr under Docker Compose. For TV playback, the plan is to hardlink
completed downloads into per-user Jellyfin libraries and manage access through
the Jellyfin API. Keep downloads and libraries on the same filesystem under
one parent mount so hardlinks work.
