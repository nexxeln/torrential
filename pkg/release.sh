#!/bin/sh
# Builds a release of the Blood torrential, as scripts/release.sh builds one of the Rust torrential.
#   pkg/release.sh            for this machine: dist/torrential-<target>.tar.gz and its .sha256
#   pkg/release.sh TARGET     for another Linux: x86_64-unknown-linux-musl or aarch64-unknown-linux-musl
#   pkg/release.sh windows    dist/windows, from which pkg/release.ps1 makes the zip on Windows
# It needs Blood, clang, lld, wasm-ld and wasm-opt as pkg/README.md says, and Docker and Python 3 for the Linux builds.
set -eu
cd "$(dirname "$0")/.."

case "$(uname -s) $(uname -m)" in
  "Darwin arm64") here=aarch64-apple-darwin ;;
  "Linux x86_64") here=x86_64-unknown-linux-musl ;;
  "Linux aarch64") here=aarch64-unknown-linux-musl ;;
  *)
    echo "release.sh builds on macOS arm64 or Linux arm64 or x86_64, not $(uname -s) $(uname -m)" >&2
    exit 1
    ;;
esac
target=${1:-$here}
case "$target" in
  "$here" | *-unknown-linux-musl | windows) ;;
  *)
    echo "usage: pkg/release.sh [x86_64-unknown-linux-musl | aarch64-unknown-linux-musl | windows]" >&2
    exit 2
    ;;
esac

# Without it pkg/wasm/build.sh goes on with a larger web app, which is no release.
command -v wasm-opt > /dev/null || {
  echo "release.sh needs wasm-opt, of Binaryen 134, on the path to make the web app small. pkg/README.md says how to get it." >&2
  exit 1
}

work=$PWD/target/blood
mkdir -p "$work" dist
pkg/wasm/build.sh "$work/web"
pkg/assets/embed.sh "$work/web"

# The headers and libraries of Alpine's musl, and the four files of its gcc that a static link needs.
musl() {
  root=$work/musl-$1
  [ -f "$root/usr/include/$1-linux-musl/stdlib.h" ] || docker run --rm -v "$work:/work" -e ARCH="$1" -e OWNER="$(id -u):$(id -g)" alpine:3.24 sh -euc '
    root=/work/musl-$ARCH
    rm -rf "$root" /all
    apk add --quiet --root /all --initdb --arch "$ARCH" --keys-dir "/usr/share/apk/keys/$ARCH" \
      --repositories-file /etc/apk/repositories --no-scripts musl-dev linux-headers gcc >&2
    lib=$root/usr/lib/$ARCH-linux-musl
    mkdir -p "$lib" "$root/usr/include"
    cp -R /all/usr/include "$root/usr/include/$ARCH-linux-musl"
    cp /all/usr/lib/*crt*.o "$lib/"
    for name in c m dl pthread rt util; do cp "/all/usr/lib/lib$name.a" "$lib/"; done
    for file in crtbeginT.o crtend.o libgcc.a libgcc_eh.a; do
      cp "/all/usr/lib/gcc/$ARCH-alpine-linux-musl"/*/$file "$lib/"
    done
    chown -R "$OWNER" "$root"
  '
  echo "$root"
}

# Blood builds for a CPU with AVX2 unless told otherwise, and 0.8.1 runs on every x86-64 and arm64 one.
bin=$work/torrential-$target
case "$target" in
  windows)
    # Blood links with a C runtime that a fresh Windows may lack, so it stops at LLVM IR here and release.ps1 does the rest.
    rm -rf dist/windows
    mkdir -p dist/windows
    for program in cli checks; do
      BLOOD_CPU=generic blood build $program.main --release --target x86_64-pc-windows-msvc --emit ir -o "dist/windows/$program"
    done
    cp pkg/release.ps1 pkg/torrential.manifest pkg/checks/windows.ps1 install.ps1 LICENSE dist/windows/
    cat vendor/btorrent/THIRD-PARTY-NOTICES pkg/host/mozilla-notice.txt > dist/windows/THIRD-PARTY-NOTICES
    echo "copy dist/windows to a Windows machine and run release.ps1 in it"
    exit 0
    ;;
  *-apple-darwin)
    # Blood waits for threads with a call that macOS has since 14.4, and heeds the variable only beside a named target.
    MACOSX_DEPLOYMENT_TARGET=14.4 blood build cli.main --release --target macos-arm64 -o "$bin"
    if otool -L "$bin" | tail -n +2 | grep -Ev '^[[:space:]]+(/usr/lib/|/System/)'; then
      echo "$bin links a library outside /usr/lib and /System" >&2
      exit 1
    fi
    minos=$(vtool -show-build "$bin" | awk '$1 == "minos" { print $2 }')
    if [ "$minos" != 14.4 ]; then
      echo "$bin needs macOS $minos, not 14.4" >&2
      exit 1
    fi
    ;;
  *-linux-musl)
    BLOOD_MUSL_SYSROOT=$(musl "${target%%-*}")
    export BLOOD_MUSL_SYSROOT
    # pkg/order/cc has the few functions that take most of the time compiled for speed, and puts those an engine runs
    # first in the program. Without --strip-blame the program is 1.8 MB larger and its error traces name their lines.
    ORDER_CC=${BLOOD_CC:-clang} BLOOD_CC=$PWD/pkg/order/cc BLOOD_CPU=generic \
      blood build cli.main --opt z --strip-blame --target "$target" -o "$bin"
    case "$(file "$bin")" in
      *"statically linked, stripped"*) ;;
      *)
        file "$bin" >&2
        echo "$bin is not statically linked and stripped" >&2
        exit 1
        ;;
    esac
    ;;
esac

asset=torrential-$target.tar.gz
stage=$(mktemp -d)
cp "$bin" "$stage/torrential"
cp LICENSE vendor/btorrent/THIRD-PARTY-NOTICES "$stage/"
tar -czf "dist/$asset" -C "$stage" torrential LICENSE THIRD-PARTY-NOTICES
rm -rf "$stage"

cd dist
{ sha256sum "$asset" 2>/dev/null || shasum -a 256 "$asset"; } > "$asset.sha256"
cat "$asset.sha256"
