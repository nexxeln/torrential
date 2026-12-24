"""The other side of the bench, on libtorrent.
  seeder.py make DIR PIECE_LENGTH NAME...           makes DIR/NAME.torrent for each file
  seeder.py seed DIR WAY LIMIT PORTS TORRENT...     seeds every torrent from a session on each port, over WAY: tcp, utp or both,
                                                    at LIMIT bytes a second for each torrent, or as fast as it can with 0"""
import os
import sys

import libtorrent as lt


def make(folder, piece, names):
    for name in names:
        files = lt.file_storage()
        lt.add_files(files, f"{folder}/{name}")
        made = lt.create_torrent(files, piece, lt.create_torrent.v1_only)
        lt.set_piece_hashes(made, folder)
        with open(f"{folder}/{name}.torrent", "wb") as f:
            f.write(lt.bencode(made.generate()))


def session(port, way, fast):
    # Bandwidth under a limit is handed out once a tick, and every half second would show in each figure.
    s = lt.session({
        "listen_interfaces": f"127.0.0.1:{port}", "enable_dht": False, "enable_lsd": False, "enable_upnp": False, "enable_natpmp": False,
        "allow_multiple_connections_per_ip": True, "unchoke_slots_limit": -1, "connections_limit": 2000,
        "max_allowed_in_request_queue": 4000,
        "enable_incoming_utp": way != "tcp", "enable_incoming_tcp": way != "utp", "enable_outgoing_utp": False, "enable_outgoing_tcp": False,
        "alert_mask": 0, "tick_interval": 10,
    })
    # A seed as fast as the engine keeps more ready to send. One under a limit has the buffer other peers have, or what it
    # is asked for now would wait behind seconds of what it was asked for before.
    if fast:
        s.apply_settings({"send_buffer_watermark": 8 << 20, "send_buffer_low_watermark": 1 << 20})
    return s


def seed(folder, way, limit, ports, torrents):
    sessions = [session(p, way, limit == 0) for p in ports]
    handles = []
    for s in sessions:
        for t in torrents:
            add = lt.add_torrent_params()
            add.ti = lt.torrent_info(t)
            add.save_path = folder
            add.flags = (add.flags | lt.torrent_flags.seed_mode) & ~lt.torrent_flags.auto_managed & ~lt.torrent_flags.paused
            add.upload_limit = limit or -1
            handles.append(s.add_torrent(add))
    print("ready", flush=True)
    sys.stdin.read()
    os._exit(0)


if sys.argv[1] == "make":
    make(sys.argv[2], int(sys.argv[3]), sys.argv[4:])
else:
    seed(sys.argv[2], sys.argv[3], int(sys.argv[4]), [int(p) for p in sys.argv[5].split(",")], sys.argv[6:])
