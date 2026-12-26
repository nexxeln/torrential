# Appbox: single-node Docker Swarm

One [stack template](../deploy/stack.yml) runs Movies, Jellyfin and
[Caddy](../deploy/Caddyfile.swarm). Appbox forwards HTTPS to TCP 443 on
the node. Caddy handles the PROXY header and TLS, then routes by hostname:

```text
movies.drewh.net ─┐                  ┌─ movies:47919
                  ├─ Caddy :8443 ────┤
tv.drewh.net ─────┘                  └─ jellyfin:8096
```

Only Caddy publishes a port, using `mode: host` to preserve the gateway
address. Admin HTTPS uses a private Unix socket. Movies and Jellyfin share
the stack overlay and use one replica each, with stop-first updates.

**Status, 2026-12-26 UTC:** Both names resolve to Appbox and both certificate
chains verified on the VPS. Host Caddy still serves the Movies placeholder;
TV TLS is pending cutover. The VPS has 4 vCPUs, 7.8 GiB RAM and local ext4
under `/srv`. Docker, the production apps, publisher and updater are pending.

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

## Before the first deployment

1. **Publish from `main`.** Add `.github/workflows/movies.yml` to
   `drew-harris/dhmovies`. The inherited release workflows target upstream
   Torrential. Protect `main`, run tests on PRs and restrict `packages: write`
   to the trusted push job. Check out the pinned `vendor/btorrent` submodule.
   Run `make dev`, `make smoke`, `make test`, `make auth-test`,
   `make isolation-test`, `make jellyfin-test` and `make phase-test PHASE=10`
   on Linux amd64 with Docker, Chrome and `uv`. Phase 10 builds the optimized
   `release` target of `docker/dev.Dockerfile`. Publish that tested image using
   `GITHUB_TOKEN`, tagged `sha-<full commit>` and `main`. Serialize promotion,
   skip superseded runs and record the digest. Verify UID 1000 can write the
   bind mounts. Keep the image digest for rollback.
2. **Test the Swarm network.** Movies runs `engine run --server` so Caddy
   can reach it over the overlay. [`Peer.of_request`](../pkg/daemon/http.blood)
   currently accepts forwarded IPs only over loopback. Before opening access,
   implement and test trust restricted to Caddy so login limits distinguish
   clients and forged headers are ignored. Check Jellyfin proxy trust and
   remote access; the bootstrap wizard disables remote access. Verify the two
   services recover when Jellyfin starts last. Swarm has no Compose startup
   ordering.
3. **Prepare the node.** Install `docker.io` and `docker-compose-v2` on
   Ubuntu 26.04. Enable Docker and grant the site owner Docker access
   (root-equivalent). Run `docker swarm init --advertise-addr <VPS-private-IP>`
   once. Confirm the node is a ready manager and Docker subnets avoid the
   Appbox network. Keep Swarm management and overlay ports off the public
   network. Verify storage quota and retention with Appbox.
4. **Bootstrap once.** Use the existing [setup helper](../scripts/deploy.py)
   for `init` and `bootstrap` only. It requires a version tag for `init`.
   Use the SHA paired with `MOVIES_DIGEST`. Bootstrap runs a temporary
   loopback Jellyfin with Compose and removes it after creating the admin
   and API key. The stack reads the persistent files directly.

   ```bash
   export SITE=/srv/dhmovies/site
   export APPBOX_GATEWAY="$(ip -4 route show default | awk 'NR==1 {print $3}')"
   export CADDY_REPLICAS=0
   sudo install -d -m 0700 -o "$(id -u)" -g "$(id -g)" /srv/dhmovies
   python3 -B scripts/deploy.py "$SITE" init \
     --image "ghcr.io/drew-harris/dhmovies:sha-${SHA:?}" \
     --movies movies.drewh.net --tv tv.drewh.net
   python3 -B scripts/deploy.py "$SITE" bootstrap
   install -d -m 0700 "$SITE/admin" "$SITE/caddy"
   install -m 0600 deploy/Caddyfile.swarm "$SITE/caddy/Caddyfile"
   ```

   Keep `data/state`, downloads and libraries on local ext4 under the single
   `/data` mount. Jellyfin sees only `data/libraries` as read-only `/media`.
   Swarm consumes the exported variables above, not `release.env` or
   `limits.env`. Add any extra [resource limits](auth-testing.md#resource-limits)
   explicitly to the template. Leave application updates off.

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
3. Test TLS and both hostnames externally. Movies `/login` should serve the
   sign-in page, anonymous `/api/jobs` should return 401, and `/engine`,
   `/healthz` and `/api/admin/users` should return 404. TV `/health` should
   return `Healthy` and `/Auth/Keys` should return 404. Confirm the gateway
   address reaches Caddy unchanged; never broaden trust to all peers.
4. SSH TCP forwarding is disabled. Stream-local forwarding is enabled.
   Test private access from a workstation using your SSH alias:

   ```sh
   ssh -NT -L 127.0.0.1:19443:/srv/dhmovies/site/admin/https.sock appbox-movies
   ```

   In another terminal run `curl --connect-to movies.drewh.net:443:127.0.0.1:19443 https://movies.drewh.net/login`.
   For the admin browser, map both HTTPS names to the tunnel while retaining
   the original names, port 443 and Origin. Rotate the generated password,
   remove `jellyfin-admin-password` and test [two-user TV playback](auth-testing.md#jellyfin-imports).
5. Replace the old renewal timer with a timer that runs `caddy reload --force
   --config /etc/caddy/Caddyfile` inside the current Caddy task after
   certificate changes. Test renewal and reboot before uninstalling host Caddy.

## Automatic updates and recovery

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
