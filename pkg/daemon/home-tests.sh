#!/bin/bash
# Runs the tests that need a home network, in a network of their own where this machine is 192.168.1.23 and a TV may be
# 192.168.1.40, both on the loopback interface. Nothing reaches the real network. An ordinary `blood test` skips them and
# says so, because Blood decides what to skip before a test runs.
#
#   pkg/daemon/home-tests.sh [-k TEXT]
#
# They run from a copy of the repository in ~/.cache, without their @skip lines.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
# Kept between runs, so only what changed is built again. It cannot be inside .blood, where Blood refuses a second store.
copy=${XDG_CACHE_HOME:-$HOME/.cache}/torrential-home-tests/$(printf %s "$root" | cksum | cut -d' ' -f1)
mkdir -p "$copy"
find "$copy" -mindepth 1 -maxdepth 1 ! -name .blood -exec rm -rf {} +
(cd "$root" && git ls-files -z --cached --others --exclude-standard | tar -c --null -T - --ignore-failed-read 2>/dev/null) | tar -x -C "$copy"
tests=$(cd "$copy" && grep -rl --include='*_tests.blood' '^@skip("needs a home network of its own' pkg)
(cd "$copy" && sed -i '/^@skip("needs a home network of its own/d' $tests)
cd "$copy"
unshare -rn bash -c 'ip link set lo up && ip addr add 192.168.1.23/24 dev lo scope global && ip addr add 192.168.1.40/24 dev lo scope global && exec blood test "$@"' _ $tests --tag home "$@"
