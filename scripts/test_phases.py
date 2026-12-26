"""End-to-end acceptance checks. All accounts and media live in a disposable stack."""
import http.client
import json
import os
import secrets
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import quote

from playwright.sync_api import sync_playwright, expect

from jellyfin import Jellyfin
import dev
from test_auth import isolated


class Stack:
    def __init__(self, compose, data):
        self.compose, self.data = compose, data
        compose("up", "--wait", "jellyfin")
        self.tv = compose("port", "jellyfin", "8096", capture=True)
        self.jf = Jellyfin(self.tv)
        config = data / "data/config/config.yaml"
        config.write_text(config.read_text().replace("jellyfin:\n", f"jellyfin:\n  public_url: http://{self.tv}\n"))
        self.jf.setup(data, "test")
        self.key = (data / "secrets/jellyfin-key").read_text().strip()
        self.password = (data / "jellyfin-admin-password").read_text().strip()
        compose("up", "--no-build", "--wait")
        self.cli("admin", "bootstrap", "drew")
        self.address = compose("port", "movies", "47919", capture=True)
        self.admin = self.login("drew", self.password)

    def cli(self, *args):
        self.compose("exec", "-T", "movies", "torrential", *args)

    def snapshot(self):
        container = self.compose("ps", "-q", "movies", capture=True)
        return dev.run("docker", "run", "--rm", "--network=none", "--volumes-from", container,
                       "--user", f"{os.getuid()}:{os.getgid()}", "python:3.13-alpine", "python", "-c",
                       """import sqlite3,time
c=sqlite3.connect('file:/data/state/state.db?mode=ro',uri=True)
print('remaining:', c.execute("select abandoned-? from managed_jobs",(int(time.time()),)).fetchall())
for t in ['jobs','deletions','user_downloads','media_requests','media_links','plays']:
    print(t,c.execute('select count(*) from '+t).fetchone()[0])
print('kept',c.execute('select by_hand from plays').fetchall())
""", capture=True)

    def call(self, path, body=None, cookie=None, status=200):
        conn = http.client.HTTPConnection(self.address, timeout=60)
        try:
            conn.request("POST" if body is not None else "GET", path,
                         json.dumps(body) if body is not None else None,
                         {"Cookie": self.admin if cookie is None else cookie,
                          "Origin": "http://" + self.address, "Content-Type": "application/json"})
            response = conn.getresponse()
            raw = response.read()
            assert self.key.encode() not in raw and self.password.encode() not in raw
            assert response.status == status, (path, response.status, status, raw[:200] if response.status >= 400 else "")
            if path == "/api/auth/login" and status == 200:
                return response.getheader("Set-Cookie").split(";")[0]
            if path == "/api/search":
                return json.loads(raw.splitlines()[-1])["result"]["releases"]
            return json.loads(raw) if raw else None
        finally:
            conn.close()

    def login(self, name, password, status=200):
        return self.call("/api/auth/login", {"username": name, "password": password}, "", status)

    def jf_login(self, name, password):
        result = self.jf.request("/Users/AuthenticateByName", {"Username": name, "Pw": password},
                                 login=True, check=True)
        return result["AccessToken"] if result else None

    def manage(self, action, status=200, **kwargs):
        return self.call("/api/admin/users", {"action": action, **kwargs}, status=status)

    def members(self):
        return {m["username"]: m for m in self.call("/api/admin/users")["users"]}

    def views(self, token):
        return {i["Name"] for i in self.jf.request("/UserViews", token=token)["Items"]}

    def restart(self):
        self.compose("restart", "movies")
        self.compose("up", "--no-build", "--wait")
        self.address = self.compose("port", "movies", "47919", capture=True)

    def release(self, cookie, query="Orchard Test"):
        rows = self.call("/api/search", {"q": query}, cookie)
        assert len(rows) == 1
        return rows[0]["id"]

    def finish(self, job):
        (self.data.parent / "fixture/release").touch()
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            row = next(j for j in self.call("/api/jobs")["jobs"] if j["id"] == job)
            if row["state"] == "done":
                return row
            time.sleep(.5)
        raise AssertionError((row["state"], row["progress"], self.compose("logs", "--tail", "4", "fixture", capture=True)))

    def wait_stage(self, cookie, stage, timeout=70):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            row, = self.call("/api/requests", cookie=cookie)
            if row["stage"] == stage:
                return row
            time.sleep(.5)
        raise AssertionError((stage, row["stage"], row["error"]))

    def playback(self, item, token):
        conn = http.client.HTTPConnection(self.tv, timeout=20)
        try:
            conn.request("GET", f"/Videos/{item}/stream?static=true",
                         headers={"X-Emby-Token": token, "Range": "bytes=0-2047"})
            response = conn.getresponse()
            assert response.status == 206, response.status
            assert response.read() == (self.data.parent / "fixture/sample.mp4").read_bytes()[:2048]
        finally:
            conn.close()


