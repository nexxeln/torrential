"""Exercise the actual HTTP boundary on a disposable copy of the dev stack."""
import http.client
import json
import os
from pathlib import Path
import secrets
import tempfile

import dev
from jellyfin import Jellyfin


def exercise(compose, data):
    compose("up", "--wait", "jellyfin")
    jf = Jellyfin(compose("port", "jellyfin", "8096", capture=True))
    jf.setup(data, "test")
    key = (data / "secrets/jellyfin-key").read_text().strip()
    password = (data / "jellyfin-admin-password").read_text().strip()
    compose("up", "--no-build", "--wait")

    def cli(*args):
        compose("exec", "-T", "movies", "torrential", *args)

    def request(path, status, body=None, cookie="", origin=True):
        address = compose("port", "movies", "47919", capture=True)
        headers = {"Cookie": cookie, "Content-Type": "application/json"}
        if origin:
            headers["Origin"] = "http://" + address
        conn = http.client.HTTPConnection(address, timeout=25)
        try:
            conn.request("GET" if body is None else "POST", path,
                         None if body is None else json.dumps(body), headers)
            r = conn.getresponse()
            raw = r.read()
            assert r.status == status, (path, status, r.status)
            assert key.encode() not in raw and password.encode() not in raw
            if path == "/api/auth/login" and status == 200:
                header = r.getheader("Set-Cookie")
                assert "HttpOnly" in header and "SameSite=Strict" in header
                return header.split(";")[0]
            return json.loads(raw) if raw and status == 200 and path.startswith("/api/") else None
        finally:
            conn.close()

    def login(pw, expected=200, name="drew"):
        return request("/api/auth/login", expected, {"username": name, "password": pw})

    request("/", 303)
    request("/api/jobs", 401, cookie="torrential_device=" + secrets.token_hex(32))
    request("/engine", 401, {})
    request("/api/pair", 410, {"code": "123456"})
    login(password, 403)
    cli("admin", "bootstrap", "drew")
    cli("admin", "bootstrap", "drew")
    other = jf.request("/Users/New", {"Name": "another", "Password": password}, token=key)
    policy = other["Policy"]
    policy["IsAdministrator"] = True
    jf.request("/Users/" + other["Id"] + "/Policy", policy, token=key)
    login(password, 403, "another")
    first, second = login(password), login(password)
    assert first != second
    request("/api/jobs", 200, cookie=first)
    request("/api/auth/logout", 403, {}, first, origin=False)
    sessions = request("/api/auth/sessions", 200, cookie=first)
    assert len(sessions) == 2
    target = next(s["id"] for s in sessions if not s["current"])
    request("/api/auth/sessions/revoke", 200, {"id": target}, first)
    request("/api/auth/me", 401, cookie=second)
    # Recreate both containers and retain only the workspace's persistent storage.
    compose("down")
    compose("up", "--no-build", "--wait")
    cli("admin", "bootstrap", "drew")
    me = request("/api/auth/me", 200, cookie=first)
    assert me["username"] == "drew" and me["role"] == "admin"
    third = login(password)
    changed = secrets.token_urlsafe(24)
    request("/api/auth/password", 200, {"current": password, "next": changed}, first)
    request("/api/auth/me", 401, cookie=third)
    fresh = login(changed)
    request("/api/auth/logout", 200, {}, fresh)
    request("/api/auth/me", 401, cookie=fresh)
    compose("stop", "jellyfin")
    request("/api/auth/me", 200, cookie=first)
    login(changed, 503)
    request("/api/auth/logout", 200, {}, first)
    request("/api/auth/me", 401, cookie=first)
    print("Passed: anonymous access, bootstrap, account isolation, CSRF, restart, revocation, password, logout and outage")


def isolated(test):
    os.chdir(dev.ROOT)
    os.environ.update(DEV_UID=str(os.getuid()), DEV_GID=str(os.getgid()), COMPOSE_PROFILES="")
    if not dev.DATA.is_dir() or dev.DATA.is_symlink():
        raise SystemExit("Run make dev first in a workspace with a local .dev directory.")
    project = dev.PROJECT + "-auth-" + secrets.token_hex(4)
    with tempfile.TemporaryDirectory(dir=dev.DATA) as tmp:
        root = Path(tmp)
        data = root / ".dev"
        spec = root / "compose.yaml"
        source = (dev.ROOT / "compose.yaml").read_text()
        image = dev.PROJECT + "-movies"
        spec.write_text(source.replace("${COMPOSE_PROJECT_NAME}-movies", image)
                        .replace("  movies:\n", f"  movies:\n    image: {image}\n    pull_policy: never\n"))
        for directory in ("data/config", "data/libraries", "data/downloads", "jellyfin/config", "jellyfin/cache"):
            (data / directory).mkdir(parents=True)
        (data / "data/config/config.yaml").write_text("updates: off\njellyfin:\n  url: http://jellyfin:8096\n")

        def compose(*args, **kwargs):
            return dev.run("docker", "compose", "-f", str(spec), "-p", project, *args, **kwargs)

        try:
            test(compose, data)
        finally:
            compose("down", "--volumes")


if __name__ == "__main__":
    isolated(exercise)
