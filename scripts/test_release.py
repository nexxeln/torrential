"""Local HTTPS release rehearsal. All state and credentials are disposable."""
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import sys
import tempfile

import dev
from deploy import Installation
from release import image


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Rehearsal(Installation):
    def prepare(self, version):
        self.public = port()
        self.movies = f"movies-{self.project}.localhost"
        self.tv = f"tv-{self.project}.localhost"
        self.init(image(version), self.movies, self.tv, self.public)
        self.ca = self.root / "tls/fullchain.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1",
                        "-subj",f"/CN={self.movies}","-addext",f"subjectAltName=DNS:{self.movies},DNS:{self.tv}",
                        "-out",self.ca,"-keyout",self.root / "tls/key.pem"], check=True, stderr=subprocess.PIPE)
        self.context = ssl.create_default_context(cafile=str(self.ca))
        self.bootstrap()
        self.password = (self.root / "jellyfin-admin-password").read_text().strip()
        self.key = (self.root / "secrets/jellyfin-key").read_text().strip()
        self.up()

    def request(self, path, payload=None, *, tv=False, status=200, cookie="", headers=None):
        host = self.tv if tv else self.movies
        authority = f"{host}:{self.public}"
        conn = http.client.HTTPSConnection(host, self.public, context=self.context, timeout=45)
        # Keep SNI, Host and certificate validation intact while connecting locally.
        conn._create_connection = lambda address, *a, **k: socket.create_connection(("127.0.0.1",address[1]), *a, **k)
        try:
            fields = {"Host":authority, "Origin":f"https://{authority}", "Content-Type":"application/json",
                      "Cookie":cookie, **(headers or {})}
            conn.request("POST" if payload is not None else "GET", path,
                         json.dumps(payload) if payload is not None else None, fields)
            response = conn.getresponse()
            raw = response.read()
            assert response.status == status, (path,response.status,status)
            if status == 200:
                assert response.getheader("Strict-Transport-Security")
            if not tv:
                assert self.password.encode() not in raw and self.key.encode() not in raw
            if path == "/api/auth/login" and status == 200:
                value = response.getheader("Set-Cookie")
                for flag in ("Secure","HttpOnly","SameSite=Strict","Max-Age=86400"):
                    assert flag in value, flag
                return value.split(";")[0]
            if raw and "json" in response.getheader("Content-Type",""):
                return json.loads(raw)
            return raw
        finally:
            conn.close()

    def login(self, user="drew", password=None, **kwargs):
        return self.request("/api/auth/login", {"username":user,"password":password or self.password}, **kwargs)

    def sql(self, statement):
        # Only available in the disposable rehearsal. Always execute offline.
        if self.compose("ps","-q","movies",capture=True):
            raise AssertionError("Stop Movies before changing the fixture database")
        return self.compose("run","--no-deps","--rm","-T","--entrypoint","python","maintenance",
                            "-c", """import sqlite3,sys
with sqlite3.connect('/state/state.db') as db:
    db.executescript(sys.argv[1])
    print(db.execute('PRAGMA user_version').fetchone()[0])
""", statement, capture=True)

    def security(self):
        services = json.loads(self.compose("config","--format","json",capture=True))["services"]
        for name, service in services.items():
            assert int(service["user"].split(":")[0]) > 0 and service["read_only"]
            assert all(p["target"] == 8443 and p["host_ip"] == "127.0.0.1" for p in service.get("ports",[]))
        assert self.request("/health", tv=True) == b"Healthy"
        self.request("/Startup/Configuration",tv=True,status=404)
        self.request("/Auth/Keys",tv=True,status=401)
        self.request("/engine",{},status=404)
        self.request("/healthz/imports",status=404)
        self.request("/api/jobs",status=401)
        self.request("/api/auth/login",{},headers={"Origin":f"http://{self.movies}:{self.public}"},status=403)
        forged = {"X-Forwarded-For":"127.0.0.1", "X-Forwarded-Proto":"http", "Forwarded":"for=127.0.0.1"}
        self.request("/api/admin/users",headers=forged,status=401)
        admin = self.login(headers=forged)
        self.request("/api/admin/users",cookie=admin)
        self.request("/api/play",{"ref":"http://127.0.0.1/sample.torrent"},cookie=admin,status=403)
        password = secrets.token_urlsafe(22)
        member = {"username":"alice","password":password,"action":"create"}
        self.request("/api/admin/users",member,status=401)
        self.request("/api/admin/users",member,cookie=admin,headers={"Origin":"https://example.org"},status=403)
        listing = self.request("/api/admin/users",member,cookie=admin)
        alice = next(u for u in listing["users"] if u["username"] == "alice")
        user = self.login("alice",password)
        revoke = {"action":"revoke","id":alice["id"]}
        self.request("/api/admin/users",cookie=user,status=403)
        self.request("/api/admin/users",revoke,cookie=user,status=403)
        self.request("/api/admin/cleanup?id="+alice["id"],cookie=user,status=403)
        self.request("/api/admin/users",revoke,cookie=admin)
        self.request("/api/auth/me",cookie=user,status=401)
        self.request("/api/admin/users",cookie=user,status=401)
        self.compose("exec","-T","movies","sh","-ec",
                     "echo rehearsal > /data/downloads/probe\nln /data/downloads/probe /data/libraries/probe")
        self.compose("exec","-T","jellyfin","sh","-ec","test -r /media/probe\ntest ! -w /media/probe")
        # Direct password changes affect the next login. Movies' own sessions
        # expire independently; explicit revocation is immediate.
        session = self.login("alice",password)
        new = secrets.token_urlsafe(24)
        client = {"Authorization":'MediaBrowser Client="Test", Device="TV", DeviceId="rehearsal", Version="1"'}
        owner = self.request("/Users/AuthenticateByName",{"Username":"drew","Pw":self.password},tv=True,headers=client)
        self.request("/Auth/Keys",tv=True,headers={"X-Emby-Token":owner["AccessToken"]})
        self.request("/Sessions/Logout",{},tv=True,headers={"X-Emby-Token":owner["AccessToken"]},status=204)
        auth = self.request("/Users/AuthenticateByName",{"Username":"alice","Pw":password},tv=True,headers=client)
        token = auth["AccessToken"]
        self.request("/Auth/Keys",tv=True,headers={"X-Emby-Token":token},status=403)
        self.request("/Users/Password?userId="+alice["remote"],{"CurrentPw":password,"NewPw":new},
                     tv=True,headers={"X-Emby-Token":token},status=204)
        self.login("alice",password,status=403)
        self.request("/api/auth/me",cookie=session)
        self.login("alice",new)
        self.request("/api/auth/logout",{},cookie=session)
        self.request("/api/auth/me",cookie=session,status=401)
        logs = self.compose("logs","--no-color",capture=True)
        jellyfin_logs = list((self.root / "jellyfin/log").glob("*.log"))
        assert jellyfin_logs, "Expected Jellyfin's persistent logs"
        all_logs = logs + "".join(path.read_text() for path in jellyfin_logs)
        for secret in (password,new,self.password,self.key,token,owner["AccessToken"],session.split("=")[1],admin.split("=")[1]):
            assert secret not in all_logs, "Credential present in logs"
        assert '"service":"movies"' in logs and '"event": "healthy"' in logs
        print("Passed: TLS, Movies and Jellyfin admin roles, cookies, origin, revocation, password change and log redaction")
        return admin, new

    def recovery(self, admin, password):
        self.backup("known-good")
        self.request("/api/auth/me",cookie=admin)
        self.compose("stop")
        assert self.sql("DROP TABLE download_queue; DROP TABLE account_limits; PRAGMA user_version=15;") == "15"
        self.up()
        assert self.request("/api/usage",cookie=admin)["limits"]["downloads"] == 3
        self.compose("stop")
        assert self.sql("") == "16"
        # A conflicting table makes the actual migration fail partway through.
        assert self.sql("DROP TABLE account_limits; PRAGMA user_version=15;") == "15"
        out = subprocess.run([*self.args,"run","--rm","-T","--no-deps","movies"], env=self.env,
                             capture_output=True, text=True, timeout=45)
        assert out.returncode and "migration failed" in out.stderr, "Expected migration failure"
        assert self.sql("") == "15"
        (self.root / "secrets/jellyfin-key").write_text("invalid")
        (self.root / "jellyfin/after-backup").touch()
        self.restore("known-good")
        assert self.sql("") == "16" and not (self.root / "jellyfin/after-backup").exists()
        assert (self.root / "data/libraries/probe").samefile(self.root / "data/downloads/probe")
        self.up()
        self.request("/api/auth/me",cookie=admin,status=401)
        self.request("/api/admin/users",cookie=admin,status=401)
        signed = self.login()
        listing = self.request("/api/admin/users",cookie=signed)
        assert {u["username"] for u in listing["users"]} == {"alice","drew"}
        self.login("alice",password)
        result = self.compose("run","--rm","--no-deps","-T","-e","DREWH_RESERVE_BYTES=9007199254740991",
                              "monitor","python","-B","/ops.py","check",check=False,capture=True)
        assert json.loads(result)["low_space"] is True
        print("Passed: offline backup, migration, failed upgrade, restore, session invalidation, preserved hardlinks and disk alert")


def main(version):
    os.umask(0o077)
    dev.DATA.mkdir(mode=0o700,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dev.DATA) as tmp:
        site = Rehearsal(Path(tmp) / "release")
        try:
            site.prepare(version)
            site.recovery(*site.security())
        except Exception:
            if (site.root / "release.env").exists():
                site.compose("ps","-a",check=False)
                logs = site.compose("logs","--tail","6","movies","proxy","monitor",capture=True,check=False)
                print("\n".join(line[:300] for line in logs.splitlines()
                                if not any(key in line.lower() for key in ("cookie","token","password","secret","api_key","apikey"))))
            raise
        finally:
            if (site.root / "release.env").exists():
                site.compose("down","--volumes","--remove-orphans")


if __name__ == "__main__":
    main(sys.argv[1])