def accounts(stack, browser):
    alice, bob = secrets.token_urlsafe(6), secrets.token_urlsafe(6)
    outsider = stack.jf.request("/Users/New", {"Name": "outsider", "Password": secrets.token_hex(24)},
                                token=stack.key)
    policy = outsider["Policy"]
    path = f"/Users/{outsider['Id']}/Policy"
    policy["EnableAllFolders"] = True
    stack.jf.request(path, policy, token=stack.key)
    denied = stack.manage("create", 409, username="alice", password=alice)
    assert "outsider" in denied["error"]["message"], denied
    assert not stack.jf.request("/Library/VirtualFolders", token=stack.key)
    assert stack.jf.request(f"/Users/{outsider['Id']}", token=stack.key)["Policy"]["EnableAllFolders"]
    policy["EnableAllFolders"] = False
    policy["EnabledFolders"] = []
    stack.jf.request(path, policy, token=stack.key)
    stack.restart()
    pending = stack.members()["alice"]
    assert pending["stage"] == "pending"
    stack.manage("repair", id=pending["id"], password=alice)
    stack.manage("repair", id=pending["id"])
    alice_session = stack.login("alice", alice)
    first = stack.jf_login("alice", alice)
    assert stack.views(first) == {"alice Movies", "alice TV"}
    stack.call("/api/admin/users", cookie=alice_session, status=403)
    stack.call("/api/admin/users", {"action": "create"}, alice_session, 403)

    page = browser.new_page(base_url="http://" + stack.address)
    page.goto("/login")
    page.fill("#signin [name=username]", "drew")
    page.fill("#signin [name=password]", stack.password)
    page.click("#signin button")
    page.wait_for_url("**/")
    page.goto("/account")
    expect(page.locator("#health")).to_contain_text("connected", timeout=20000)
    page.fill("#create [name=username]", "bob")
    page.fill("#create [name=password]", bob)
    page.click("#create button")
    expect(page.locator("#status")).to_contain_text("bob can now sign in", timeout=30000)
    page.close()
    members = stack.members()
    assert len(members) == 3 and len(stack.jf.request("/Library/VirtualFolders", token=stack.key)) == 4
    for name in ("alice", "bob"):
        m = members[name]
        assert m["enabled"] and m["stage"] == "ready" and m["role"] == "user"
        policy = stack.jf.request("/Users/" + m["remote"], token=stack.key)["Policy"]
        assert not policy["EnableAllFolders"] and not policy["EnableContentDeletion"]
        assert not policy["EnableVideoPlaybackTranscoding"] and policy["MaxActiveSessions"] == 2
        assert set(policy["EnabledFolders"]) == {m["movies"], m["tv"]}
        for sub in ("movies", "tv"):
            assert (stack.data / "data/libraries" / m["id"] / sub).is_dir()
    assert stack.views(first) == {"alice Movies", "alice TV"}
    second = stack.jf_login("bob", bob)
    assert stack.views(second) == {"bob Movies", "bob TV"}
    user_path = "/Users/" + members["bob"]["remote"]
    saved = stack.jf.request(user_path, token=stack.key)["Policy"]
    stack.jf.request(user_path + "/Policy", dict(saved, EnableAllFolders=True), token=stack.key)
    message = stack.manage("repair", 409, id=members["bob"]["id"])
    assert "bob" in message["error"]["message"]
    assert stack.jf.request(user_path, token=stack.key)["Policy"]["EnableAllFolders"]
    stack.jf.request(user_path + "/Policy", saved, token=stack.key)
    bob_session = stack.login("bob", bob)
    stack.manage("disable", 409, id=members["drew"]["id"])
    stack.manage("delete", 409, id=members["alice"]["id"], username="alice")
    stack.manage("disable", id=members["alice"]["id"])
    stack.call("/api/auth/me", cookie=alice_session, status=401)
    assert stack.jf.request("/UserViews", token=first, check=True) is None
    assert stack.jf_login("alice", alice) is None
    assert stack.call("/api/auth/me", cookie=bob_session)["username"] == "bob"
    stack.manage("enable", id=members["alice"]["id"])
    old = stack.login("alice", alice)
    first = stack.jf_login("alice", alice)
    stack.manage("revoke", id=members["alice"]["id"])
    stack.call("/api/auth/me", cookie=old, status=401)
    assert stack.jf.request("/UserViews", token=first, check=True) is None
    alice = secrets.token_urlsafe(20)
    stack.manage("password", id=members["alice"]["id"], password=alice)
    assert stack.login("alice", alice)
    assert stack.views(stack.jf_login("alice", alice)) == {"alice Movies", "alice TV"}
    print("Passed: browser provisioning, conflict protection, restart, isolation, disable, enable, revocation and reset")
    return alice, bob


