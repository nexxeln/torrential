#!/bin/bash
# What has to be run on a Mac before the Blood torrential can replace 0.8.1 there. It builds the release, so it needs what
# pkg/README.md lists, and an Apple silicon Mac with macOS 14 or newer.
#   pkg/checks/macos.sh             everything that leaves the Mac as it was
#   pkg/checks/macos.sh --service   also installs, starts and removes the login service of this user, which a machine where
#                                   torrential is in use must not do
# It stops at the first thing that fails.
set -euo pipefail
cd "$(dirname "$0")/../.."
[ "$(uname -s) $(uname -m)" = "Darwin arm64" ] || { echo "this is not an Apple silicon Mac" >&2; exit 1; }
work=$(mktemp -d)
export TORRENTIAL_HOME=$work/home
bin=$work/torrential
trap 'TORRENTIAL_HOME=$work/home "$bin" engine stop >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
say() { printf '\n== %s\n' "$*"; }

say "the release: only system libraries, for macOS 14.0"
pkg/release.sh
tar -xzf dist/torrential-aarch64-apple-darwin.tar.gz -C "$work"
codesign --verify --strict "$bin"
"$bin" --version

say "the parts only macOS has"
blood build checks.main -o "$work/checks"
"$work/checks"

say "an engine starts, serves the web app and stops"
"$bin" status
"$bin" engine status
address=$("$bin" engine status --json | sed -n 's/.*"address":"\([^"]*\)".*/\1/p')
curl -fsS "$address/" | grep -q '<html'
"$bin" doctor || true
"$bin" engine stop

say "install.sh takes this build"
(cd dist && exec python3 -m http.server 8765 --bind 127.0.0.1 >/dev/null 2>&1) &
server=$!
sleep 1
sed 's|^  url=https://github.com/.*/latest/download$|  url=http://127.0.0.1:8765|' install.sh > "$work/install.sh"
TORRENTIAL_INSTALL_DIR=$work/bin sh "$work/install.sh"
kill "$server"

if [ "${1:-}" = --service ]; then
  say "launchd starts the engine at login"
  "$work/bin/torrential" engine install
  launchctl print "gui/$(id -u)/dev.torrential.engine" | grep -q 'state = running'
  "$work/bin/torrential" engine status
  "$work/bin/torrential" engine uninstall
  ! launchctl print "gui/$(id -u)/dev.torrential.engine" >/dev/null 2>&1
fi

say "every test"
pkg/check.sh
unset TORRENTIAL_HOME
for package in core host fetch search daemon torrents tui cli; do blood test "pkg/$package"; done

say "all of it passed"
