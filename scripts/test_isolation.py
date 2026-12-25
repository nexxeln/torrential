"""Exercise production authorization with two linked Jellyfin users and local files."""
import hashlib
import http.client
import json
import os
import time

import dev
from jellyfin import Jellyfin
from test_auth import isolated


def browser_switch(address, password):
    from playwright.sync_api import sync_playwright

    with sync_playwright() as automation:
        browser = automation.chromium.launch(channel="chrome")
        context = browser.new_context(base_url="http://" + address)
        page = context.new_page()
        page.set_default_timeout(10000)

        def sign_in(name):
            page.fill("[name=username]", name)
            page.fill("[name=password]", password)
            page.click("#signin button")
            page.wait_for_url("**/")
            page.wait_for_selector("#root > *")
            return page.evaluate("drewhOwner")

        page.goto("/login")
        alice = sign_in("alice")
        page.wait_for_selector('a[href*="tt0063350"]')
        page.evaluate("localStorage.setItem(`drewh:${drewhOwner}:torrential:positions`, 'private')")
        other = context.new_page()
        other.goto("/downloads")
        other.get_by_text("Fixture", exact=False).first.wait_for(timeout=10000)
        page.goto("/account")
        page.click("#logout")
        other.wait_for_url("**/login", timeout=10000)
        page.wait_for_url("**/login")
        bob = sign_in("bob")
        assert bob and alice and bob != alice
        assert not page.evaluate("id => Object.keys(localStorage).some(k => k.startsWith(`drewh:${id}:`))", alice)
        assert not page.locator('a[href*="tt0063350"]').count()
        page.goto("/downloads")
        page.wait_for_selector("#root > *")
        assert "Fixture" not in page.inner_text("body")
        browser.close()
        print("Passed: account switch, browser storage and sign-out in another tab")


def fixture(data, name="Fixture"):
    folder = data / "data/downloads" / name
    folder.mkdir()
    pieces = b""
    files = b""
    for filename in (b"one.mp4", b"two.mp4"):
        content = filename[:1] * 16384
        (folder / filename.decode()).write_bytes(content)
        pieces += hashlib.sha1(content).digest()
        files += b"d6:lengthi16384e4:pathl7:" + filename + b"ee"
    info = (b"d5:filesl" + files + b"e4:name7:" + name.encode() + b"12:piece lengthi16384e"
            b"6:pieces40:" + pieces + b"e")
    (data / "data/sample.torrent").write_bytes(b"d4:info" + info + b"e")
    return hashlib.sha1(info).hexdigest()