def download(stack, browser, passwords, phase):
    alice = stack.login("alice", passwords[0])
    bob = stack.login("bob", passwords[1])
    release = stack.release(alice)
    assert stack.release(bob) == release
    context = browser.new_context(base_url="http://" + stack.address)
    key, value = alice.split("=", 1)
    context.add_cookies([{"name": key, "value": value, "url": "http://" + stack.address}])
    page = context.new_page()
    for width in (320, 1280):
        page.set_viewport_size({"width": width, "height": 800})
        page.goto("/downloads")
        downloads = page.locator("main h1").bounding_box()
        page.goto("/library?ref=" + quote(release))
        request = page.locator("#request").bounding_box()
        for key in ("x", "y", "width"):
            assert request[key] == downloads[key], (width, request, downloads)
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    page.click("#keep")
    expect(page.locator("#library li")).to_have_count(1, timeout=30000)
    context.close()
    one, = stack.call("/api/requests", cookie=alice)
    job = one["id"]
    assert one["intent"] == "library" and one["stage"] == "downloading"
    assert not stack.call("/api/requests", cookie=bob)
    stack.call("/api/requests/cancel", {"id": job, "file": one["file"]}, bob, 404)
    play = stack.call("/api/play", {"ref": release, "file": one["file"]}, bob)
    assert play["id"] == job and stack.call("/api/requests", cookie=bob)[0]["intent"] == "stream"
    stack.call("/api/play", {"ref": job, "file": one["file"], "intent": "library"}, bob)
    extra = 2 if one["file"] == 0 else 0
    stack.call("/api/play", {"ref": release, "file": extra, "intent": "both"}, alice)
    assert len(stack.call("/api/requests", cookie=alice)) == 2
    stack.call("/api/requests/cancel", {"id": job, "file": extra}, alice)
    assert len(stack.call("/api/requests", cookie=alice)) == 1
    assert len(stack.call("/api/jobs")["jobs"]) == 1
    stack.restart()
    for who in (alice, bob):
        row, = stack.call("/api/requests", cookie=who)
        assert row["intent"] == "library" and row["id"] == job
    if phase >= 7:
        stack.call("/api/requests/cancel", {"id": job, "file": one["file"]}, bob)
        assert not list((stack.data / "data/libraries").rglob("*.mp4"))
        stack.compose("stop", "jellyfin")
    stack.finish(job)
    for who in ([alice] if phase >= 7 else [alice, bob]):
        row, = stack.call("/api/requests", cookie=who)
        assert row["verified"] == row["size"] > 0
    print("Passed: real peer, search, browser download, shared selection, promotion, cancellation and restart")
    return alice, bob, row


