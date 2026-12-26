"""The parts of the bench, and its table. pkg/bench/run.sh starts it."""
import argparse
import concurrent.futures
import hashlib
import http.client
import http.server
import itertools
import json
import os
import shutil
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
WORK = ROOT / "target/bench"
RAM = WORK / "ram"
DATA = RAM / "data"
FILM = "Film.2024.1080p.mp4"
MIB, GIB = 1 << 20, 1 << 30
# Below the ports Linux gives to outgoing connections, or a client that waits for the engine can connect to itself.
SEEDERS, ENGINE, SITE = 7000, 8000, 9000

# What a figure has to be against 0.8.1's: at most this share of it, or at least this many times it.
THIRD, HALF, LEVEL = ("a third", 1 / 3), ("half", 1 / 2), ("no slower", -1)

# (part, figure, what the table calls it, target)
ROWS = [
    ("Speed", None, None, None),
    ("launch", "first command ms", "First command, which starts the engine, ms", HALF),
    ("launch", "first command ms, 1,000", "The same with 1,000 downloads, ms", HALF),
    ("launch", "engine up ms", "Engine from its start to its first answer, ms", HALF),
    ("launch", "engine up ms, 1,000", "The same with 1,000 downloads, ms", HALF),
    ("launch", "version ms", "`--version`, ms", HALF),
    ("launch", "status ms", "Listing: `status`, ms", HALF),
    ("launch", "status ms, 200", "Listing: `status`, 200 downloads, ms", HALF),
    ("launch", "status ms, 1,000", "Listing: `status`, 1,000 downloads, ms", HALF),
    ("launch", "jobs ms, 1,000", "Listing: the web app's, 1,000 downloads, ms", HALF),
    ("launch", "search ms", "Search, with sources that answer at once, ms", HALF),
    ("play-mixed", "first piece s", "First piece, peers over uTP and over TCP, s", HALF),
    ("play-both", "first piece s", "First piece, peers that offer both, s", HALF),
    ("play-tcp", "first piece s", "First piece, peers over TCP only, s", HALF),
    ("play-mixed", "plays s", "From `get` to the film's first byte, peers over uTP and over TCP, s", HALF),
    ("play-both", "plays s", "From `get` to the film's first byte, peers that offer both, s", HALF),
    ("play-tcp", "plays s", "From `get` to the film's first byte, peers over TCP only, s", HALF),
    ("play-mixed", "jump s", "One jump, peers over uTP and over TCP, s", HALF),
    ("play-both", "jump s", "One jump, peers that offer both, s", HALF),
    ("play-tcp", "jump s", "One jump, peers over TCP only, s", HALF),
    ("play-mixed", "second jump s", "The second of two jumps in a row, peers over uTP and over TCP, s", HALF),
    ("play-both", "second jump s", "The second of two jumps in a row, peers that offer both, s", HALF),
    ("play-tcp", "second jump s", "The second of two jumps in a row, peers over TCP only, s", HALF),
    ("watch", "jump s", "One jump, while 64 Mbit/s come in, s", HALF),
    ("watch", "second jump s", "The second of two jumps in a row, while 64 Mbit/s come in, s", HALF),
    ("watch", "still at the start s", "Film stood still in its first 45 s, s", LEVEL),
    ("watch", "still after a jump s", "Film stood still in 15 s after one jump, s", LEVEL),
    ("watch", "still after two jumps s", "Film stood still in 15 s after two jumps in a row, s", LEVEL),
    ("watch", "still s", "Film stood still, all three together, s", LEVEL),
    ("watch-512", "jump s", "One jump, while 64 Mbit/s come in, pieces of 512 KiB, s", HALF),
    ("watch-512", "second jump s", "The second of two jumps in a row, while 64 Mbit/s come in, pieces of 512 KiB, s", HALF),
    ("watch-512", "still at the start s", "Film stood still in its first 45 s, pieces of 512 KiB, s", LEVEL),
    ("watch-512", "still after a jump s", "Film stood still in 15 s after one jump, pieces of 512 KiB, s", LEVEL),
    ("watch-512", "still after two jumps s", "Film stood still in 15 s after two jumps in a row, pieces of 512 KiB, s", LEVEL),
    ("watch-512", "still s", "Film stood still, all three together, pieces of 512 KiB, s", LEVEL),
    ("full-tcp-1", "MiB/s", "4 GiB from 1 peer over TCP, MiB/s", LEVEL),
    ("full-tcp-5", "MiB/s", "4 GiB from 5 peers over TCP, MiB/s", LEVEL),
    ("full-tcp-50", "MiB/s", "4 GiB from 50 peers over TCP, MiB/s", LEVEL),
    ("full-mixed-5", "MiB/s", "1 GiB from 5 peers over uTP and over TCP, MiB/s", LEVEL),
    ("full-both-1", "MiB/s", "256 MiB from 1 peer that offers both, MiB/s", LEVEL),
    ("full-both-5", "MiB/s", "256 MiB from 5 peers that offer both, MiB/s", LEVEL),
    ("full-both-50", "MiB/s", "256 MiB from 50 peers that offer both, MiB/s", LEVEL),
    ("full-utp-5", "MiB/s", "256 MiB from 5 peers over uTP, MiB/s", LEVEL),
    ("disk", "MiB/s", "4 GiB from 5 peers over TCP to the disk, MiB/s", LEVEL),
    ("twenty", "s", "20 torrents of 160 MiB at once, s", LEVEL),
    ("web", "s", "1 GiB from a web seed, s", LEVEL),
    ("full-tcp-5", "verify MiB/s", "Checking 4 GiB again, MiB/s", LEVEL),
    ("disk", "verify MiB/s", "Checking 4 GiB again on the disk, MiB/s", LEVEL),
    ("CPU", None, None, None),
    ("launch", "rest cpu ms", "At rest, no downloads, ms a minute", HALF),
    ("launch", "rest cpu ms, 200", "At rest, 200 finished, ms a minute", HALF),
    ("launch", "rest cpu ms, 1,000", "At rest, 1,000 finished, ms a minute", HALF),
    ("watch", "cpu %", "A 40 Mbit/s film watched as it downloads, % of a core", HALF),
    ("slow-5", "cpu %", "Download held to 5 MB/s, 5 peers, % of a core", HALF),
    ("slow-50", "cpu %", "Download held to 5 MB/s, 50 peers, % of a core", HALF),
    ("full-tcp-1", "cpu s", "1 peer over TCP, s per GiB", HALF),
    ("full-tcp-5", "cpu s", "5 peers over TCP, s per GiB", HALF),
    ("full-tcp-50", "cpu s", "50 peers over TCP, s per GiB", HALF),
    ("full-mixed-5", "cpu s", "5 peers over uTP and over TCP, s per GiB", HALF),
    ("full-both-5", "cpu s", "5 peers that offer both, s per GiB", HALF),
    ("full-both-50", "cpu s", "50 peers that offer both, s per GiB", HALF),
    ("full-utp-5", "cpu s", "5 peers over uTP, s per GiB", HALF),
    ("disk", "cpu s", "5 peers over TCP to the disk, s per GiB", HALF),
    ("twenty", "cpu s", "20 torrents at once, s per GiB", HALF),
    ("web", "cpu s", "1 GiB from a web seed, s per GiB", HALF),
    ("full-tcp-5", "verify cpu s", "Checking 4 GiB again, s per GiB", HALF),
    ("launch", "search cpu ms", "One search, in the engine, ms", HALF),
    ("launch", "jobs cpu ms, 1,000", "One listing of 1,000, in the engine, ms", HALF),
]
for figure, title in (("memory MB", "Memory"), ("changed MB", "Memory it changed, which no other program can share or the system drop")):
    ROWS.append((title, None, None, None))
    ROWS += [(part, prefix + figure + suffix, name, THIRD) for part, prefix, suffix, name in (
        ("launch", "rest ", "", "At rest, no downloads, MB"),
        ("launch", "rest ", ", 200", "At rest, 200 finished, MB"),
        ("launch", "rest ", ", 1,000", "At rest, 1,000 finished, MB"),
        ("watch", "", "", "A 40 Mbit/s film watched as it downloads, MB"),
        ("slow-5", "", "", "Download held to 5 MB/s, 5 peers, MB"),
        ("slow-50", "", "", "Download held to 5 MB/s, 50 peers, MB"),
        ("full-tcp-1", "peak ", "", "4 GiB from 1 peer over TCP, peak MB"),
        ("full-tcp-5", "peak ", "", "4 GiB from 5 peers over TCP, peak MB"),
        ("full-tcp-50", "peak ", "", "4 GiB from 50 peers over TCP, peak MB"),
        ("full-mixed-5", "peak ", "", "1 GiB from 5 peers over uTP and over TCP, peak MB"),
        ("full-both-50", "peak ", "", "256 MiB from 50 peers that offer both, peak MB"),
        ("twenty", "peak ", "", "20 torrents at once, peak MB"),
        ("web", "peak ", "", "1 GiB from a web seed, peak MB"),
        ("full-tcp-5", "verify peak ", "", "Checking 4 GiB again, peak MB"),
        ("full-tcp-50", "after ", "", "60 s after a 4 GiB download, MB"),
        ("leak", "", "", "60 s after downloading and removing for 30 minutes, MB"),
    )]


