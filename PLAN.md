# Drewh Movies implementation plan

**Drewh Movies** is a multi-user fork of Torrential for a remote Linux seedbox.
Users can stream immediately or download a movie to a private Jellyfin library
and watch it on a TV. Administrators manage accounts, downloads, and storage
through Drewh Movies. This plan uses `torrential` for existing technical names.

## Design decisions

- Use Docker Compose for development and release rehearsals. Deploy Movies,
  Jellyfin and Caddy together on single-node Docker Swarm on Appbox.
- Use Jellyfin as the authentication authority. Torrential stores no user passwords.
  Users enter the same credentials in both apps. Each app issues its own sessions;
  automatic browser single sign-on is outside the initial scope.
- Link local accounts to immutable Jellyfin user IDs. Keep Torrential roles, sessions,
  preferences, and application data local. A Jellyfin account alone grants no
  Torrential access.
- Allow administrators to create accounts. Add invitations if needed. Keep public
  registration closed.
- Share physical torrent jobs across users. Track each user's requests at file level.
- Give each user private Jellyfin libraries. Hardlink verified files into those
  libraries and mount the media read-only in Jellyfin.
- Keep streaming, bookmarking, and permanent downloads separate. Support movie
  imports first, then TV series.
- Extend the Blood implementation under `pkg/`. Keep changes to the torrent
  engine small to simplify upstream merges.

## Roadmap

| Phase | Deliverable | Complexity |
| --- | --- | --- |
| 1 | Fork and deployment infrastructure | Medium |
| 2 | Jellyfin API client | Medium |
| 3 | Authentication and sessions | High |
| 4 | Multi-user data isolation | Very high |
| 5 | User provisioning and administration | High |
| 6 | Persistent downloads and shared ownership | Very high |
| 7 | Jellyfin movie imports | High |
| 8 | Library management and cleanup | High |
| 9 | Resource management and quotas | Medium–high |
| 10 | Production hardening and deployment | Medium–high |

**Milestones:** Two independent users after phase 5; private TV playback after
phase 7; production deployment after phase 10. Keep development services private
until authentication and isolation have been verified.

## Phase 1 — Fork and deployment infrastructure

**Goal:** Run a reproducible build of the fork alongside Jellyfin.