def imports(stack, browser, passwords, alice, bob, movie):
    assert stack.wait_stage(alice, "failed")["error"]
    if int(sys.argv[1]) >= 10:
        service = stack.compose("ps", "-q", "movies", capture=True)
        stack.call("/healthz/imports", cookie="", status=303)
        result = subprocess.run(["docker","run","--rm",f"--network=container:{service}","--user",f"{os.getuid()}:{os.getgid()}",
            "-v",f"{dev.ROOT}/deploy/ops.py:/ops.py:ro",
            "-v",f"{stack.data}/data/libraries:/media:ro","python:3.13-alpine","python","-B","/ops.py","check"],
            text=True,capture_output=True)
        assert result.returncode == 1 and json.loads(result.stdout)["failed_imports"] == 1
        print("Passed: monitor reported failed import during Jellyfin outage")
    stack.compose("up", "--wait", "jellyfin")
    stack.tv = stack.compose("port", "jellyfin", "8096", capture=True)
    stack.jf = Jellyfin(stack.tv)
    stack.restart()
    item = stack.wait_stage(alice, "available")
    assert item["item"] and item["url"].endswith("id=" + item["item"])
    members = stack.members()
    library = stack.data / "data/libraries"
    video, = (library / members["alice"]["id"]).rglob("*.mp4")
    caption, = (library / members["alice"]["id"]).rglob("*.srt")
    assert video.name == "Orchard Test (2025).mp4" and video.parent.name == video.stem
    assert caption.stat().st_nlink == 2 and video.stat().st_nlink == 2
    a, b = (stack.jf_login(name, password) for name, password in zip(("alice", "bob"), passwords))
    query = "/Items?recursive=true&includeItemTypes=Movie"
    assert stack.jf.request(query, token=b)["Items"] == []
    stack.playback(item["item"], a)
    stack.call("/api/play", {"ref": stack.release(bob), "file": movie["file"], "intent": "library"}, bob)
    second = stack.wait_stage(bob, "available")
    assert item["item"] != second["item"]
    other, = (library / members["bob"]["id"]).rglob("*.mp4")
    assert other.samefile(video) and video.stat().st_nlink == 3
    if int(sys.argv[1]) >= 9:
        usage = stack.call("/api/usage")
        total = video.stat().st_size + caption.stat().st_size
        assert usage["physical"] == total and usage["allocated"] > 0, usage
        for cookie in [alice, bob]:
            own = stack.call("/api/usage", cookie=cookie)
            assert own["logical"] == total and "users" not in own and "free" not in own
        print("Passed: full logical charges per account, one physical import, private usage")
    for token, row in [(a, item), (b, second)]:
        visible, = stack.jf.request(query, token=token)["Items"]
        assert visible["Id"] == row["item"]
        stack.playback(row["item"], token)
    page = browser.new_page(base_url="http://" + stack.address)
    key, value = bob.split("=", 1)
    page.context.add_cookies([{"name": key, "value": value, "url": "http://" + stack.address}])
    page.goto("/library")
    expect(page.get_by_text("Open in Jellyfin")).to_have_attribute("href", second["url"])
    page.close()
    # A same-name file, even with the same length, must never be overwritten.
    original = video.read_bytes()
    video.unlink()
    video.write_bytes(bytes(len(original)))
    stack.call("/api/requests/retry", {"id": movie["id"], "file": movie["file"]}, alice)
    assert stack.wait_stage(alice, "failed")["error"]
    assert video.read_bytes() == bytes(len(original)) and other.read_bytes() == original
    video.unlink()
    stack.call("/api/requests/retry", {"id": movie["id"], "file": movie["file"]}, alice)
    assert stack.wait_stage(alice, "available")["item"] == item["item"]
    assert video.stat().st_nlink == 3
    print("Passed: outage recovery, private Jellyfin playback, one inode, subtitles, retry and browser link")
    return video, other, b, second


