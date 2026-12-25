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