def exercise(compose, data):
    compose("up", "--wait", "jellyfin")
    jf = Jellyfin(compose("port", "jellyfin", "8096", capture=True))
    jf.setup(data, "test")
    key = (data / "secrets/jellyfin-key").read_text().strip()
    password = (data / "jellyfin-admin-password").read_text().strip()
    compose("up", "--no-build", "--wait")
    address = compose("port", "movies", "47919", capture=True)
    container = compose("ps", "-q", "movies", capture=True)

    def cli(*args):
        compose("exec", "-T", "movies", "torrential", *args)

    def sql(statement, *args):
        # Provision only inside this disposable volume, using the same uid as the daemon.
        return dev.run("docker", "run", "--rm", "--network=none", "--volumes-from", container,
                       "--user", f"{os.getuid()}:{os.getgid()}", "python:3.13-alpine", "python", "-c",
                       "import sqlite3,sys,json; c=sqlite3.connect('/data/state/state.db');"
                       "print(json.dumps(c.execute(sys.argv[1],sys.argv[2:]).fetchall()));c.commit()",
                       statement, *args, capture=True)

    def call(cookie, path, body=None, status=200, **extra):
        conn = http.client.HTTPConnection(address, timeout=20)
        headers = {"Cookie": cookie, "Origin": "http://" + address,
                   "Content-Type": "application/json", **extra}
        conn.request("GET" if body is None else "POST", path,
                     None if body is None else json.dumps(body), headers)
        response = conn.getresponse()
        assert response.status == status, (path, response.status, status)
        if path == "/api/events":
            return conn, response
        raw = response.read()
        conn.close()
        if path == "/api/auth/login":
            return response.getheader("Set-Cookie").split(";")[0]
        if status == 200 and path.startswith("/api/"):
            return json.loads(raw)
        return raw

    cli("admin", "bootstrap", "drew")
    job = fixture(data)
    cli("get", "/data/sample.torrent", "--dir", "/data/downloads")
    cookies = {}
    for name in ("alice", "bob"):
        user = jf.request("/Users/New", {"Name": name, "Password": password}, token=key)
        sql("INSERT INTO users VALUES (?,?,'user',1,0)", user["Id"], name)
        cookies[name] = call("", "/api/auth/login", {"username": name, "password": password})
    alice, bob = cookies["alice"], cookies["bob"]
    admin = call("", "/api/auth/login", {"username": "drew", "password": password})
    assert call(admin, "/api/jobs")["jobs"][0]["id"] == job
    sql("INSERT INTO personal_library SELECT jellyfin_id,'tt0063350','film','Private',1968,NULL,1 "
        "FROM users WHERE username='alice'")
    assert "Private" in str(call(alice, "/api/home"))
    assert "Private" not in str(call(bob, "/api/home"))
    assert "Private" not in str(call(admin, "/api/home"))
    call(alice, "/api/preferences", {"max_size": 123456789})
    assert call(alice, "/api/preferences")["max_size"] == 123456789
    assert not call(bob, "/api/preferences").get("max_size")

    def request_file(cookie, target=job):
        # Stand in for an indexer's result, then use the real play and claim path.
        sessions = call(cookie, "/api/auth/sessions")
        session = next(s["id"] for s in sessions if s["current"])
        sql("INSERT INTO search_access VALUES (?,?,?)", session, target, str(int(time.time()) + 60))
        play = call(cookie, "/api/play", {"ref": target, "file": 0})
        assert [f["index"] for f in play["files"]] == [0]
        sql("DELETE FROM search_access WHERE session_id=?", session)

    request_file(alice)
    if os.environ.get("TEST_BROWSER"):
        browser_switch(address, password)
    path = f"/{job}/0/one.mp4"
    assert call(alice, path, status=206, Range="bytes=0-3") == b"oooo"
    assert call(bob, "/api/jobs")["jobs"] == []
    for ref in (job, job[:8], "magnet:?xt=urn:btih:" + job):
        for route in ("files", "play"):
            call(bob, "/api/" + route, {"ref": ref}, 404)
    for route in ("pause", "resume", "cast", "ffmpeg"):
        call(bob, "/api/" + route, {"refs": [job]}, 403)
    call(bob, "/api/remove", {"refs": [job]}, 404)
    for field in ("replace", "leaving"):
        call(bob, "/api/title/play", {"video": "tt0063350", field: job}, 404)
    call(bob, path, status=404, Range="bytes=0-3")
    for route in ("stream", "thumbnail", "subtitles", "media", "pieces",
                  "subtitles/online", "subtitles/online/fetch"):
        call(bob, f"/api/{route}?id={job}&file=0", status=404)
    bc, events = call(bob, "/api/events")
    assert b'"jobs":[]' in events.readline()
    ac, own = call(alice, "/api/events")
    assert job.encode() in own.readline()
    hidden = fixture(data, "Private")
    cli("get", "/data/sample.torrent", "--dir", "/data/downloads")
    call(admin, "/api/remove", {"refs": [hidden]})
    request_file(bob)
    # Bob must receive neither the creation nor removal of the hidden job.
    def disconnected(stream):
        try:
            tail = stream.read()
        except http.client.IncompleteRead as error:
            tail = error.partial
        assert hidden.encode() not in tail and b"Private" not in tail

    disconnected(events)
    bc.close()
    assert len(call(bob, "/api/jobs")["jobs"]) == 1
    assert len(call(bob, "/api/files", {"ref": job})["files"]) == 1
    call(bob, f"/{job}/1/two.mp4", status=404)
    call(bob, "/api/play", {"ref": job, "file": 1}, 404)
    call(bob, "/api/remove", {"refs": [job], "delete": True}, 403)
    request_file(alice)
    sql("INSERT INTO search_access SELECT id,?,? FROM sessions WHERE user_id IN "
        "(SELECT jellyfin_id FROM users WHERE username='alice')", job, str(int(time.time()) + 60))
    call(alice, "/api/remove", {"refs": [job]})
    call(alice, path, status=404)
    call(alice, "/api/play", {"ref": job}, 404)
    assert call(bob, path, status=206, Range="bytes=0-3") == b"oooo"
    disconnected(own)
    ac.close()
    # Keep an HTTP range open waiting for missing bytes. Removing only the
    # request must stop the delivery even though the physical job still exists.
    pending = fixture(data, "Waiting")
    (data / "data/downloads/Waiting/one.mp4").unlink()
    cli("get", "/data/sample.torrent", "--dir", "/data/downloads")
    request_file(alice, pending)
    stream = http.client.HTTPConnection(address, timeout=12)
    stream.request("GET", f"/{pending}/0/one.mp4", headers={"Cookie": alice, "Range": "bytes=0-99"})
    response = stream.getresponse()
    assert response.status == 206 and "no-store" in response.getheader("Cache-Control", "")
    call(alice, "/api/remove", {"refs": [pending]})
    try:
        response.read()
        raise AssertionError("Revoked stream completed")
    except http.client.IncompleteRead as error:
        assert not error.partial
    finally:
        stream.close()
    assert pending in str(call(admin, "/api/jobs"))
    call(admin, "/api/remove", {"refs": [job]})
    assert sql("SELECT * FROM user_downloads WHERE job=?", job) == "[]"
    print("Passed: ownership, shared video, file boundaries, bookmarks, preferences, events and revocation")


if __name__ == "__main__":
    isolated(exercise)
