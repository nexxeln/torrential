"""Operate one explicitly named release installation, separately from development."""
import argparse
import fcntl
import hashlib
import os
from pathlib import Path
import re
import secrets
import subprocess
import time

import dev
from jellyfin import Jellyfin

DEPLOY = dev.ROOT / "deploy"


class Installation:
    def __init__(self, root):
        self.root = root.resolve()
        project = "movies-release-" + hashlib.sha256(os.fsencode(self.root)).hexdigest()[:12]
        self.project = project
        self.env = {**os.environ, "SERVICE_UID":str(os.getuid()), "SERVICE_GID":str(os.getgid()),
                    "ROOT":str(self.root), "COMPOSE_PROFILES":""}
        for key in ("MOVIES_HOST", "TV_HOST", "MOVIES_IMAGE", "HTTPS_PORT", "HTTPS_BIND", "ADMIN_PORT", "JELLYFIN_CPUS"):
            self.env.pop(key, None)
        self.args = ["docker","compose","-p",project,"--env-file",str(self.root / "release.env"),
                     "-f",str(DEPLOY / "compose.yaml")]

    def compose(self, *args, capture=False, bootstrap=False, check=True):
        files = ["-f",str(DEPLOY / "bootstrap.yaml")] if bootstrap else []
        result = subprocess.run([*self.args, *files, *args], env=self.env, check=check, text=True,
                                stdout=subprocess.PIPE if capture else None)
        return result.stdout.strip() if capture else result.returncode

    def init(self, image, movies, tv, port, private):
        if os.getuid() == 0 or self.root.exists() or movies == tv:
            raise SystemExit("Use a new installation directory, distinct hosts and a non-root account.")
        if any(not re.fullmatch(r"[a-z0-9][a-z0-9.-]*[a-z0-9]", h) for h in (movies, tv)):
            raise SystemExit("Expected lowercase DNS names.")
        if not re.fullmatch(r"[a-z0-9./:_-]+:[a-zA-Z0-9._-]+", image) or image.endswith(":latest"):
            raise SystemExit("Specify a versioned image.")
        if port == private or not all(0 < n <= 65535 for n in (port, private)):
            raise SystemExit("Expected two distinct TCP ports.")
        self.root.mkdir(mode=0o700, parents=True)
        for name in ("data/config","data/libraries","data/downloads","data/state","jellyfin","cache",
                     "secrets","tls","backups"):
            (self.root / name).mkdir(mode=0o700, parents=True)
        (self.root / "release.env").write_text(
            f"MOVIES_IMAGE={image}\nMOVIES_HOST={movies}\nTV_HOST={tv}\nHTTPS_PORT={port}\n"
            f"ADMIN_PORT={private}\nHTTPS_BIND=127.0.0.1\n")
        (self.root / "limits.env").write_text("DREWH_RESERVE_BYTES=10737418240\n")
        suffix = "" if port == 443 else f":{port}"
        (self.root / "data/config/config.yaml").write_text(
            f"updates: off\npublic_address: https://{movies}{suffix}\ndownloads:\n  dir: /data/downloads\n"
            f"jellyfin:\n  url: http://jellyfin:8096\n  public_url: https://{tv}{suffix}\n  library_path: /media\n")

    def bootstrap(self):
        if self.compose("ps","-q",capture=True):
            raise SystemExit("Stop this release before bootstrap.")
        try:
            self.compose("up","--wait","jellyfin",bootstrap=True)
            address = self.compose("port","jellyfin","8096",bootstrap=True,capture=True)
            Jellyfin(address).setup(self.root, self.project)
        finally:
            self.compose("down",bootstrap=True)

    def up(self):
        for key in ("secrets/jellyfin-key", "tls/key.pem", "tls/fullchain.pem"):
            if not (self.root / key).is_file():
                raise SystemExit(f"Missing {key}")
        self.compose("up","-d","--wait","--wait-timeout","160","movies")
        self.compose("exec","-T","movies","torrential","admin","bootstrap","drew")
        self.compose("up","-d","--wait","--wait-timeout","80","proxy","monitor")

    def maintenance(self, *args):
        return self.compose("run","--rm","-T","--no-deps","maintenance",*args)

    def backup(self, name):
        running = self.compose("ps","--services","--status","running",capture=True).splitlines()
        self.compose("stop")
        try:
            self.maintenance("backup",name)
        finally:
            if running:
                self.compose("up","--wait",*running)

    def restore(self, name):
        self.compose("stop")
        self.maintenance("restore",name)
        print("Restored. Verify the image version and configuration before starting.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    cmd = parser.add_subparsers(dest="command",required=True)
    init = cmd.add_parser("init")
    for key in ("image","movies","tv"):
        init.add_argument("--" + key, required=True)
    init.add_argument("--port", type=int, default=443)
    init.add_argument("--private", type=int, default=9443)
    for op in ("bootstrap","up","down","status","logs","check","backup"):
        cmd.add_parser(op)
    recover = cmd.add_parser("restore")
    recover.add_argument("snapshot")
    recover.add_argument("--replace-config",action="store_true",required=True)
    args = parser.parse_args()
    os.umask(0o077)
    site = Installation(args.root)
    if args.command == "init":
        return site.init(args.image, args.movies, args.tv, args.port, args.private)
    if os.getuid() == 0 or not (site.root / "release.env").is_file():
        raise SystemExit("Select an initialized release and use its non-root service account.")
    with (site.root / ".operation.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if args.command == "backup":
            site.backup(time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(3))
        elif args.command == "restore":
            site.restore(args.snapshot)
        elif args.command == "check":
            site.compose("run","--rm","--no-deps","-T","monitor","python","-B","/ops.py","check")
        elif args.command in ("down","status","logs"):
            site.compose("ps" if args.command == "status" else args.command)
        else:
            getattr(site,args.command)()


if __name__ == "__main__":
    main()
