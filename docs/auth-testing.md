# Test Drewh Movies sign-in

Run commands from the workspace root with Docker running. Keep this stack on
loopback. Use a fresh workspace for destructive tests. **`make reset CONFIRM=1`
deletes downloads, accounts and state.** You do not need it for these checks.

## 1. Start the stack and sign in

```sh
make dev
make status
cat .dev/jellyfin-admin-password
```

Use the **Drewh Movies** URL printed by `make status`. The separate Jellyfin
URL is for managing the media server. Use the printed hostnames consistently,
since browser cookies follow hostnames. The file contains only the initial
password. If you have changed it, use your current Jellyfin password.

1. Open a private window. Visit `/` and `/downloads`. Both should redirect to
   `/login`. Your old pairing cookie cannot grant access.
2. Try one incorrect password. You should see an error. Avoid repeated failures:
   Jellyfin can lock accounts, and Movies limits login and password requests
   to ten per source address per minute.
3. Sign in as `drew`. Search for **Big Buck Bunny**. Open **Account** and
   check for `drew`, **Administrator**, and **This browser**.
4. In browser developer tools, inspect the `drewh_session` cookie. Expect
   `HttpOnly`, `SameSite=Strict`, path `/`, and a 24-hour lifetime. `Secure`
   is set for a configured HTTPS `public_address`. Local HTTP development
   does not set it. Keep the cookie private.

## 2. Restart, revoke, and sign out

1. Keep the private window open. Sign in from a normal window using the same
   URL. Two normal tabs share a session; normal and private windows do not.
2. Refresh **Account** in the normal window. Confirm it lists both sessions.
3. Run `make down`, then `make dev`. Open the newly printed URL in both
   windows. Ports may change. Both sessions should survive.
4. In the normal window, select **Revoke** beside the other session. Refresh
   the private window. It should return to sign-in. The normal window stays in.
5. Select **Sign out**, then revisit `/downloads`. Expect the login page.
   Opening `/api/auth/me` while signed out should give HTTP 401.

## 3. Verify the access boundary

Use the Movies port printed by `make status` in place of `PORT`:

```sh
base=http://127.0.0.1:PORT
curl -i "$base/api/jobs"
curl -i -H 'Cookie: torrential_device=old' "$base/api/auth/me"
curl -i -H 'Content-Type: application/json' -d '{}' "$base/engine"
curl -i -H 'Content-Type: application/json' -d '{}' "$base/api/auth/logout"
```

Expect **401**, **401**, **401**, then **403**. The logout request lacks
the required matching `Origin`. The only supported RPC credential is the
engine's local bearer token over loopback.

## 4. Password changes and outages

For a safe automated check, run `make auth-test` after `make dev`. It uses
separate users, storage, ports and a temporary Jellyfin instance. It checks
that an unlinked Jellyfin administrator cannot sign in, changes a throwaway
password and stops only the temporary Jellyfin. It removes the stack on exit.

To test passwords manually, use a disposable workspace or be ready to save
your new password. Sign in twice, then open **Account → Change password**.
Try mismatched confirmation first. Submit a matching new password of at least
12 characters. The current session stays active and the second should return
to login on refresh. Verify the new password in both Movies and Jellyfin.
The initial password file is not rewritten. Restore your original password
through **Account** if desired.

For outage testing, stop only this project's Jellyfin container in OrbStack.
New logins should fail. Existing access is checked on demand after 60 seconds
and blocked five minutes after the last successful verification. Restart the
container and refresh. A disabled, deleted or demoted Jellyfin administrator
loses local sessions on the next successful status check. Do not disable your
only administrator. A password changed *outside* Movies requires signing in
again at the next 24-hour expiry; use **Revoke** to end other sessions sooner.

## Testing isolation

After `make dev`, run `make isolation-test`. The test creates a separate
Compose project, links Alice and Bob in its temporary database and creates
a two-file torrent from local test bytes. It supplies the session-specific
search result directly in SQLite so no public indexer or peer is needed.
The users sign in through Jellyfin and request playback through the web API.
The test checks direct ranges, alternate references, media routes, filtered
events, preferences, bookmarks and removal while another user retains access.
It uses `python:3.13-alpine` for fixture setup. The project is removed on exit.

To include the browser check with Chrome installed, run:

```sh
TEST_BROWSER=1 uv run --no-project --with playwright python -B scripts/test_isolation.py
```

The browser test uses a fresh profile and two tabs. It signs Alice out, signs
Bob in and checks the downloads page, saved titles and local storage.

## Account administration

Sign in as `drew` and open **Account → Administration**. Create a member
with an initial password of at least 12 bytes. The member can use the same
credentials in Jellyfin and Drewh Movies. Administration stays with `drew`.

If Movies names an account with access to all folders, open the Jellyfin
dashboard, edit that user's library access and select only the intended
libraries. Movies will leave those permissions alone. Use **Repair libraries**
to continue setup. If Jellyfin has no linked ID yet, enter a fresh password.
If an account already exists under the same name, resolve the conflict in
Jellyfin before retrying. Movies never adopts an account by username.

