"""Non-root housekeeping inside Compose. Only restore while both services are stopped."""
from contextlib import closing
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import sys
import tarfile
import tempfile
import time

DB = Path("/state/state.db")
ROOTS = ("config", "jellyfin", "secrets")


def log(event, **fields):
    print(json.dumps(dict(at=int(time.time()), event=event, **fields)), flush=True)


def connect(path, mode="ro"):
    return closing(sqlite3.connect(f"{path.as_uri()}?mode={mode}", uri=True, timeout=10))


def inspect(path):
    with connect(path) as db:
        if db.execute("PRAGMA quick_check").fetchall() != [("ok",)]:
            raise RuntimeError("SQLite consistency check failed")
        return db.execute("PRAGMA user_version").fetchone()[0]


def check():
    space = shutil.disk_usage("/media")
    floor = max(int(os.getenv("DREWH_RESERVE_BYTES", 10 << 30)), min(10 << 30, max(2 << 30, space.total // 50)))
    with closing(http.client.HTTPConnection("127.0.0.1",47919,timeout=5)) as conn:
        conn.request("GET","/healthz/imports")
        response = conn.getresponse()
        if response.status != 200:
            raise OSError("Import status unavailable")
        failures = int(json.loads(response.read())["failed"])
    low = space.free < floor
    log("alert" if low or failures else "healthy", free=space.free, reserve=floor,
        low_space=low, failed_imports=failures)
    return not (low or failures)


def monitor():
    while True:
        try:
            ok = check()
        except (OSError, http.client.HTTPException, ValueError, KeyError) as e:
            log("alert", reason=type(e).__name__)
            ok = False
        if ok:
            Path("/tmp/ok").touch()
        else:
            Path("/tmp/ok").unlink(missing_ok=True)
        time.sleep(60 if ok else 10)


def archive_path(name):
    if not re.fullmatch(r"[a-zA-Z0-9_-]{1,80}", name):
        raise ValueError("Invalid snapshot name")
    return Path("/backups") / (name + ".tar.gz")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def backup(name):
    path = archive_path(name)
    if path.exists():
        raise FileExistsError(name)
    version = inspect(DB)
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        stage = Path(tmp)
        with connect(DB) as db, connect(stage / "state.db", "rwc") as clone:
            db.backup(clone)
        inspect(stage / "state.db")
        with tarfile.open(stage / "snapshot", "w:gz", dereference=False) as tar:
            tar.add(stage / "state.db", arcname="state.db")
            for root in ROOTS:
                folder = Path("/") / root
                for entry in sorted(folder.rglob("*")):
                    if entry.is_symlink() or not (entry.is_dir() or entry.is_file()):
                        raise ValueError("Unexpected entry in configuration")
                    tar.add(entry, arcname=entry.relative_to("/"), recursive=False)
        checksum = digest(stage / "snapshot")
        path.with_suffix(".sha256").write_text(checksum)
        (stage / "snapshot").rename(path)
    log("backup", name=name, schema=version)


def restore(name):
    path = archive_path(name)
    if path.is_symlink() or digest(path) != path.with_suffix(".sha256").read_text():
        raise ValueError("Snapshot checksum mismatch")
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        stage = Path(tmp)
        with tarfile.open(path, "r:gz") as tar:
            for item in tar:
                parts = Path(item.name).parts
                if (not parts or (parts[0] not in ROOTS and item.name != "state.db")
                        or ".." in parts or not (item.isfile() or item.isdir())):
                    raise ValueError("Unexpected snapshot path")
                tar.extract(item, stage, filter="data")
        if not all((stage / file).is_file() for file in (
                "config/config.yaml", "jellyfin/data/jellyfin.db", "secrets/jellyfin-key")):
            raise ValueError("Incomplete snapshot")
        version = inspect(stage / "state.db")
        inspect(stage / "jellyfin/data/jellyfin.db")
        # Never revive Movies sessions that might have been revoked since backup.
        with connect(stage / "state.db", "rw") as db:
            db.execute("PRAGMA foreign_keys=ON")
            db.execute("DELETE FROM sessions")
            db.commit()
            db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        for root in ROOTS:
            folder = Path("/") / root
            for entry in folder.iterdir():
                if entry.is_dir() and not entry.is_symlink():
                    shutil.rmtree(entry)
                else:
                    entry.unlink()
            shutil.copytree(stage / root, folder, dirs_exist_ok=True)
        shutil.copyfile(stage / "state.db", DB.with_suffix(".new"))
        for suffix in ("-wal", "-shm", "-journal"):
            Path(str(DB) + suffix).unlink(missing_ok=True)
        DB.with_suffix(".new").replace(DB)
    log("restored", name=name, schema=version)


if __name__ == "__main__":
    os.umask(0o077)
    if sys.argv[1] == "monitor":
        monitor()
    elif sys.argv[1] == "check":
        sys.exit(0 if check() else 1)
    else:
        {"backup": backup, "restore": restore}[sys.argv[1]](sys.argv[2])
