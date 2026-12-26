# Drewh Movies

A self-hosted fork of [Torrential](https://github.com/nexxeln/torrential) for a
Linux seedbox. The development stack runs the existing player alongside Jellyfin.
Web access requires an enabled local account linked by Jellyfin ID. Only the
initial administrator is provisioned automatically. Use **Account** to create
members and set [resource limits](docs/auth-testing.md#resource-limits).
**Library** manages private Jellyfin imports and shared downloads.

## Local development

Requires Git, Make, Python 3.9+, and Docker with a recent Compose v2+ and BuildKit
on macOS or Linux. Start the local Docker engine first. The build installs the
pinned Blood toolchain and LLVM 20 inside Docker.

```sh
make dev
make status
```

`make dev` initializes `vendor/btorrent`, builds the current checkout, waits for
Drewh Movies and Jellyfin to be healthy, and prints their local URLs.
Open Drewh Movies and sign in with the linked Jellyfin account.

Local builds use Blood's unoptimized development profile. BuildKit keeps
separate WebAssembly and native compiler caches for each workspace. The
first build after Docker evicts a cache will take longer. Use a release
build for runtime performance measurements.

`make test` reuses compiled objects in a workspace-specific Docker volume
and runs the tests every time. `make reset CONFIRM=1` also removes this
volume, along with **all local data** listed below.

On first startup, `make dev` completes Jellyfin's setup wizard and creates the
administrator **`drew`**. Read the random initial password with
`cat .dev/jellyfin-admin-password`. This owner-only file stays outside both
containers. You can delete it after saving or changing the password. Subsequent
starts leave configured Jellyfin accounts alone. A full reset generates a new
password on the next start. Choose `/media` for a test library.

`make dev` runs `torrential admin bootstrap drew` inside the Movies container
after the engine migrates its database. The first link is by Jellyfin ID.
The command is safe to repeat for the same account and refuses to replace it.
Creating a new Jellyfin user with the same name does not restore access.
See the [manual authentication test guide](docs/auth-testing.md).

| Command | Effect in this workspace |
| --- | --- |
| `make dev` | Start or rebuild the stack after editing source |
| `make dev COMPOSE_PROFILES=prowlarr` | Also start Prowlarr, reachable internally at `http://prowlarr:9696` |
| `make status` | Print the current URLs and storage path |
| `make auth-test` | Test sign-in and session management in an isolated stack using the image built by `make dev` |
| `make isolation-test` | Test two users sharing a download in a disposable stack using the image built by `make dev` |
| `make phase-test PHASE=9` | Exercise provisioning, local torrents, playback, cleanup and resource limits with Chrome and `uv` |
| `make logs` | Follow the service logs |
| `make test` | Check the Blood packages and run application tests in Linux |
| `make jellyfin-test` | Test authentication, permissions, media and revocation against a disposable Jellyfin |
| `make jellyfin-status` | Check Jellyfin health and privileged API access |
| `make jellyfin-users` | List users, administrator roles and disabled accounts |
| `make jellyfin-libraries` | List library IDs, names and paths |
| `make smoke` | Check running services, hardlinks, and read-only Jellyfin access |
| `make down` | Remove the containers and network, keeping data |
| `make reset CONFIRM=1` | Stop and delete this workspace's state volume and `.dev/`, including downloads |

### Jellyfin connection

`make dev` provisions one Jellyfin API key per workspace and verifies it from
the Movies container. The key is stored in `.dev/secrets/jellyfin-key` with
owner-only permissions. Movies mounts the directory read-only. If the key is
revoked and you have changed the admin password, supply the current password
through `DREWH_JELLYFIN_PASSWORD` for one `make dev` run.

If you customized `.dev/data/config/config.yaml` before this integration,
add the following block yourself. Startup only upgrades the original defaults.

```yaml
jellyfin:
  url: http://jellyfin:8096
  api_key_env: JELLYFIN_API_KEY
  library_path: /media
```

`url` is the internal server address. The optional `public_url` is used
for browser links. The CLI reads `JELLYFIN_API_KEY` or the file named by
`JELLYFIN_API_KEY_FILE` (the Compose default). Inside the Movies container,
run `torrential jellyfin status`, `torrential jellyfin users`, or
`torrential jellyfin libraries`. Each accepts `--json`.

### Parallel JJ workspaces

Run `make dev` from each workspace root, including fresh `jj workspace add`
checkouts. The resolved checkout path determines the Compose project, image
names, and browser hostnames. Docker assigns loopback ports, which can change
after container recreation. Use the printed `*.localhost` URLs in a browser
that supports them (e.g. Chrome) to keep session cookies separate across stacks.
Use `make down` before moving or forgetting a workspace.

The engine's SQLite database lives in a project-specific Docker volume at
`/data/state` so locking works on macOS. The app sees the ignored `.dev/data`
at `/data`, including `config/config.yaml`, `downloads/` and `libraries/`. This
single mount permits hardlinks. Jellyfin sees only `libraries/` at `/media`
read-only and writes to its own `.dev/jellyfin/` directories. The containers
use Docker's private project network. Keep these development services local.

Temporary playback storage is capped at 20 GiB by default. Active streams
and files held for library imports can exceed this eviction target. The
`plays.max` setting (default 20GiB) applies unless `DREWH_CACHE_BYTES`
overrides it. See [resource limits](docs/auth-testing.md#resource-limits).

## Local release rehearsal

See [Deploy and recover Drewh Movies](docs/deployment.md). Run `make phase-test
PHASE=10` for the cumulative media and browser tests followed by the optimized
release rehearsal. `make release-test` runs just the HTTPS and recovery checks.
Both use disposable stacks. The release build creates a versioned local image.

## Appbox

The [single-node Swarm stack](deploy/stack.yml) runs Movies, Jellyfin and
Caddy. [CI](.github/workflows/ci.yml) tests pull requests. On pushes to
`main`, [Publish Movies](.github/workflows/publish.yml) tests the same
revision and publishes the verified Linux amd64 image to
`ghcr.io/drew-harris/dhmovies`. Follow the [Appbox deployment plan](docs/appbox.md)
for first setup, image selection and the remaining rollout work.

See [pkg/README.md](pkg/README.md) for the Blood package layout and fixtures.

## License

MIT. See [LICENSE](LICENSE).
