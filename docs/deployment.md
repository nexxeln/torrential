# Deploy and recover Drewh Movies

For the live VPS, follow the [single-node Swarm plan](appbox.md).
The Compose commands below manage a separate installation with a different
SQLite volume. Never run Compose `up` or `restore` against the Swarm site.

The release rehearsal runs on loopback. It creates temporary credentials,
two test hostnames, a short-lived TLS certificate and a private Docker volume.
It doesn't publish images, install a system CA, or change the development
stack. Use Docker Compose 2.24+ or newer, OpenSSL 3, Python 3.10+, Make and
the development prerequisites. Run commands from the checkout as the
non-root account that will own the installation.

```sh
make release-test VERSION=0.1.0-rc1
```

The full matrix is `make dev` then `make phase-test PHASE=10` with Chrome
and `uv` installed. The first stack uses generated media and a private
tracker. The second uses the versioned, optimized image behind Caddy and
tests a migration from schema 15 to 16, a deliberately conflicting schema,
and recovery. The final TV check requires an actual client; follow
[Jellyfin imports](auth-testing.md#jellyfin-imports) on the intended network.

## Initialize a separate installation

Build on the target architecture. The image initializes the SQLite volume
with the building account's UID and GID. Keep that identity consistent across
upgrades. The image name printed by the build is local to this workspace.
Use a new, private directory outside the checkout on one Linux filesystem.
Keep this directory's absolute path stable: it determines the Compose project
and state volume name.

```sh
make release-image VERSION=0.1.0-rc1
SITE=/srv/drewh
python3 -B scripts/deploy.py "$SITE" init --image "$IMAGE" \
  --movies movies.example.org --tv tv.example.org --port 443 --private 9443
python3 -B scripts/deploy.py "$SITE" bootstrap
```

Set `IMAGE` to the printed tag. Bootstrap temporarily publishes only
Jellyfin on a random loopback port and completes its wizard, then removes
the port. Read `jellyfin-admin-password` privately, place the password in a
password manager, and change it after first sign-in. Remove the initial
password file after saving the new password. The shared API key stays in
`secrets/jellyfin-key`. Keep the directory and backups owner-only.

Install a certificate valid for **both** names in `tls/fullchain.pem`
and an unencrypted private key in `tls/key.pem` (mode 0600). Arrange
renewal and recreate the proxy after renewal. Review `release.env`:

- `MOVIES_HOST`, `TV_HOST`, and `HTTPS_PORT` match the origins written to
  `data/config/config.yaml`. Update both together when changing hosts.
- `HTTPS_BIND` defaults to `127.0.0.1`. Leave it there for rehearsal.
  `ADMIN_PORT` always binds to loopback. For private administration tunnel
  the configured HTTPS port on a separate client to this loopback port and
  resolve the same public names locally on that client. Preserve the original
  host, port and HTTPS origin. Avoid a wildcard or port-forward to the admin
  listener. Caddy terminates TLS, replaces proxy headers and connects to
  Movies on loopback in its network namespace. It omits access logs to keep
  credentials and media URLs out of logs.
- `JELLYFIN_CPUS` defaults to 2. Set [resource variables](auth-testing.md#resource-limits)
  in `limits.env`. Avoid placing secrets there. Only configure trusted
  indexes in `data/config/config.yaml`. Prowlarr is optional and has no
  service or published port in this release stack.

```sh
python3 -B scripts/deploy.py "$SITE" up
python3 -B scripts/deploy.py "$SITE" status
python3 -B scripts/deploy.py "$SITE" check
```

The proxy starts after account bootstrap. Core services have health checks,
bounded logs, read-only root filesystems, and a 60-second shutdown grace
period. Jellyfin reads only `data/libraries` as media. Its configuration
and cache are writable. Movies uses `data` for both playback sources and
hardlinks. Keep `/data/state` on the dedicated local Docker volume.
The implementation assumes a single Movies writer.

Before exposing any address, review the firewall, DNS, certificates,
Jellyfin's remote-access setting and proxy trust, tracker requirements and
the host's disk and CPU budget. Jellyfin's wizard starts with remote access
off. Its own authentication and permissions remain essential on its public
API. Keep administrative access on a private network. The release rehearsal
does not establish that any particular seedbox or TV supports this setup.

## Monitor and back up

`logs` prints container logs. The monitor checks available media space and
failed imports every minute. It emits JSON `alert` events and fails its
health check while the condition persists. Forward these to your monitoring
system; no external notification destination is configured. `check` runs
the same test once and exits nonzero on an alert. Inspect **Account** for
usage and **Library** for retry information. Administrative actions are
recorded in the Movies database's `audit_log`.

Schedule this command with the service account's timer during a quiet window:

```sh
python3 -B scripts/deploy.py "$SITE" backup
```

It stops the stack, checks and snapshots SQLite, archives Jellyfin's
configuration and databases, Movies configuration and integration secrets,
then restarts previously running services. The timestamped archive and its
checksum are under `backups/`. Treat a backup as privileged: it contains
credentials. Store encrypted copies off-host, retain multiple generations,
and check the exit status. Only restore trusted archives. The checksum
detects accidental damage. Back up `release.env`, `limits.env`, TLS material
and media separately. Use filesystem snapshots that preserve hardlinks;
the import journal checks device and inode identities. A host or disk
change can require manual reconciliation. The automated test restores
on the same filesystem with media in place.

## Upgrade, rollback and account recovery

1. Record the running image ID, back up, and keep that image available.
   Build a new version and run the full matrix on disposable data first.
2. `python3 -B scripts/deploy.py "$SITE" down` preserves volumes. Set
   `MOVIES_IMAGE` to the new version and run `up`. Check health, sign in,
   verify libraries, play a file, and review alerts.
3. If a migration fails, keep the services stopped. Save diagnostic logs.
   Revert the tag and any Jellyfin version change. Run
   `python3 -B scripts/deploy.py "$SITE" restore SNAPSHOT --replace-config`
   with the archive name before `.tar.gz`. This replaces configuration,
   databases and secrets. It invalidates Movies sessions and leaves the
   stack stopped for inspection. Retry from the trusted snapshot if interrupted.
   Review Jellyfin sessions and revoke old devices before admitting traffic.
   Run `up` and verify both accounts again.
4. If the integration key is lost, stop the stack and repeat `bootstrap`
   with `DREWH_JELLYFIN_PASSWORD` supplied privately to the process. Unset
   it afterward. If locked out, use Jellyfin's local password reset procedure
   for the original `drew` account. Never recreate the administrator by name:
   Movies binds to its immutable ID. Restore a known-good pair of databases if
   that identity has been deleted.

## Upstream updates

Review changes from `https://github.com/nexxeln/torrential` on a separate
branch or JJ workspace. Compare Blood sources and the pinned `vendor/btorrent`
commit, then port selected changes. Upstream schema history ends at 9 in
this fork. Append new steps to `movies_migrations()` and keep deployed
steps fixed. Refresh the embedded image with `python3 scripts/database_image.py`
using the pinned Blood compiler and LLVM 20. Run `make dev`, `make smoke`,
`make test`, `make auth-test`, `make isolation-test`, `make jellyfin-test`
and the Phase 10 matrix. Preserve the fork's disabled upstream updates,
account checks, and separate release image.
