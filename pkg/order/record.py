#!/usr/bin/env python3
"""Writes `functions` again: python3 pkg/order/record.py PROGRAM

PROGRAM is a Linux build with --symbols. It runs in qemu's user mode, which logs each piece of code the first time it
runs: an engine that starts, answers pages, searches and serves with made-up torrents, starts again, and then downloads
a file for real from this computer and serves it. Needs qemu-user."""
import hashlib, http.server, importlib.machinery, importlib.util, json, os, pathlib, random, re, shutil, subprocess, sys, tempfile, threading, time, urllib.request

HERE = pathlib.Path(__file__).parent
PORT = 20310
PIECE = 1 << 18
loader = importlib.machinery.SourceFileLoader("cc", str(HERE / "cc"))
cc = importlib.util.module_from_spec(importlib.util.spec_from_loader("cc", loader))
sys.dont_write_bytecode = True
loader.exec_module(cc)


def bencode(x):
    if isinstance(x, int): return b"i%de" % x
    if isinstance(x, str): x = x.encode()
    if isinstance(x, bytes): return b"%d:%s" % (len(x), x)
    return b"d" + b"".join(bencode(k) + bencode(v) for k, v in sorted(x.items())) + b"e"


FILM = random.Random(1).randbytes(24 * PIECE)


class Seed(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def do_GET(self):
        m = re.match(r"bytes=(\d+)-(\d*)", self.headers.get("Range", "bytes=0-"))
        first, last = int(m[1]), int(m[2] or len(FILM) - 1)
        self.send_response(206)
        self.send_header("Content-Length", str(last - first + 1))
        self.send_header("Content-Range", f"bytes {first}-{last}/{len(FILM)}")
        self.end_headers()
        self.wfile.write(FILM[first:last + 1])


def ask(path, body=None, limit=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", data, {"Content-Type": "application/json"} if data else {})
    try:
        with urllib.request.urlopen(request, timeout=60) as answer: return answer.read(limit)
    except OSError: return b""


def run(program, home, log, mode, steps):
    env = {"PATH": "/nonexistent", "LANG": "C.UTF-8", "HOME": home, "TORRENTIAL_HOME": home + "/t", "XDG_RUNTIME_DIR": home + "/run", "TORRENTIAL_TEST_HTTP_PORT": str(PORT), "TORRENTIAL_TEST_DISK": "roomy", **mode}
    qemu = shutil.which("qemu-x86_64-static") or shutil.which("qemu-x86_64") or sys.exit("record.py needs qemu-user")
    engine = subprocess.Popen([qemu, "-cpu", "max", "-d", "in_asm", "-D", log, program, "engine", "run"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        until = time.time() + 60
        while not ask("/api/version"):
            if time.time() > until: sys.exit("the engine did not start")
            time.sleep(0.2)
        steps(lambda *a: subprocess.run([program, *a, "--json"], env=env, capture_output=True, text=True, timeout=120).stdout)
        time.sleep(3)
    finally:
        engine.terminate()
        try: engine.wait(30)
        except subprocess.TimeoutExpired: engine.kill(); engine.wait()


def main():
    program = os.path.abspath(sys.argv[1])
    work = tempfile.mkdtemp()
    home = work + "/home"
    os.makedirs(home + "/run", mode=0o700)
    os.makedirs(home + "/downloads")
    seed = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Seed)
    threading.Thread(target=seed.serve_forever, daemon=True).start()
    info = {"name": "film.mp4", "length": len(FILM), "piece length": PIECE, "pieces": b"".join(hashlib.sha1(FILM[i:i + PIECE]).digest() for i in range(0, len(FILM), PIECE))}
    pathlib.Path(work, "film.torrent").write_bytes(bencode({"info": info, "url-list": f"http://127.0.0.1:{seed.server_port}/film.mp4"}))

    def pages(cli):
        for path in ["/", "/api/jobs", "/api/titles?q=night"]: ask(path)
        cli("search", "ubuntu"); cli("status")
        ask("/api/events", limit=1)

    def download(cli):
        cli("get", work + "/film.torrent", "--dir", home + "/downloads")
        cli("wait", json.loads(cli("status"))["jobs"][0]["id"], "--timeout", "60s")
        done = json.loads(cli("status"))["jobs"][0]
        if done["state"] not in ("done", "seeding"): sys.exit(f"the download did not finish: {done['state']}")
        if ask(f"/{done['id']}/0/film.mp4") != FILM: sys.exit("the engine served other bytes")

    fake, real = {"TORRENTIAL_TEST_ENGINE": "fake"}, {"TORRENTIAL_TEST_NETWORK": "loopback"}
    logs = [f"{work}/{i}.log" for i in range(3)]
    run(program, home, logs[0], fake, pages)
    run(program, home, logs[1], fake, lambda cli: ask("/api/jobs"))
    shutil.rmtree(home + "/t")
    run(program, home, logs[2], real, download)
    keys = {}
    for log in logs:
        for name in re.findall(r"^IN: (\S+)", pathlib.Path(log).read_text(errors="replace"), re.M): keys[f"{cc.key(name)}:{cc.plain(name)}"] = None
    (HERE / "functions").write_text("\n".join(keys) + "\n")
    shutil.rmtree(work)
    print(f"{len(keys)} functions")


main()
