"""Provision a loopback-only development Jellyfin, including its integration key."""

import http.client
import json
import os
import secrets
import tempfile
from urllib.parse import urlencode


class Jellyfin:
    def __init__(self, address):
        host, port = address.rsplit(":", 1)
        if host != "127.0.0.1":
            raise SystemExit("Jellyfin bootstrap requires a loopback binding.")
        self.port = int(port)

    def request(self, path, payload=None, *, token=None, login=False, check=False):
        headers = {"Content-Type": "application/json"}
        if token:
            headers["X-Emby-Token"] = token
        if login:
            headers["Authorization"] = (
                'MediaBrowser Client="Drewh Movies", Device="Setup", '
                f'DeviceId="{secrets.token_hex(16)}", Version="1"'
            )
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=15)
        try:
            if payload is None:
                conn.request("GET", path, headers=headers)
            else:
                conn.request("POST", path, json.dumps(payload), headers)
            response = conn.getresponse()
            if check and response.status in (401, 403):
                return None
            if not 200 <= response.status < 300:
                raise SystemExit(f"Jellyfin {path} failed: HTTP {response.status}")
            body = response.read()
            return json.loads(body) if body else None
        finally:
            conn.close()

    def setup(self, data, project):
        password_file = data / "jellyfin-admin-password"
        key_file = data / "secrets/jellyfin-key"
        key_file.parent.mkdir(mode=0o700, exist_ok=True)
        if not self.request("/System/Info/Public")["StartupWizardCompleted"]:
            if not password_file.exists():
                save_secret(password_file, secrets.token_urlsafe(24))
            self.wizard(password_file.read_text().strip(), project)
            print(f"Jellyfin administrator: drew (initial password in {password_file})")

        # A working key requires neither the initial password nor a new login.
        saved = key_file.read_text().strip() if key_file.exists() else ""
        if saved and self.request("/System/Info", token=saved, check=True):
            return
        password = os.getenv("DREWH_JELLYFIN_PASSWORD")
        if not password and password_file.exists():
            password = password_file.read_text().strip()
        if not password:
            raise SystemExit("Set DREWH_JELLYFIN_PASSWORD to drew's current password to provision the integration.")
        auth = self.request("/Users/AuthenticateByName", {"Username": "drew", "Pw": password}, login=True, check=True)
        if not auth:
            raise SystemExit("Jellyfin refused login. Set DREWH_JELLYFIN_PASSWORD to drew's current password.")
        token = auth["AccessToken"]
        try:
            name = f"Drewh Movies {project}"

            def existing_key():
                keys = self.request("/Auth/Keys", token=token)["Items"]
                return next((k["AccessToken"] for k in keys if k["AppName"] == name), None)

            key = existing_key()
            if not key:
                self.request("/Auth/Keys?" + urlencode({"app": name}), {}, token=token)
                key = existing_key()
            if not key or not self.request("/System/Info", token=key):
                raise SystemExit("Could not verify Jellyfin integration key")
            save_secret(key_file, key)
        finally:
            self.request("/Sessions/Logout", {}, token=token)

    def wizard(self, password, project):
        if not password:
            raise SystemExit("Empty Jellyfin administrator password")
        config = self.request("/Startup/Configuration")
        config["ServerName"] = f"Drewh Movies ({project})"
        self.request("/Startup/Configuration", config)
        self.request("/Startup/User")
        self.request("/Startup/User", {"Name": "drew", "Password": password})
        self.request("/Startup/RemoteAccess", {"EnableRemoteAccess": False, "EnableAutomaticPortMapping": False})
        self.request("/Startup/Complete", {})
        if not self.request("/System/Info/Public")["StartupWizardCompleted"]:
            raise SystemExit("Jellyfin did not finish its setup wizard.")


def save_secret(path, value):
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as out:
        out.write(value + "\n")
    os.replace(out.name, path)