class Seeds:
    """`count` peers in up to five processes. Each answers over TCP, over uTP or over both, or with `mixed` every other one over
    uTP alone and the rest over TCP alone. Each sends `limit` bytes of a torrent a second, or with 0 as fast as it can."""

    def __init__(self, torrents, way, count, limit=0, processes=5):
        self.ports = [SEEDERS + i for i in range(count)]
        self.processes = []
        for k in range(min(processes, count)):
            ports = ",".join(str(p) for p in self.ports[k::processes])
            its_way = ("utp", "tcp")[k % 2] if way == "mixed" else way
            self.processes.append(subprocess.Popen([sys.executable, HERE / "seeder.py", "seed", DATA, its_way, str(limit), ports, *torrents], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True))
        for p in self.processes:
            assert p.stdout.readline() == "ready\n"

    def __enter__(self):
        return self

    def __exit__(self, *_):
        for p in self.processes:
            p.kill()
            p.wait()

    def peers(self, count):
        return ",".join(f"127.0.0.1:{p}" for p in self.ports[:count])


def memory(pid):
    """Its memory now, in MB: `changed`, and `memory` with the parts of the program itself. The film's own pages in memory are neither."""
    of = {f[0]: int(f[1]) / 1024 for line in open(f"/proc/{pid}/status") if (f := line.split())[-1:] == ["kB"]}
    return {"changed MB": of["RssAnon:"], "memory MB": of["RssAnon:"] + of["RssFile:"]}


