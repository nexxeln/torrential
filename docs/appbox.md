# Appbox: single-node Docker Swarm

## Handoff · 2026-12-26

**The release image is published. Appbox still serves a placeholder.**
Start with [proxy trust and a disposable Swarm test](#1-fix-and-test-proxy-trust).
Leave host Caddy running until the private deployment passes its checks and
the owner approves cutover.

| Area | Verified | Still open |
| --- | --- | --- |
| Repository | Local `main` and [GitHub `main`](https://github.com/drew-harris/dhmovies/commit/59efe00169b9ebdc57fef034aa69feab81ce2445) matched at `59efe00` (`mega removal`). | `main` was unprotected. Require PR CI before enabling automatic rollout. |
| Release | Two successful **Publish Movies** runs. From Appbox, anonymous GHCR requests returned the manifest and image config. | Pull all layers on Appbox and run a release containing the proxy fix. |
| VPS | Ubuntu 26.04 LTS, 4 vCPUs, 7.8 GiB RAM. `/srv` was empty. | Docker is absent. No Swarm, site, production accounts, updater or Swarm backups exist. |
| Public edge | Both names resolve to Appbox. HTTP redirects to HTTPS. Movies returns the host Caddy placeholder (200). | TV TLS handshake fails because host Caddy only serves Movies. Both Appbox certificates are already on disk and match their names. |
| Testing | Local Compose passed. The initial Swarm template rendered, a disposable zero-replica stack deployed, and Caddy routed to mock backends. | Run real tasks together, verify admin roles over HTTPS, test recovery and verify remote playback on a physical TV. |

### Decisions to preserve

- Two targets: [local Compose development](../README.md#local-development)
  and one Swarm manager on Appbox. Keep the [Compose release rehearsal](deployment.md)
  until Swarm covers its checks. Phase 10 checkmarks in [PLAN.md](../PLAN.md#phase-10--production-hardening-and-deployment)
  describe that rehearsal. Compose also handles the one-time Jellyfin wizard.
- The fork now builds the Blood app, embedded web UI and `vendor/btorrent`
  from [one Dockerfile](../docker/Dockerfile). The old Rust/React trees,
  installers, NAS templates and upstream release jobs were removed. The
  [fixtures](../pkg/README.md) moved to `tests/fixtures/`. Keep in-app
  upstream updates off.
- GitHub tests and publishes. Appbox will pull by digest and run the same
  [stack command](#render-and-deploy) for installs and updates. Keep the
  reviewed template and Caddyfile on the node. No SSH key in Actions.
- **Admin access uses the normal HTTPS sites.** Sign in to Movies and open
  **Account**, or sign in to Jellyfin and open **Dashboard**. Each application
  enforces its own administrator role. No SSH forwarding, separate listener
  or browser DNS overrides. This decision postdates `59efe00`; use the
  updated proxy configuration and tests when preparing the deployment.

### Last verified image

The [first run](https://github.com/drew-harris/dhmovies/actions/runs/51907929593)
and [latest verified run](https://github.com/drew-harris/dhmovies/actions/runs/51909491777)
both passed. [CI](../.github/workflows/ci.yml) runs on pull requests and is
called by [Publish Movies](../.github/workflows/publish.yml) on pushes to
`main`. CI exports the exact tested release image. Only the fork's publish
job has package write access. It pushes `sha-<full commit>` and promotes
that image to `main` if the commit is still the branch head.

Both tags resolved to this digest from Appbox. The Linux amd64 image config
confirmed the revision and version `0.1.0-main.2.1`. This is a reference for
reproducing the check; **select a new tested pair after the proxy fix**.

```bash
export SHA=59efe00169b9ebdc57fef034aa69feab81ce2445
export MOVIES_DIGEST=sha256:7af2b092351dee8e1a04f9a1892d21122f5c2088db6ad70b9ba2fb6cfc9f453f
```

Before the admin routing change, local validation passed `make dev`,
`make smoke`, `make test` (1,517 passed,
46 skipped), `make auth-test`, `make isolation-test`, `make jellyfin-test`
and `make phase-test PHASE=10 VERSION=0.1.0-cleanup`. The last command
covered browser provisioning, shared media, playback, limits, HTTPS,
migration failure, backup and restore. CI passed the same stages on amd64.
Run the builds sequentially on memory-constrained machines.

### Verified locally since publication

The Swarm template and Compose rehearsal now use one HTTPS listener.
`make dev`, `make smoke`, `make auth-test`, `make jellyfin-test` and
`make release-test VERSION=0.1.0-admin` passed with this change. The
rehearsal checked [admin roles](#https-authorization-checks) against both
real applications and exercised backup and recovery. Jellyfin 10.11.8
logged a session token on logout at Information level. Keep the
`SessionManager` override at Warning; the test checks both container and
persistent Jellyfin logs for credentials.

The updated Swarm template rendered with Caddy at zero and one replica.
An isolated Caddy 2.11.9 test with a simulated PROXY header and mock
backends verified TLS, admin routing, replacement of client-supplied
forwarding headers and blocking of setup, engine and health routes.
The real Swarm overlay and Appbox gateway still need the checks below.

## Target architecture

One [stack template](../deploy/stack.yml) runs Movies, Jellyfin and
[Caddy](../deploy/Caddyfile.swarm). Appbox forwards HTTPS to TCP 443 on
the node. Caddy handles the PROXY header and TLS, then routes by hostname:

```text
movies.drewh.net ─┐                  ┌─ movies:47919
                  ├─ Caddy :8443 ────┤
tv.drewh.net ─────┘                  └─ jellyfin:8096
```

Only Caddy publishes a port, using `mode: host` to preserve the gateway
address. Movies and Jellyfin share the stack overlay and use one replica
each, with stop-first updates. Caddy blocks the Jellyfin setup wizard,
Movies engine RPC, internal health checks, casting, ffmpeg and pairing.
It passes admin requests to the applications for authorization.

Appbox manages the certificates. The existing host Caddy 2.11.9 uses
`/etc/caddy/Caddyfile` and a read-only bind for the Movies domain via
`/etc/systemd/system/caddy.service.d/appbox.conf`. The active daily
`caddy-appbox-reload.timer` reloads **host** Caddy. Swarm mounts each
domain directory directly, read-only. Keep the provider's renewal mechanism.
Only the Appbox gateway may supply PROXY headers on the public listener.

## Before the first deployment

### 1. Fix and test proxy trust

The Compose rehearsal shares Movies' network namespace with Caddy, so
the upstream connection comes from loopback. Swarm Caddy connects over
the overlay to `engine run --server`. [`Peer.of_request`](../pkg/daemon/http.blood)
ignores `X-Forwarded-For` for network peers. [Login throttling](../pkg/daemon/http_auth.blood)
uses `c.peer.ip()`, so different clients could share one attempt budget.

- Extend the [HTTP tests](../pkg/daemon/http_tests.blood) and implement a
  trust boundary specific to Caddy. The Appbox gateway is the peer of
  **Caddy**; Movies sees a different peer. Verify the actual source address
  after task replacement. Never trust arbitrary overlay peers or give a
  forwarded request local CLI privileges.
- Run the three real services on a disposable Swarm before exposing Appbox.
  Prove two client addresses have independent login limits, spoofed forwarding
  headers are ignored, and direct untrusted requests cannot impersonate Caddy.
  Repeat the [HTTPS authorization checks](#https-authorization-checks).
- Verify Jellyfin's known proxies and remote access for the intended users.
  The [wizard](../scripts/jellyfin.py) disables remote access and automatic
  port mapping. Test recovery with Jellyfin starting last; Swarm has no
  Compose startup ordering.

### 2. Prepare Appbox and verify the pull

Use the owner's Appbox SSH connection details over IPv4 for host maintenance.
Keep credentials, private keys, site files and backups out of this public
repository.

1. Confirm storage quota and retention with Appbox. `/srv` is local ext4;
   `/home/appbox` and `/APPBOX_DATA` are virtiofs. Keep SQLite and media
   under `/srv/dhmovies/site`. Check hardlinks and read-only media access.
2. Install `docker.io` and `docker-compose-v2`, enable Docker and arrange
   Docker access for the site owner (root-equivalent). Check Docker subnets
   for overlap with the Appbox network and keep Swarm management and overlay
   ports private. Run `docker swarm init --advertise-addr <VPS-private-IP>`
   once on the fresh node. Confirm `docker node ls` shows a ready manager.
3. Use a reviewed checkout. Export `SHA` and `MOVIES_DIGEST` from the same
   successful publish run (full commit and job summary). On Appbox:

   ```bash
   image="ghcr.io/drew-harris/dhmovies@${MOVIES_DIGEST:?}"
   docker pull "$image"
   test "$(docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$image")" = "${SHA:?}"
   ```

   The verified image defaulted to the CI runner's `1001:1001`. The stack
   overrides it to the Appbox owner's `1000:1000`. Check the running tasks
   can write their bind mounts and Caddy can read both certificate pairs.

### 3. Bootstrap once

Use [scripts/deploy.py](../scripts/deploy.py) **only for `init` and
`bootstrap`** on a fresh site as the non-root owner. `init` requires a
version tag. The stack itself uses the paired digest. Bootstrap runs a
temporary loopback Jellyfin with Compose, creates `drew` and the API key,
then removes the temporary container. Never use Compose `up`, `backup`
or `restore` on this Swarm site: Compose uses a different SQLite volume.

```bash
export SITE=/srv/dhmovies/site
export APPBOX_GATEWAY="$(ip -4 route show default | awk 'NR==1 {print $3}')"
export CADDY_REPLICAS=0
sudo install -d -m 0700 -o "$(id -u)" -g "$(id -g)" /srv/dhmovies
python3 -B scripts/deploy.py "$SITE" init \
  --image "ghcr.io/drew-harris/dhmovies:sha-${SHA:?}" \
  --movies movies.drewh.net --tv tv.drewh.net
python3 -B scripts/deploy.py "$SITE" bootstrap
install -d -m 0700 "$SITE/caddy"
install -m 0600 deploy/Caddyfile.swarm "$SITE/caddy/Caddyfile"
```

Verify the gateway matches the trusted sender in the live host Caddyfile.
Keep `data/state`, downloads and libraries under the single `/data` mount.
Jellyfin sees only `data/libraries` as read-only `/media`. Swarm ignores
`release.env` and `limits.env`. Add any extra
[resource limits](auth-testing.md#resource-limits) explicitly to the template.

## Render and deploy

Run from the reviewed checkout on the Swarm manager. Supply the following
as exported environment variables; `docker stack config` does not load a
Compose `.env` automatically. Keep credentials out of the rendered YAML.

| Variable | Value |
| --- | --- |
| `SITE` | `/srv/dhmovies/site`, owned by UID:GID `1000:1000` |
| `APPBOX_GATEWAY` | IPv4 of the Appbox PROXY sender. Verify against the VPS default gateway before trusting it. |
| `MOVIES_DIGEST` | `sha256:` plus the 64 hex digits published for the tested `ghcr.io/drew-harris/dhmovies` image |
| `CADDY_REPLICAS` | `0` for bootstrap, `1` at cutover and for every normal update |

The same Bash pipeline drives the first install and updates:

```bash
set -euo pipefail
docker stack config -c deploy/stack.yml | docker stack deploy -c - dhmovies
docker stack services dhmovies
docker stack ps --no-trunc dhmovies
```

Use `docker stack config -c deploy/stack.yml` alone to preview. For a private
GHCR package, log in with a read-only token and add `--with-registry-auth`
to `stack deploy`. Deployment returns before tasks finish starting. Check
replicas, actual container health and HTTPS before recording success.

## Cut over from host Caddy

1. Run the pipeline with `CADDY_REPLICAS=0`. When both apps are healthy,
   link the original `drew` account by Jellyfin ID:

   ```bash
   movies=$(docker ps -q --filter label=com.docker.swarm.service.name=dhmovies_movies)
   docker exec "$movies" torrential jellyfin status
   docker exec "$movies" torrential admin bootstrap drew
   ```

2. Check the Appbox certificate mounts under `/etc/ssl/domains/`. Save the
   host Caddyfile and systemd drop-in. Stop and disable `caddy-appbox-reload.timer`
   and `caddy.service` to free 443. Set `export CADDY_REPLICAS=1` and run
   the same pipeline. On failure scale `dhmovies_caddy` to zero, wait for
   443 to be free and restart the host service and timer.
3. Test TLS and both hostnames externally. Confirm the gateway address reaches
   Caddy unchanged. Run the authorization checks below. Restore host Caddy
   immediately if an unauthorized request succeeds.
4. Rotate the generated administrator password, remove
   `$SITE/jellyfin-admin-password` and test [two-user TV playback](auth-testing.md#jellyfin-imports).
5. Replace the old renewal timer with a timer that runs `caddy reload --force
   --config /etc/caddy/Caddyfile` inside the current Caddy task after
   certificate changes. Test renewal and reboot before uninstalling host Caddy.

### HTTPS authorization checks

Run [the release rehearsal](../scripts/test_release.py) locally, then repeat
these checks through the real Swarm proxy with separate accounts. Check the
API responses directly; hiding a menu is insufficient.

| Request | Anonymous | Member | Administrator |
| --- | --- | --- | --- |
| Movies `GET /api/admin/users` | 401 | 403 | 200 |
| Movies `POST /api/admin/users` with correct Origin and valid action | 401 | 403 | 200 |
| Jellyfin `GET /Auth/Keys` | 401 | 403 | 200 |

- Movies `/login` loads, anonymous `/api/jobs` returns 401, and `/engine`
  and `/healthz` return 404. Jellyfin `/health` returns `Healthy` and
  `/Startup/Configuration` returns 404. Keep credentials and API responses
  containing keys out of logs.
- Verify secure, HttpOnly, SameSite=Strict Movies cookies, rejection of
  cross-origin admin writes (403), and immediate rejection of revoked
  sessions (401). Check that a member cannot preview another user's
  cleanup. Verify **Account** and **Dashboard** work for the administrator.

## Automatic updates and recovery

**Planned.** The current stack has three services. The Compose monitor and
maintenance jobs do not run in Swarm. Establish a manual backup and tested
restore before automating updates.

- Add a five-minute systemd timer on Appbox. Swarm does not watch GHCR tags.
  Resolve `:main` to a digest, verify the publisher and revision, and skip
  unchanged or previously failed digests. Keep the deployed template on the
  VPS; review changes to it and the Caddyfile separately. GitHub needs no
  server SSH key.
- Under one lock, pre-pull the candidate, keep the previous rendered plan
  and take an offline backup. Adapt [`deploy/ops.py`](../deploy/ops.py) to
  use `$SITE/data/state` for `/state` and the existing configuration,
  Jellyfin, secrets and backups directories. Scale both writers down and
  wait for exit before copying databases. Compose's named state volume is
  unrelated. Back up media separately with hardlinks preserved.
- Export the new digest and run the pipeline with `CADDY_REPLICAS=1`.
  Check health, Jellyfin access, disk space and failed imports (the latter
  via `/healthz/imports` inside Movies). Notify on failure. Test that one
  push updates the running digest and the next timer tick does nothing.
- If an upgrade fails, pause the timer. Swarm rollback cannot undo a database
  migration. Keep writers stopped, restore the matching backup if needed,
  then redeploy the saved YAML with `docker stack deploy -c - dhmovies < previous.yml`.
  Rehearse recovery on disposable data before enabling unattended updates.
