"""Exercise provisioning and recovery without a server or real credentials."""

import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from jellyfin import Jellyfin


class FakeJellyfin(Jellyfin):
    def __init__(self):
        self.keys = []
        self.logins = self.logouts = 0
        self.refuse_creation = False

    def request(self, path, payload=None, *, token=None, login=False, check=False):
        if path == "/System/Info/Public":
            return {"StartupWizardCompleted": True}
        if path == "/System/Info":
            return {"Version": "test"} if any(k["AccessToken"] == token for k in self.keys) else None
        if path == "/Users/AuthenticateByName" and login:
            self.logins += 1
            if payload == {"Username": "drew", "Pw": "changed"}:
                return {"AccessToken": "temporary"}
            return None
        if token != "temporary":
            raise AssertionError("expected a temporary admin session")
        if path == "/Auth/Keys":
            return {"Items": self.keys}
        if path == "/Auth/Keys?app=Drewh+Movies+test":
            if self.refuse_creation:
                raise SystemExit("creation failed")
            self.keys.append({"AppName": "Drewh Movies test", "AccessToken": "integration"})
        elif path == "/Sessions/Logout":
            self.logouts += 1
        else:
            raise AssertionError(path)


class Provisioning(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.data = Path(folder.name)
        self.key = self.data / "secrets/jellyfin-key"
        self.api = FakeJellyfin()

    @patch.dict(os.environ, DREWH_JELLYFIN_PASSWORD="changed")
    def test_recovery(self):
        self.api.setup(self.data, "test")
        self.assertEqual(self.key.stat().st_mode & 0o777, 0o600)
        del os.environ["DREWH_JELLYFIN_PASSWORD"]
        self.api.setup(self.data, "test")
        self.assertEqual(self.api.logins, 1)
        self.key.unlink()
        os.environ["DREWH_JELLYFIN_PASSWORD"] = "changed"
        self.api.setup(self.data, "test")
        self.assertEqual(len(self.api.keys), 1)
        self.assertEqual(self.key.read_text().strip(), "integration")
        self.api.keys.clear()
        self.api.setup(self.data, "test")
        self.assertEqual(self.api.logins, 3)
        self.assertEqual(self.api.logouts, 3)

    @patch.dict(os.environ, DREWH_JELLYFIN_PASSWORD="changed")
    def test_failed_creation_logs_out(self):
        self.api.refuse_creation = True
        with self.assertRaises(SystemExit):
            self.api.setup(self.data, "test")
        self.assertEqual(self.api.logouts, 1)
        self.assertFalse(self.key.exists())


if __name__ == "__main__":
    unittest.main()