class Engine:
    def __init__(self, program, peers="", home="home", keep=False, folder=RAM, port=ENGINE, settings="", **more):
        self.program, self.port = str(program), port
        self.home, self.downloads = folder / home, folder / home / "dl"
        if not keep:
            shutil.rmtree(self.home, ignore_errors=True)
            (self.home / "run").mkdir(parents=True, mode=0o700)
            (self.home / "t/config").mkdir(parents=True)
            self.downloads.mkdir()
            (self.home / "t/config/config.yaml").write_text(settings)
        self.env = {
            "PATH": "/nonexistent", "LANG": "C.UTF-8", "HOME": str(self.home), "TORRENTIAL_HOME": f"{self.home}/t", "XDG_RUNTIME_DIR": f"{self.home}/run",
            "TORRENTIAL_TEST_NETWORK": "loopback", "TORRENTIAL_TEST_PEERS": peers, "TORRENTIAL_TEST_HTTP_PORT": str(port), "TORRENTIAL_TEST_DISK": "roomy", **more,
        }
        self.start()

    def start(self):
        began = time.perf_counter()
        log = self.home / "log"
        with open(log, "w") as f:
            self.process = subprocess.Popen([self.program, "engine", "run"], env=self.env, cwd=self.home, stdout=f, stderr=f)
        while True:
            try:
                self.jobs()
                break
            except OSError:
                assert self.process.poll() is None and time.perf_counter() - began < 30, f"{self.program} does not start in {self.home}: {log.read_text()[-2000:]}"
                time.sleep(0.001)
        self.up = (time.perf_counter() - began) * 1000
        self.samples, self.watching = [], True
        threading.Thread(target=self.watch, args=(self.process.pid,), daemon=True).start()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.watching = False
        self.process.terminate()
        self.process.wait(60)

    def watch(self, pid):
        while self.watching:
            try:
                self.samples.append(memory(pid))
            except (OSError, KeyError):
                return
            time.sleep(0.025)

    def memory(self, peak=False, prefix=""):
        """The peak or the median since the last call."""
        samples, self.samples = self.samples, []
        return {("peak " if peak else "").join((prefix, k)): (max if peak else statistics.median)(s[k] for s in samples) for k in samples[0]}

    def cpu(self):
        """The seconds of CPU of all its threads so far, to the microsecond."""
        return time.clock_gettime(~self.process.pid << 3 | 2)

    def ask(self, path, at=None):
        """The answer to a GET, whose body is still to be read, from byte `at` on."""
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=60)
        c.request("GET", path, headers={} if at is None else {"Range": f"bytes={at}-"})
        return c.getresponse()

    def film(self, id, at):
        """The film's bytes from `at` on, once the first is here, and how long that took."""
        began = time.perf_counter()
        body = self.ask(f"/{id}/0/{FILM}", at)
        assert body.status == 206, body.status
        start = body.read(1)
        took = time.perf_counter() - began
        start += body.read(16383)
        with open(DATA / FILM, "rb") as f:
            f.seek(at)
            assert start == f.read(16384), "wrong bytes"
        return body, took

    def jobs(self):
        jobs = json.loads(self.ask("/api/jobs").read())["jobs"]
        for j in jobs:
            assert j["state"] != "error", f"{self.program}: {json.dumps(j)}"
        return jobs

    def run(self, *arguments):
        r = subprocess.run([self.program, *arguments, "--json"], env=self.env, cwd=self.home, capture_output=True, text=True, timeout=900)
        assert r.returncode == 0, (arguments, r.stdout[-400:], r.stderr[-400:])
        return json.loads(r.stdout)

    def get(self, torrent):
        return self.run("get", str(torrent), "--dir", str(self.downloads))["reply"]["job"]["id"]

    def first_piece(self, within=120):
        until = time.time() + within
        while not verified((jobs := self.jobs())[0]):
            assert time.time() < until, f"{self.program} has no piece after {within} s: {json.dumps(jobs)[:2000]}"
            time.sleep(0.01)

    def finish(self, count=1, every=0.05, within=1200):
        until = time.time() + within
        while True:
            jobs = self.jobs()
            if sum(finished(j) for j in jobs) >= count:
                return
            assert time.time() < until, f"{self.program} did not finish {count} downloads in {within} s: {json.dumps(jobs)[:2000]}"
            time.sleep(every)