- [x] Set up the upstream Git remote.
- [x] Document how to [incorporate upstream changes](docs/deployment.md#upstream-updates).
- [x] Choose the product name: **Drewh Movies**.
- [x] Apply initial Drewh Movies branding to the UI and documentation.
- [x] Disable upstream automatic updates.
- [x] Provide a fork-specific release image, setup and deployment commands.
      Keep the original installer documentation labeled as historical reference.
- [x] Establish a baseline with the existing Blood tests. Use `blood guide` for the
      language and `pkg/README.md` for project build and test instructions.
- [x] Build the Blood binary and embedded web assets from source using
      `docker/Dockerfile`. Its `release` target builds the optimized image.
- [x] Create a development Compose stack with persistent configuration, private
      networking, Jellyfin, and optional Prowlarr using existing Torznab support.
- [x] Give Drewh Movies one parent mount for downloads and libraries. Separate bind
      mounts can prevent hardlinks even on the same host filesystem.
- [x] Disable SSDP discovery in the development stack and avoid host networking.
- [x] Hide LAN casting controls when discovery has no TVs in seedbox mode.
- [x] Establish a separate migration history for fork-specific schema changes.
      Upstream currently uses an ordered migration list and SQLite `user_version`.

### Parallel development with JJ workspaces

Each agent must be able to build, run, test, and tear down the full Compose
stack from its own JJ workspace (worktree) without coordinating with other agents.

- [x] Provide one documented startup command that works from a fresh `jj workspace add`.
      Bootstrap dependencies, including `vendor/btorrent`, and generate local
      development configuration without relying on files from the default workspace.
- [x] Derive a unique Compose project name from the workspace path. Scope containers,
      networks, volumes, build outputs, and image tags to that project. Build from
      the current workspace's source.
- [x] Let Docker allocate available loopback ports and print the resulting service
      URLs. Use Compose service names internally so agents never edit ports by hand.
- [x] Keep generated secrets, configuration, databases, downloads, and libraries
      private to each workspace and out of version control. Preserve the common
      parent mount for hardlinks within each stack.
- [x] Document workspace-specific status, logs, tests, stop, and reset commands.
      Preserve data on stop and limit destructive resets to the current project.

Development layout within each workspace (see [README.md](README.md)):

```text
.dev/
├── jellyfin/
├── prowlarr/
└── data/
    ├── config/
    ├── downloads/
    └── libraries/
```

Mount `.dev/data` at `/data` in Drewh Movies and `.dev/data/libraries` at `/media:ro`
in Jellyfin. Persist Jellyfin's writable configuration separately. Use a project
volume for `/data/state` so SQLite runs on a local Linux filesystem.

**Starting points:** `docker/Dockerfile`, `scripts/release.py`, `pkg/daemon/config.blood`,
`pkg/daemon/update_release.blood`, `pkg/daemon/exposure.blood`, `pkg/daemon/db.blood`.

**Acceptance:** Start two fresh JJ workspaces concurrently without manual edits.
Verify that each serves its own build, reaches its own Jellyfin instance, supports
search and playback, and retains state across container recreation. Create a user
and hardlink a test file in one stack; neither should appear in the other. Rebuild,
then reset one stack while the other continues serving requests with its data intact.
Verify that the fork cannot update itself to an upstream release.

## Phase 2 — Jellyfin API client

**Goal:** Isolate Jellyfin communication in a reusable `pkg/jellyfin/` package.

- [x] Pin a Jellyfin version and verify its API contract against a running instance.
- [x] Configure the internal URL, public URL, API key source, and library path as
      seen by Jellyfin.
- [x] Implement health checks, timeouts, error handling, and credential redaction.
- [x] Separate privileged API key operations from user authentication. Keep the
      integration key on the server.
- [x] Implement authentication, temporary session logout, user lookup, creation,
      disabling, deletion, password changes, and session revocation.
- [x] Implement user policy updates that preserve unrelated settings.
- [x] Implement library creation, lookup, removal, permission assignment, media
      refresh, and item lookup.
- [x] Run integration tests against the pinned version with `make jellyfin-test`.
- [x] Provide a fake Jellyfin client for provisioning and credential recovery tests.
- [x] Add CLI diagnostics: `torrential jellyfin status`, `users`, and `libraries`.

Configuration:

```yaml
jellyfin:
  url: http://jellyfin:8096
  public_url: https://tv.example.com
  api_key_env: JELLYFIN_API_KEY
  library_path: /media
```

**Acceptance:** Authenticate a test user, create a private library, verify its
permissions with a second account, and confirm that outages produce useful errors
without exposing credentials in logs or responses.

## Phase 3 — Authentication and sessions

**Goal:** Replace pairing-based web access with Jellyfin-backed accounts and
local Torrential sessions. Keep access admin-only until phase 4 passes.

- [x] Add `pkg/auth/` for identities, users, roles, sessions, and permissions.
- [x] Add `users`, `sessions`, and `audit_log` tables. Enforce unique Jellyfin IDs
      and store only hashes of local session tokens.
- [x] Add `torrential admin bootstrap <username>` to link an existing Jellyfin
      account to the initial local administrator.
- [x] Authenticate through Jellyfin, look up the enabled local account by Jellyfin
      ID, issue a local session, and end the temporary Jellyfin session.
- [x] Implement secure HTTP-only cookies, expiration, logout, revocation, login
      rate limiting, and CSRF protection.
- [x] Route password changes through Jellyfin and revoke other Torrential sessions.
- [x] Reconcile disabled and deleted Jellyfin accounts. Define a maximum age for
      cached account status and a reauthentication policy for external password changes.
- [x] During Jellyfin outages, block new logins and allow existing sessions only
      within the configured validity window.
- [x] Retire legacy pairing tokens and UI. Remove implicit local-machine trust from
      web routes and restrict `/engine` RPC to trusted administration.
- [x] Build login, account, password change, session management, and logout screens.
      Handle expired sessions in the web app.

Sessions expire after 24 hours, including after external password changes.
Recheck account status on demand after 60 seconds. During outages, block
access after five minutes since the last successful check. See the
[manual testing guide](docs/auth-testing.md).

Endpoints:

| Method | Path |
| --- | --- |
| POST | `/api/auth/login` |
| POST | `/api/auth/logout` |
| GET | `/api/auth/me` |
| POST | `/api/auth/password` |
| GET | `/api/auth/sessions` |
| POST | `/api/auth/sessions/revoke` |

**Starting points:** `pkg/daemon/devices.blood`, `http_answer.blood`,
`http_connection.blood`, `web_devices.blood`, `server.blood`, and `pkg/web/`.

**Acceptance:** The bootstrapped admin can log in with Jellyfin credentials.
Sessions survive restarts, logout invalidates access, and anonymous requests,
legacy tokens, and unprovisioned Jellyfin accounts cannot access protected data.

## Phase 4 — Multi-user data isolation

**Goal:** Enforce ownership throughout the daemon before admitting regular users.

- [x] Pass a verified user ID, session ID, and role through authenticated operations.
      Enforce permissions in the daemon, including operations reached outside `/api/`.
- [x] Scope watch progress, playback history, saved titles, preferences, active
      streams, and browser storage to the current user.
- [x] Introduce `user_downloads` keyed by user, job, and file index. Keep physical
      jobs shared. Define how existing single-user data is assigned during migration.
- [x] Audit every route, including alternate download references, direct files,
      HTTP range requests, transcoding, subtitles, thumbnails, and file metadata.
- [x] Filter both the initial download event snapshot and subsequent updates.
- [x] Revoke active streams and event subscriptions when access changes.
- [x] Clear account-specific browser state on logout and account switches.

**Migration:** Schema versions 11–12 retain the original shelf and configuration
for the first administrator and trusted local CLI. Other accounts start empty.
Existing jobs remain accessible to administrators. A regular user gains access
to a video and its subtitles through playback of a search or title result.
Search results authorize new requests for 30 minutes in the session that found
them. Removing a request releases that user's claims on the job. Only the
administrator can remove the physical job. Automatic eviction skips held jobs.

See [isolation tests](docs/auth-testing.md#testing-isolation) for disposable
account setup, API coverage and the Chrome account-switch check.

| Operation | Regular user | Administrator |
| --- | --- | --- |
| Search | Allowed | Allowed |
| List downloads or stream files | Own | All |
| View watch history | Own | Own by default |
| Remove a download | Own request | All requests |
| Manage shared physical jobs | Restricted | Allowed |
| Manage users, indexers, or server settings | Denied | Allowed |

**Starting points:** `pkg/daemon/db.blood`, `shelf.blood`, `web.blood`,
`web_watch.blood`, `web_play.blood`, `downloads.blood`, `http_file.blood`,
`store.blood`, and `pkg/web/storage.blood`.

**Acceptance:** With Alice and Bob as test accounts, verify that Bob cannot see
Alice's history, bookmarks, events, or downloads, even with a known job ID. Bob
cannot stream, pause, or remove her files. Switching users in one browser exposes
no previous account data. Both users can independently hold access to a shared file.

## Phase 5 — User provisioning and administration

**Goal:** Manage accounts and private Jellyfin libraries through Torrential.

Persist provisioning progress so interrupted steps can resume safely:

1. Reserve a local account in a pending state.
2. Create a restricted, non-admin Jellyfin user and record its immutable ID.
3. Create media directories using the immutable local user ID.
4. Create private movie and TV libraries using paths inside the Jellyfin container.
5. Disable access to all libraries by default and explicitly grant only the new
   user's library IDs. Disable media deletion in Jellyfin.
6. Verify permissions and activate the account.

- [x] Verify that new accounts cannot access existing libraries during provisioning
      and that existing users do not gain access when a new library is created.
- [x] Make retries safe after partial failures. Never persist a password for retry;
      request fresh credentials if an unfinished step needs them.
- [x] Build admin pages for users, role display, passwords, sessions, and integration health.
      Promotion is out of scope. Block and report non-admin Jellyfin accounts
      with access to all folders before creating any private library.
- [x] Support disabling and enabling accounts across both services, revoking
      sessions, and reconciling missing resources.
- [x] Protect the last administrator. Separate disabling an account from permanent
      deletion, and preserve shared media during deletion.
- [ ] Optionally support expiring, single-use invitations so users can choose their
      own initial passwords.

**Milestone 1 — Multi-user Torrential:** An administrator can provision Alice and
Bob entirely through Torrential. Each can log into both applications with the same
credentials, see only their own libraries, and be independently disabled.

## Phase 6 — Persistent downloads and shared ownership

**Goal:** Allow permanent downloads to finish even after the browser closes.

| Intent | Download behavior | Retention |
| --- | --- | --- |
| Stream | Prioritize playback | Existing temporary cache |
| Library | Download selected files to completion | Persistent |
| Stream and save | Prioritize playback, then finish | Persistent |

- [x] Persist download intent and restore active requests after restart.
- [x] Exempt persistent requests from playback inactivity pauses and cache eviction.
      Existing behavior is in `pkg/daemon/owner_plays.blood`.
- [x] Promote a temporary stream to a library download without fetching it again.
- [x] Reuse active or completed torrent jobs. Combine required file selections
      across users and track verification and completion per file.
- [x] Allow independent cancellations and removal. Keep jobs running while other
      users need them. Reserve physical job controls for administrators.
- [x] Distinguish **Play** (stream), **Download** (add to Jellyfin), and **Save**
      (bookmark) in the UI.

**Starting points:** `pkg/daemon/owner_engine.blood`, `downloads.blood`,
`admission.blood`, `selection.blood`, `web_play.blood`, `pkg/core/job.blood`,
and `pkg/torrents/`.

**Acceptance:** A download finishes after browser closure and daemon restart.
Two users requesting the same release share one job. Cancelling one request
preserves the other user's selected files. Temporary playback still works.

## Phase 7 — Jellyfin movie imports

**Goal:** Publish completed movies to the requesting users' Jellyfin libraries.

Add `pkg/library/` for imports, naming, paths, hardlinks, metadata, and reconciliation.

```text
/data/
├── downloads/<infohash>/Original.Release.Name.mkv
└── libraries/
    ├── <alice-id>/movies/Interstellar (2014)/Interstellar (2014).mkv
    └── <bob-id>/movies/Interstellar (2014)/Interstellar (2014).mkv
```

All three filenames can refer to one inode. Jellyfin sees the library paths under
`/media`. It has no need to read the original torrent directory.

- [x] Validate hardlink support at startup using the configured source and destination.
- [x] Persist import progress: requested → downloading → verified → organizing →
      hardlinked → scanning → available. Record failures and support retries.
- [x] Publish only completed, verified files. Resolve title, year, and provider ID
      where available using existing title metadata (the catalog supplies IMDb IDs).
- [x] Generate Jellyfin-compatible names, sanitize paths, enforce directory
      boundaries, and avoid overwriting unrelated files.
- [x] Create and track movie and subtitle hardlinks. Make retries idempotent.
- [x] Request a Jellyfin refresh and verify that the intended user can see the
      recognized movie before marking it available.
- [x] Resume failed or interrupted imports after restart or Jellyfin downtime.
- [x] Display import progress, retry controls, and an **Open in Jellyfin** action.

**Milestone 2 — Private testing MVP:** Alice downloads a movie and plays it on
her TV through Jellyfin. Bob cannot see it until he requests it himself. Both
accounts can then play it, and the video occupies disk space only once.

## Phase 8 — Library management and cleanup

**Goal:** Keep files, ownership records, and Jellyfin libraries consistent.

- [x] Build a downloaded library view with status, usage, removal, cancellation,
      failed import retries, and release replacement.
- [x] Remove only the requesting user's links and ownership records. Preserve
      other users' media and active playback.
- [x] Retain the source while required by another request or seeding policy.
      Delete eligible unreferenced files and account for filesystem Trash behavior.
- [x] Reconcile missing source files, broken or missing imports, orphaned links,
      database records, and Jellyfin resources.
- [x] Make account deletion and cleanup resumable. Add an administrative dry run.

`make phase-test PHASE=8` exercises removal and recovery with generated
media. See [removal and recovery](docs/auth-testing.md#removal-and-recovery)
for the retention period and the handling of files that have changed identity.

**Acceptance:** For a shared 10 GB movie, deleting Alice's library entry leaves
Bob's copy playable. After Bob removes his entry and seeding requirements are
met, cleanup releases the space. Interrupting cleanup and restarting is safe.

## Phase 9 — Resource management and quotas

**Goal:** Keep multiple users within the seedbox's storage, bandwidth, and CPU limits.

- [x] Track logical storage per user and actual physical storage globally. Charge
      each user the full size of their library so another user's removal cannot
      unexpectedly increase their quota usage.
- [x] Reserve space for pending downloads. Enforce user quotas, maximum download
      sizes, and a minimum free disk reserve before admission.
- [x] Add per-user and global download concurrency limits, queueing, bandwidth
      controls, stream limits, and a temporary playback cache budget.
- [x] Assign video conversion to Movies or Jellyfin for managed accounts.
- [x] Configure cleanup, download permissions, and hash-only magnet access.
      Keep uploads disabled and reject user-supplied torrent URLs.
- [x] Add admin dashboards for storage, downloads, activity, and per-user usage.

`make phase-test PHASE=9` checks [resource limits](docs/auth-testing.md#resource-limits)
with small generated files, including concurrent requests and restart recovery.

**Acceptance:** Two users sharing one 10 GB video each see 10 GB of logical
usage while the server counts 10 GB of physical media. Concurrent requests
cannot exhaust reserved disk capacity or bypass configured limits.

## Phase 10 — Production hardening and deployment

**Goal:** Operate the stack securely and recoverably on the remote seedbox.

The current scope is a [local release rehearsal](docs/deployment.md).
`make phase-test PHASE=10` runs all media scenarios, builds a versioned
image and exercises the HTTPS deployment with temporary certificates.
The [Appbox deployment checklist](docs/appbox.md) tracks registry publication,
automatic updates, remote rollout and physical TV playback.

### Security

- [x] Put Torrential and Jellyfin behind HTTPS using a reverse proxy. Enforce
      admin roles on the same HTTPS sites. Keep Prowlarr, initial setup,
      engine RPC and service traffic private.
- [x] Verify trusted proxy handling, cookie settings, authorization, session
      revocation, and credential redaction in the deployed configuration.
- [x] Restrict user-supplied network destinations and validate filesystem boundaries.
- [x] Run containers as non-root users, verify read-only Jellyfin media access,
      and audit administrative operations.

### Reliability and release

- [x] Automate consistent SQLite and Jellyfin configuration backups. Test restores.
- [x] Add health checks, graceful shutdown, structured logs, disk monitoring,
      and alerts for failed imports.
- [x] Test upgrades, migration failures, and recovery from backups.
- [x] Build and verify a versioned local image.
- [x] Add GitHub Actions for testing and publishing the fork's release image.
- [ ] Verify the first GHCR publication and pull it from Appbox.
- [x] Document environment variables, initial setup, upgrades, and admin recovery.
- [ ] Deploy to the seedbox and verify remote playback on a physical TV client.

### End-to-end test matrix

Use a repeatable environment with two users and controlled test media.

- [x] Both users request the same file, then one removes it.
- [x] Jellyfin goes offline during import or restarts during provisioning.
- [x] Torrential restarts during a download or cleanup.
- [x] Available disk space falls below the configured reserve.
- [x] An account is disabled during playback or deleted during a download.
- [x] A user changes their password directly through Jellyfin.
- [x] A migration fails and the previous working state is restored.

**Milestone 3 — Production release:** Verify the full flow from account creation
through TV playback, removal, and recovery on the deployed stack.

## Deferred enhancements

- Optional peer uploads and configurable seeding requirements after seedbox selection.
- TV season packs, episode mapping, specials, and automated episode acquisition.
- Bidirectional watch history synchronization. Keep playback histories independent
  for the initial release.
- Browser single sign-on and external identity providers.
- Automatic quality upgrades and release replacement policies.
- Jellyfin webhooks, advanced Prowlarr management, analytics, and multiple
  Jellyfin servers.