**Disable** blocks the local account and ends sessions. **Enable** verifies
library permissions before restoring access. **Delete** is separate, requires
a disabled account and prompts for the username. **Revoke sessions** signs
the member out of both applications without changing their password.

Run `make phase-test PHASE=5` with `uv` and Chrome installed to exercise
provisioning, library isolation and administration in a disposable project.

## Persistent download test

`make phase-test PHASE=6` repeats the account checks, then generates a silent
test pattern and a subtitle track. A private Torznab index, tracker and peer
run on the disposable Compose network. The test disables all public search
sources. The peer holds the file until the browser closes and Movies restarts.
The test then checks verified bytes, shared ownership and cancellation.

## Jellyfin imports

Run `make phase-test PHASE=7` for the download and import test. It takes
Jellyfin offline before releasing any bytes, restarts Movies, and checks
recovery. It requests byte ranges through Jellyfin with each member's
own session, compares them to the test video, and checks inode identity.

On a TV, sign into Jellyfin as Alice. Open **alice Movies** and play a
downloaded movie. Confirm audio, seeking and subtitles with suitable media.
Sign out and sign in as Bob. Verify that Alice's library and movie are absent.
Download the same release as Bob and verify playback in **bob Movies**.
The automated test uses a silent test pattern and cannot check the TV client.

The engine keeps web downloads under `/data/data/plays` and creates
hardlinks in `/data/libraries/<local-id>/movies/`. Both must support
hardlinks on the same filesystem. Jellyfin sees only the latter tree,
read-only under `/media`. Set `jellyfin.public_url` to the URL the browser
uses for Jellyfin; `make dev` supplies the local URL automatically.

## Removal and recovery

Use **Library** to remove a movie. To replace it, download the replacement
first. When both entries are available, select the one to keep beside the
old release and click **Replace**. Confirm the titles before proceeding.
An administrator can preview the impact of deleting an account under
**Account → Administration → Preview deletion**.

After the last permanent request is released, the worker removes only the
recorded library paths whose file identities still match. It refreshes
Jellyfin and retries interrupted cleanup. The default retention period for
the shared source is five minutes (`DREWH_RETAIN_SECONDS=300`). Active
playback, other requests and manually kept jobs are protected. The engine
does not upload to peers. It deletes managed playback folders directly
without using desktop Trash. Files saved elsewhere by the CLI stay under
manual control. Unrecognized or replaced files require administrator review.

`make phase-test PHASE=8` adds missing-source and missing-link recovery,
preview, replacement, account deletion during an outage, and a final check
for both the job and its files after the last request is removed. The
disposable stack uses a five-second retention period.

## Resource limits

Open **Account** for library usage. The administrator can refresh activity,
inspect failed imports, change a member's quota, or disable new library
downloads. **Use server defaults** clears both overrides. Lowering a quota
keeps existing files. Pending requests count immediately. Each user pays
for each selected file once, including subtitles. The server measures
imported files by device and inode; the free-space figure includes the
entire filesystem, including unimported files and the playback cache.

Set these environment variables before `make dev` or in the Compose
environment file. Byte values are integers. Changes take effect on recreation.

| Variable | Default | Effect |
| --- | ---: | --- |
| `DREWH_QUOTA_BYTES` | 107374182400 | 100 GiB per library |
| `DREWH_MAX_BYTES` | 53687091200 | 50 GiB per web selection |
| `DREWH_RESERVE_BYTES` | 10737418240 | Disk floor; the engine's 2–10 GiB safety minimum also applies |
| `DREWH_CACHE_BYTES` | 21474836480 | Temporary playback eviction target; active streams are protected |
| `DREWH_DOWNLOADS` / `DREWH_USER_DOWNLOADS` | 3 / 2 | Concurrent jobs; a shared job uses a single slot |
| `DREWH_DOWNLOAD_BPS` | 0 | Aggregate peer bytes per second; zero is unlimited |
| `DREWH_STREAMS` / `DREWH_USER_STREAMS` | 6 / 2 | Simultaneous web media responses globally and per user |
| `DREWH_CONVERSIONS` | 2 | Concurrent web conversions, including thumbnails and subtitles |
| `DREWH_JELLYFIN_VIDEO_TRANSCODING` | 0 | 0 assigns video conversion to Movies; 1 assigns it to Jellyfin |
| `DREWH_ALLOW_DOWNLOADS` | 1 | Default member permission for persistent requests |
| `DREWH_MAGNETS` | 0 | 1 permits `magnet:?xt=urn:btih:` followed by a 40-character hex hash |

Direct torrent URLs and magnets with arbitrary destinations are blocked.
Configure trusted indexers for URL-based releases. Uploads remain disabled.
Jellyfin uses its own active session policy, set to `DREWH_USER_STREAMS`.
Use **Repair libraries** on existing members after changing the Jellyfin
transcoding or session settings. Administrator policies remain untouched.
Jellyfin audio conversion and direct playback are independent of Movies.

`make phase-test PHASE=9` runs the earlier scenarios, races two requests
against one remaining slot in the quota, and checks disk refusal, permissions,
shared storage, queue recovery, and playback capacity in a disposable stack.