def verified(job):
    return (job.get("progress") or {}).get("verified") or 0


def finished(job):
    return "done" in json.dumps(job["state"])


def make(names, size, piece):
    """Files of `size` bytes nobody has seen before, and their torrents."""
    shutil.rmtree(DATA, ignore_errors=True)
    DATA.mkdir()
    for name in names:
        with open(DATA / name, "wb") as f:
            for at in range(0, size, 8 * MIB):
                f.write(os.urandom(min(8 * MIB, size - at)))
    subprocess.run([sys.executable, "-W", "ignore", HERE / "seeder.py", "make", DATA, str(piece), *names], check=True)
    return [DATA / f"{n}.torrent" for n in names]


def digest(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def median_ms(what, times=15):
    took = []
    for _ in range(times):
        began = time.perf_counter()
        what()
        took.append((time.perf_counter() - began) * 1000)
    return statistics.median(took)


class Sources(http.server.BaseHTTPRequestHandler):
    """Two search sources that answer at once, as recorded."""

    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True
    recorded = ROOT / "crates/search/tests/fixtures"
    answers = {"knaben": "knaben/v2-search-ubuntu.json", "apibay": "apibay/q.php-ubuntu.json"}

    def do_GET(self):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        body = (self.recorded / self.answers[self.path.split("/")[1]]).read_bytes()
        self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n" % len(body) + body)

    do_POST = do_GET

    def log_message(self, *_):
        pass


class WebSeed(http.server.BaseHTTPRequestHandler):
    """The film from a web server, as fast as it can."""

    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    def do_GET(self):
        with open(DATA / FILM, "rb") as f:
            size = os.fstat(f.fileno()).st_size
            asked = (self.headers.get("Range") or "bytes=0-").removeprefix("bytes=").split("-")
            at, last = int(asked[0]), min(int(asked[1] or size - 1), size - 1)
            self.wfile.write(b"HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Length: %d\r\nContent-Range: bytes %d-%d/%d\r\n\r\n" % (last - at + 1, at, last, size))
            while at <= last:
                at += os.sendfile(self.connection.fileno(), f.fileno(), at, last - at + 1)

    def log_message(self, *_):
        pass


SOURCES = {
    "settings": 'sources:\n  disabled: ["archlinux", "ubuntu", "debian", "archive.org", "academictorrents", "nyaa"]\n',
    "TORRENTIAL_TEST_ENDPOINTS": ",".join(f"{n}=http://127.0.0.1:{SITE}/{n}/" for n in Sources.answers),
}


def launch(bench):
    """Starting, listing, searching and resting, with no downloads and with 200 and 1,000 finished ones."""
    torrents = make([f"part{k:03}.bin" for k in range(1000)], 200_000, 16384)
    site = http.server.ThreadingHTTPServer(("127.0.0.1", SITE), Sources)
    threading.Thread(target=site.serve_forever, daemon=True).start()

    # A home remembers the port of its first engine.
    homes = {(name, count): ENGINE + k for k, (name, count) in enumerate(itertools.product(bench.programs, (0, 200, 1000)))}

    def prepare(name, count):
        with Engine(bench.programs[name], seeds.peers(2), f"home-{name}-{count}", port=homes[name, count], **SOURCES) as e:
            for t in torrents[:count]:
                e.get(t)
            e.finish(count, 0.5)

    with Seeds(torrents, "both", 2) as seeds, concurrent.futures.ThreadPoolExecutor() as all_at_once:
        list(all_at_once.map(lambda home: prepare(*home), homes))

    def once(name, program):
        r = {}
        for count, tag in ((0, ""), (200, ", 200"), (1000, ", 1,000")):
            with Engine(program, "", f"home-{name}-{count}", keep=True, port=homes[name, count], **SOURCES) as e:
                assert len(e.jobs()) == count
                r["engine up ms" + tag] = e.up
                r["status ms" + tag] = median_ms(lambda: e.run("status"))
                r["jobs ms" + tag] = median_ms(e.jobs)
                c = e.cpu()
                median_ms(e.jobs, 100)
                r["jobs cpu ms" + tag] = (e.cpu() - c) * 10
                if count == 0:
                    r["version ms"] = median_ms(lambda: subprocess.run([program, "--version"], env=e.env, capture_output=True), 30)

                    def search():
                        assert e.run("search", "ubuntu", "--fresh")["result"]["total"] > 100

                    r["search ms"] = median_ms(search)
                    c = e.cpu()
                    median_ms(search, 30)
                    r["search cpu ms"] = (e.cpu() - c) * 1000 / 30
                time.sleep(15)
                e.memory()
                c = e.cpu()
                time.sleep(30)
                r["rest cpu ms" + tag] = (e.cpu() - c) * 2000
                r.update({k + tag: v for k, v in e.memory(prefix="rest ").items()})
            r["first command ms" + tag] = median_ms(lambda: e.run("status"), 1)
            e.run("engine", "stop")
        return r

    bench.turns("launch", once)
    site.shutdown()
    site.server_close()


def play(bench, way):
    """A film nobody has yet, from 5 peers that send 200 Mbit/s together: from `get` to its first byte, and jumps in it."""
    [torrent] = make([FILM], GIB, 2 * MIB)

    def once(_, program):
        with Engine(program, seeds.peers(5)) as e:
            time.sleep(1)
            began = time.perf_counter()
            id = e.get(torrent)
            piece = []
            watcher = threading.Thread(target=lambda: (e.first_piece(), piece.append(time.perf_counter() - began)))
            watcher.start()
            body, _ = e.film(id, 0)
            r = {"plays s": time.perf_counter() - began}
            watcher.join()
            r["first piece s"] = piece[0]
            body.read(8 * MIB)
            body.close()
            body, r["jump s"] = e.film(id, GIB * 6 // 10)
            body.read(4 * MIB)
            body.close()
            e.film(id, GIB * 3 // 10)[0].close()
            body, r["second jump s"] = e.film(id, GIB * 85 // 100)
            body.close()
            return r

    with Seeds([torrent], way, 5, 5_000_000) as seeds:
        bench.turns(f"play-{way}", once)


def watch(bench, part, piece):
    """A film of 40 Mbit/s read at its own pace, while 5 peers send 64 Mbit/s together."""
    pace = 5_000_000

    def read(body, seconds):
        """Reads as a player does, and answers how long the film stood still."""
        began, got, late = time.perf_counter(), 0, 0
        while got < seconds * pace:
            got += len(body.read(65536))
            due = began + late + (got - 65536) / pace
            now = time.perf_counter()
            if now > due + 0.1:
                late += now - due
            elif due > now:
                time.sleep(due - now)
        body.close()
        return late

    def once(_, program):
        with Engine(program, seeds.peers(5)) as e:
            id = e.get(torrent)
            body, first = e.film(id, 0)
            e.memory()
            c, began = e.cpu(), time.perf_counter()
            still = [read(body, 45)]
            r = {"start s": first, "cpu %": (e.cpu() - c) / (time.perf_counter() - began) * 100, **e.memory()}
            body, r["jump s"] = e.film(id, size * 6 // 10)
            still.append(read(body, 15))
            e.film(id, size * 3 // 10)[0].close()
            body, r["second jump s"] = e.film(id, size * 85 // 100)
            still.append(read(body, 15))
            r.update({"still at the start s": still[0], "still after a jump s": still[1], "still after two jumps s": still[2], "still s": sum(still)})
            return r

    size = 2 * GIB
    [torrent] = make([FILM], size, piece)
    with Seeds([torrent], "mixed", 5, 8_000_000 // 5) as seeds:
        bench.turns(part, once)


def full(bench, way, count, size=4 * GIB, folder=RAM, part=None):
    """One film as fast as it comes. With 5 peers over TCP it is checked again, and with 50 the engine rests a minute after."""

    def once(_, program):
        with Engine(program, seeds.peers(count), folder=folder) as e:
            time.sleep(0.5)
            e.memory()
            c, began = e.cpu(), time.perf_counter()
            id = e.get(torrent)
            e.first_piece()
            first, had = time.perf_counter(), verified(e.jobs()[0])
            e.finish()
            now = time.perf_counter()
            r = {"first piece s": first - began, "MiB/s": (size - had) / MIB / (now - first), "cpu s": (e.cpu() - c) / (size / GIB), **e.memory(peak=True)}
            if way == "tcp" and count == 50:
                time.sleep(60)
                e.memory()
                time.sleep(2)
                r.update(e.memory(prefix="after "))
            assert digest(e.downloads / FILM) == right, "wrong bytes"
            if way == "tcp" and count == 5:
                e.memory()
                c = e.cpu()
                began = time.perf_counter()
                e.run("verify", id)
                e.finish(every=0.01)
                took = time.perf_counter() - began
                r.update({"verify MiB/s": size / MIB / took, "verify cpu s": (e.cpu() - c) / (size / GIB), **e.memory(peak=True, prefix="verify ")})
            shutil.rmtree(e.downloads)
            return r

    torrent = DATA / f"{FILM}.torrent"
    if not torrent.exists() or (DATA / FILM).stat().st_size != size:
        make([FILM], size, 2 * MIB)
    right = digest(DATA / FILM)
    with Seeds([torrent], way, count) as seeds:
        bench.turns(part or f"full-{way}-{count}", once)


def web(bench):
    """One film from a web seed alone."""
    [plain] = make([FILM], GIB, 2 * MIB)
    url = f"http://127.0.0.1:{SITE}/{FILM}".encode()
    # A file of its own, since `full` uses the other one again.
    torrent = DATA / "web.torrent"
    torrent.write_bytes(plain.read_bytes()[:-1] + b"8:url-list%d:%se" % (len(url), url))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", SITE), WebSeed)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    right = digest(DATA / FILM)

    def once(_, program):
        with Engine(program) as e:
            time.sleep(0.5)
            e.memory()
            c, began = e.cpu(), time.perf_counter()
            e.get(torrent)
            e.first_piece()
            r = {"first piece s": time.perf_counter() - began}
            e.finish()
            r.update({"s": time.perf_counter() - began, "cpu s": e.cpu() - c, **e.memory(peak=True)})
            assert digest(e.downloads / FILM) == right, "wrong bytes"
            return r

    bench.turns("web", once)
    server.shutdown()
    server.server_close()


def slow(bench, count):
    """One film from peers that send 5 MB/s together."""

    def once(_, program):
        with Engine(program, seeds.peers(count)) as e:
            e.get(torrent)
            e.first_piece()
            time.sleep(10)
            e.memory()
            c, began, had = e.cpu(), time.perf_counter(), verified(e.jobs()[0])
            time.sleep(40)
            took = time.perf_counter() - began
            return {"MB/s": (verified(e.jobs()[0]) - had) / 1e6 / took, "cpu %": (e.cpu() - c) / took * 100, **e.memory()}

    [torrent] = make([FILM], GIB, 2 * MIB)
    with Seeds([torrent], "mixed", count, 5_000_000 // count) as seeds:
        bench.turns(f"slow-{count}", once)


def twenty(bench):
    def once(_, program):
        with Engine(program, seeds.peers(5)) as e:
            time.sleep(0.5)
            e.memory()
            c, began = e.cpu(), time.perf_counter()
            for t in torrents:
                e.get(t)
            e.finish(20)
            return {"s": time.perf_counter() - began, "cpu s": (e.cpu() - c) / (20 * 160 / 1024), **e.memory(peak=True)}

    torrents = make([f"part{k:03}.bin" for k in range(20)], 160 * MIB, MIB)
    with Seeds(torrents, "tcp", 5) as seeds:
        bench.turns("twenty", once)


def leak(bench):
    """Both programs at once download and remove for half an hour. One run each."""

    def loop(name, program, port):
        with Engine(program, seeds.peers(5), f"home-{name}", port=port) as e:
            rounds, by, until = 0, {}, time.time() + bench.minutes * 60
            while time.time() < until:
                id = e.get(torrents[rounds % len(torrents)])
                e.finish(within=120)
                e.run("rm", id, "--delete")
                shutil.rmtree(e.home / "t/state/trash")
                rounds += 1
                by.setdefault(int((until - time.time()) // 300), []).append(memory(e.process.pid)["changed MB"])
            time.sleep(60)
            e.memory()
            time.sleep(2)
            r = {"rounds": rounds, "changed MB, by 5 minutes": [round(statistics.median(m), 1) for m in by.values()], "open files": len(os.listdir(f"/proc/{e.process.pid}/fd")), **e.memory()}
            bench.keep("leak", name, r)

    torrents = make([f"part{k:03}.bin" for k in range(8)], 64 * MIB, MIB)
    with Seeds(torrents, "tcp", 5) as seeds:
        with concurrent.futures.ThreadPoolExecutor() as pool:
            loops = [pool.submit(loop, name, program, ENGINE + k) for k, (name, program) in enumerate(bench.programs.items())]
        for one in loops:
            one.result()


PARTS = {
    "launch": launch,
    "play-mixed": lambda b: play(b, "mixed"),
    "play-both": lambda b: play(b, "both"),
    "play-tcp": lambda b: play(b, "tcp"),
    "watch": lambda b: watch(b, "watch", 2 * MIB),
    "watch-512": lambda b: watch(b, "watch-512", MIB // 2),
    "slow-5": lambda b: slow(b, 5),
    "slow-50": lambda b: slow(b, 50),
    "twenty": twenty,
    "full-tcp-1": lambda b: full(b, "tcp", 1),
    "full-tcp-5": lambda b: full(b, "tcp", 5),
    "full-tcp-50": lambda b: full(b, "tcp", 50),
    "disk": lambda b: full(b, "tcp", 5, folder=WORK / "disk", part="disk"),
    "full-mixed-5": lambda b: full(b, "mixed", 5, GIB),
    "full-both-1": lambda b: full(b, "both", 1, 256 * MIB),
    "full-both-5": lambda b: full(b, "both", 5, 256 * MIB),
    "full-both-50": lambda b: full(b, "both", 50, 256 * MIB),
    "full-utp-5": lambda b: full(b, "utp", 5, 256 * MIB),
    "web": web,
    "leak": leak,
}


class Bench:
    def __init__(self, old, new, runs, minutes):
        self.programs, self.runs, self.minutes = {"0.8.1": old, "new": new}, runs, minutes
        self.id = {name: digest(p)[:12] for name, p in self.programs.items()}
        self.path = WORK / "results.jsonl"

    def keep(self, part, name, figures):
        with open(self.path, "a") as f:
            f.write(json.dumps({"part": part, "program": self.id[name], "at": time.strftime("%F %T"), "figures": figures}) + "\n")
        print(f"{part:13} {name:6}", ", ".join(f"{k} {v if isinstance(v, list) else round(v, 2)}" for k, v in figures.items()), file=sys.stderr, flush=True)

    def turns(self, part, once):
        for i in range(self.runs):
            for name in list(self.programs)[:: 1 if i % 2 == 0 else -1]:
                self.keep(part, name, once(name, self.programs[name]))

    def table(self):
        results = [json.loads(line) for line in open(self.path)] if self.path.exists() else []

        def of(name, part, figure):
            return [r["figures"][figure] for r in results if r["program"] == self.id[name] and r["part"] == part and figure in r["figures"]]

        def shown(values):
            m = statistics.median(values)
            digits = 0 if m >= 100 else 1 if m >= 10 else 2
            return f"{m:.{digits}f} ({min(values):.{digits}f} to {max(values):.{digits}f})"

        print("Medians, with the lowest and highest run. A difference is sure when no run of one program reaches the other's.")
        for part, figure, name, target in ROWS:
            if figure is None:
                print(f"\n### {part}\n\n| | 0.8.1 | New | New against 0.8.1 | Target | Met | Sure |\n|---|---|---|---|---|---|---|")
                continue
            old, new = of("0.8.1", part, figure), of("new", part, figure)
            if not old or not new:
                print(f"| {name} | | | not measured | {target[0]} | | |")
                continue
            a, b = statistics.median(old), statistics.median(new)
            faster = name.endswith("MiB/s")
            share = b / a if a else float("inf") if b else 1
            met = (share >= 1 if faster else share <= 1) if target is LEVEL else share <= target[1]
            sure = max(old) < min(new) or max(new) < min(old)
            print(f"| {name} | {shown(old)} | {shown(new)} | {share:.2f}x | {target[0]} | {'yes' if met else '**no**'} | {'yes' if sure and min(len(old), len(new)) > 2 else 'no'} |")


def main():
    a = argparse.ArgumentParser(description=__doc__, epilog="parts: " + ", ".join(PARTS))
    a.add_argument("--old", type=Path, default=WORK / "0.8.1")
    a.add_argument("--new", type=Path, default=ROOT / f"target/blood/torrential-{os.uname().machine}-unknown-linux-musl")
    a.add_argument("--runs", type=int, default=5)
    a.add_argument("--only", default=",".join(PARTS), help="parts, with commas between")
    a.add_argument("--minutes", type=float, default=30, help="how long the leak part goes on")
    a.add_argument("--table", action="store_true", help="measure nothing")
    o = a.parse_args()
    bench = Bench(o.old.resolve(), o.new.resolve(), o.runs, o.minutes)
    if not o.table:
        for part in o.only.split(","):
            PARTS[part](bench)
    bench.table()


main()
