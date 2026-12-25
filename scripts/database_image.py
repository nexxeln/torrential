"""Refresh the embedded database from the canonical Blood migration test."""
import base64
import gzip
from pathlib import Path
import re
import subprocess

result = subprocess.run(["blood", "test", "pkg/daemon", "-k", "the database the program carries",
                         "--show-output"], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
if result.returncode:
    match = re.search(r"^NEW_DATABASE is to be (\S+)", result.stdout, re.M)
    if not match:
        raise SystemExit(result.stdout[:2000])
    packed = match[1]
    assert gzip.decompress(base64.b64decode(packed)).startswith(b"SQLite")
    path = Path("pkg/daemon/opening.blood")
    path.write_text(re.sub(r'NEW_DATABASE: str = "[^"]+"', f'NEW_DATABASE: str = "{packed}"', path.read_text()))
