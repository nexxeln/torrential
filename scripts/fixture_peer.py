"""Private test index, tracker and seed. No external trackers, peers or media."""
from hashlib import sha1
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import socket
from socketserver import StreamRequestHandler, ThreadingTCPServer
import struct
import threading
import time
from urllib.parse import parse_qs, urlsplit


def encode(value):
    if isinstance(value, dict):
        return b"d" + b"".join(encode(k) + encode(value[k]) for k in sorted(value)) + b"e"
    if isinstance(value, list):
        return b"l" + b"".join(map(encode, value)) + b"e"
    if isinstance(value, int):
        return f"i{value}e".encode()
    if isinstance(value, str):
        value = value.encode()
    return str(len(value)).encode() + b":" + value


root = Path("/fixture")
movie = "Orchard Test (2025)"
files = [(movie + ".mp4", (root / "sample.mp4").read_bytes()),
         (movie + ".en.srt", b"1\n00:00:00,000 --> 00:00:01,000\nTest\n"),
         ("Second (2025).mp4", (root / "second.mp4").read_bytes())]
data = b"".join(content for _, content in files)
piece = 16384
blocks = [data[i:i + piece] for i in range(0, len(data), piece)]
info = {"files": [{"length": len(content), "path": [name]} for name, content in files],
        "name": movie, "piece length": piece, "private": 1,
        "pieces": b"".join(sha1(block).digest() for block in blocks)}
ip = socket.gethostbyname(socket.gethostname())
base = f"http://{ip}:8123"
releases = {}
torrents = {}
digests = set()
for key, title in enumerate(["Orchard Test", "Copper", "Willow", "Hilltop", "Meadow"]):
    meta = dict(info, name=f"{title} (2025)")
    digest = sha1(encode(meta)).digest()
    digests.add(digest)
    link = f"/{key}.torrent"
    torrents[link] = encode({"announce": base + "/announce", "info": meta})
    releases[title.lower()] = f"""<rss xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel><item>
<title>{title} 2025 1080p</title><link>{base}{link}</link>
<size>{len(data)}</size><category>2000</category>
<torznab:attr name="infohash" value="{digest.hex()}"/>
<torznab:attr name="seeders" value="1"/></item></channel></rss>""".encode()


class Index(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/announce"):
            body = encode({"interval": 10, "complete": 1, "incomplete": 1,
                           "peers": socket.inet_aton(ip) + struct.pack(">H", 6881)})
        elif self.path in torrents:
            body = torrents[self.path]
        else:
            query = parse_qs(urlsplit(self.path).query).get("q", [""])[0].lower()
            body = releases.get(query, releases["orchard test"])
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class Seed(StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(60)
        hello = self.rfile.read(68)
        digest = hello[28:48]
        if digest not in digests:
            return
        self.wfile.write(hello[:20] + bytes(8) + digest + b"-DT0001-abcdefghijkl")
        bits = ((1 << len(blocks)) - 1) << (-len(blocks) % 8)
        self.message(5, bits.to_bytes((len(blocks) + 7) // 8, "big"))
        self.message(1, b"")
        while header := self.rfile.read(4):
            size, = struct.unpack(">I", header)
            if size > 65536:
                return
            message = self.rfile.read(size)
            if len(message) == 13 and message[0] == 6:
                index, start, length = struct.unpack(">III", message[1:])
                while not (root / "release").exists():
                    time.sleep(.1)
                self.message(7, message[1:9] + blocks[index][start:start + length])

    def message(self, kind, body):
        self.wfile.write(struct.pack(">IB", 1 + len(body), kind) + body)


server = ThreadingTCPServer(("", 6881), Seed)
threading.Thread(target=server.serve_forever, daemon=True).start()
ThreadingHTTPServer(("", 8123), Index).serve_forever()