def eventually(condition, description, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if condition():
            return
        time.sleep(.5)
    raise AssertionError(description)


def cleanup(stack, browser, alice, bob, movie, video, other, token, second):
    source, = (stack.data / "data/data/plays").rglob(video.name)
    assert source.samefile(video)
    source.unlink()
    stack.restart()
    eventually(lambda: source.exists() and source.samefile(other), "restore source from surviving link")
    video.unlink()
    stack.restart()
    eventually(lambda: video.exists() and video.samefile(other), "repair missing private import")
    identity = stack.members()["alice"]["id"]
    preview = "/api/admin/cleanup?id=" + identity
    stack.call(preview, cookie=bob, status=403)
    impact = stack.call(preview)
    assert impact["shared"] == 1 and impact["links"] == 2 and impact["requests"] == 1, impact
    assert source.stat().st_nlink == 3
    # Exercise explicit replacement with a second verified video in the same torrent.
    stack.call("/api/play", {"ref": stack.release(alice), "file": 2, "intent": "library"}, alice)
    def both_ready():
        rows = stack.call("/api/requests", cookie=alice)
        return len(rows) == 2 and all(row["stage"] == "available" for row in rows)
    eventually(both_ready, "two ready movies", 80)
    page = browser.new_page(base_url="http://" + stack.address)
    key, value = alice.split("=", 1)
    page.context.add_cookies([{"name": key, "value": value, "url": "http://" + stack.address}])
    page.goto("/library")
    row = page.locator("#library li").filter(has_text=video.name).filter(
        has=page.locator("div a").filter(has_text=video.name))
    row.locator("select").select_option(index=1)
    page.once("dialog", lambda dialog: dialog.accept())
    row.get_by_role("button", name="Replace").click()
    expect(page.locator("#library li")).to_have_count(1)
    page.close()
    stack.restart()
    eventually(lambda: not video.exists(), "remove Alice's link")
    assert other.samefile(source) and source.stat().st_nlink == 2
    stack.playback(second["item"], token)
    stack.manage("disable", id=identity)
    stack.compose("stop", "jellyfin")
    stack.manage("delete", 409, id=identity, username="alice")
    stack.restart()
    stack.tv = stack.compose("port", "jellyfin", "8096", capture=True)
    stack.jf = Jellyfin(stack.tv)
    eventually(lambda: "alice" not in stack.members(), "resume account deletion")
    eventually(lambda: not list(video.parent.parent.rglob("*.mp4")), "finish private cleanup")
    stack.playback(second["item"], token)
    stack.call("/api/requests/cancel", {"id": movie["id"], "file": movie["file"]}, bob)
    stack.restart()
    try:
        eventually(lambda: not other.exists() and not source.exists(), "release last source and link", 25)
    except AssertionError:
        print("Paths remaining:", other.exists(), source.exists(), stack.snapshot(), flush=True)
        log = stack.compose("logs", "--tail", "40", "movies", capture=True)
        print([line for line in log.splitlines() if "folder" in line or "cleanup" in line], flush=True)
        raise
    assert not stack.call("/api/jobs")["jobs"]
    assert not list((stack.data / "data").rglob("*.mp4"))
    assert not list((stack.data / "data").rglob("*.srt"))
    print("Passed: recovery of missing files, dry run, browser replacement, interrupted deletion and reclamation")


def resources(stack, browser, bob):
    (stack.data.parent / "fixture/release").unlink()
    member = stack.members()["bob"]
    page = browser.new_page(base_url="http://" + stack.address)
    key, value = stack.admin.split("=", 1)
    page.context.add_cookies([{"name":key, "value":value, "url":"http://" + stack.address}])
    page.goto("/account")
    expect(page.locator("#resources")).to_contain_text("imported media")
    page.get_by_text("Download limits", exact=True).click()
    page.locator("[name=allowed]").uncheck()
    page.get_by_text("Save limits", exact=True).click()
    expect(page.locator("#members")).to_contain_text("downloads disabled")
    page.close()
    refs = [stack.release(bob, name) for name in ("Copper", "Willow", "Hilltop", "Meadow")]
    assert len(set(refs)) == 4
    def add(ref, status=200, cookie=bob):
        return stack.call("/api/play", {"ref":ref, "intent":"library"}, cookie, status)
    add(refs[0], 403)
    stack.call("/api/play", {"ref":"http://fixture:8123/0.torrent"}, status=403)
    stack.manage("limits", id=member["id"], quota=1, downloads=True)
    add(refs[0], 413)
    stack.manage("defaults", id=member["id"])
    def configure(**env):
        os.environ.update({f"DREWH_{k}":str(v) for k,v in env.items()})
        stack.compose("up", "--no-build", "--wait", "movies")
        stack.address = stack.compose("port", "movies", "47919", capture=True)
    configure(RESERVE_BYTES=9007199254740991)
    add(refs[0], 507)
    configure(RESERVE_BYTES=10737418240, MAX_BYTES=10)
    add(refs[0], 413)
    assert not stack.call("/api/jobs")["jobs"]
    configure(MAX_BYTES=53687091200, USER_DOWNLOADS=1, DOWNLOADS=2, DOWNLOAD_BPS=1048576, CONVERSIONS=0)
    length = (stack.data.parent / "fixture/sample.mp4").stat().st_size
    stack.manage("limits", id=member["id"], quota=length + 4096, downloads=True)
    def race(ref):
        try:
            add(ref)
            return True
        except AssertionError as e:
            if e.args[0][1] != 413:
                raise
            return False
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(race, refs[:2]))
    assert sum(results) == 1, results
    assert len(stack.call("/api/jobs")["jobs"]) == 1
    stack.manage("defaults", id=member["id"])
    add(refs[results.index(False)])
    def counts():
        u = stack.call("/api/usage")
        return u["active"], u["queued"]
    eventually(lambda: counts() == (1, 1), "user queue")
    for ref in refs[2:]:
        add(ref, cookie=stack.admin)
    eventually(lambda: counts() == (2, 2), "global queue")
    stack.restart()
    eventually(lambda: counts() == (2, 2), "persistent queues")
    u = stack.call("/api/usage")
    assert u["pending"] >= 4 * length and u["limits"]["bandwidth"] == 1048576, u
    row = stack.call("/api/requests", cookie=bob)[0]
    stack.call(f"/api/stream?id={row['id']}&file={row['file']}", cookie=bob, status=429)
    if int(sys.argv[1]) >= 10:
        url = f"/{row['id']}/{row['file']}/test.mp4"
        sockets = []
        for _ in range(2):
            conn = http.client.HTTPConnection(stack.address, timeout=15)
            conn.request("GET", url, headers={"Cookie":bob, "Range":"bytes=0-99"})
            response = conn.getresponse()
            assert response.status == 206
            sockets.append((conn,response))
        stack.call(url, cookie=bob, status=429)
        stack.manage("disable", id=member["id"])
        for conn, response in sockets:
            try:
                response.read()
                raise AssertionError("Disabled account kept its stream")
            except http.client.IncompleteRead as e:
                assert not e.partial
            finally:
                conn.close()
        eventually(lambda: stack.call("/api/usage")["streams"] == 0, "stream slots released")
        stack.call("/api/jobs",cookie=bob,status=401)
        stack.manage("enable", id=member["id"])
        print("Passed: simultaneous playback limit, disable during playback, stream termination and slot release")
    (stack.data.parent / "fixture/release").touch()
    eventually(lambda: all(j["state"] == "done" for j in stack.call("/api/jobs")["jobs"]), "queue drains", 90)
    print("Passed: Chrome limits, permission, disk reserve, size, quota race, bandwidth configuration, conversion cap and queues")


