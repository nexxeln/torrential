#!/bin/bash
# Measures this torrential against 0.8.1 with real torrents from peers on this machine, and prints one table.
#   pkg/release.sh && pkg/bench/run.sh                  everything, 5 runs of each program in turns: about 2 hours
#   pkg/bench/run.sh --runs 3 --only play,launch        some of it; bench.py lists the parts
#   pkg/bench/run.sh --new PROGRAM --old PROGRAM        other programs
#   pkg/bench/run.sh --table                            the table again, from the results so far
# Results of earlier runs with the same two programs count too. It runs on Linux, in a network of its own and on files in
# memory, and needs uv, 14 GB of memory, 6 GB of disk, and nothing else busy on the machine.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$PWD/target/bench
mkdir -p "$work/ram"
[ -x "$work/python/bin/python" ] || { uv venv -q --seed "$work/python" && uv pip install -q --python "$work/python/bin/python" libtorrent==2.1.3; }
if [ ! -x "$work/0.8.1" ]; then
  target=$(uname -m)-unknown-linux-musl
  curl -fsSL "https://github.com/nexxeln/torrential/releases/download/v0.8.1/torrential-$target.tar.gz" | tar -xz -C "$work" --one-top-level=old
  find "$work/old" -name torrential -type f -exec cp {} "$work/0.8.1" \;
fi
exec unshare -rnm sh -c 'ip link set lo up; mount -t tmpfs -o size=11g ram "$0/ram"; exec "$0/python/bin/python" pkg/bench/bench.py "$@"' "$work" "$@"