def exercise(compose, data):
    stack = Stack(compose, data)
    with sync_playwright() as automation:
        browser = automation.chromium.launch(channel="chrome")
        passwords = accounts(stack, browser)
        phase = int(sys.argv[1])
        if phase == 5:
            alice = stack.members()["alice"]
            stack.manage("disable", id=alice["id"])
            stack.manage("delete", id=alice["id"], username="alice")
            assert "alice" not in stack.members()
            assert len(stack.jf.request("/Library/VirtualFolders", token=stack.key)) == 2
            assert all(u["Name"] != "alice" for u in stack.jf.request("/Users", token=stack.key))
            print("Passed: permanent member deletion")
        if phase >= 6:
            alice, bob, movie = download(stack, browser, passwords, phase)
            if phase == 6:
                stack.call("/api/requests/cancel", {"id": movie["id"], "file": movie["file"]}, alice)
                assert not stack.call("/api/requests", cookie=alice)
                assert len(stack.call("/api/requests", cookie=bob)) == 1
                print("Passed: independent ownership")
            if phase >= 7:
                copies = imports(stack, browser, passwords, alice, bob, movie)
                if phase >= 8:
                    cleanup(stack, browser, alice, bob, movie, *copies)
                if phase >= 9:
                    resources(stack, browser, bob)
        browser.close()


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] not in {"5", "6", "7", "8", "9", "10"}:
        raise SystemExit("Choose a supported phase: make phase-test PHASE=5 through 10")
    isolated(exercise, media=int(sys.argv[1]) >= 6)
