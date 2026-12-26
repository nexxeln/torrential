#!/bin/sh
# Writes the built web app into a folder: pkg/wasm/build.sh OUT
#
# The engine lets browsers keep everything under /assets/ for good, so each name there holds a hash of what
# is in the file. The styles are compiled already: pkg/web/app.css says how.
set -eu
[ $# = 1 ] || { echo "usage: pkg/wasm/build.sh OUT" >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Moves a file into assets/ under its name and hash, and prints that name.
keep() {
  hash=$({ sha256sum "$1" 2>/dev/null || shasum -a 256 "$1"; } | cut -c1-10)
  base=$(basename "$1")
  name="${base%.*}-$hash.${base##*.}"
  mv "$1" "$out/assets/$name"
  chmod 644 "$out/assets/$name"
  echo "$name"
}

# Puts $3 where $2 is in the file $1, which must hold it.
name_in() {
  grep -qF "$2" "$1" || { echo "pkg/wasm/build.sh: $1 does not name $2" >&2; exit 1; }
  sed "s|$2|$3|g" "$1" > "$work/named"
  mv "$work/named" "$1"
}

# LLVM 20 crashes on WebAssembly for the CPU a release names for the program itself.
unset BLOOD_CPU
blood build wasm --target wasm32-unknown-unknown --emit cdylib --opt z --strip-blame -o "$work/app.wasm"
# Binaryen's optimiser takes off another seventh. The features are the ones Blood's own output has: with all of them on, it
# writes a form of WebAssembly no browser reads yet.
if command -v wasm-opt > /dev/null; then
  wasm-opt -Oz -Oz --low-memory-unused --enable-bulk-memory --enable-bulk-memory-opt --enable-sign-ext \
    --enable-nontrapping-float-to-int --enable-mutable-globals --enable-simd --enable-multivalue \
    "$work/app.wasm" -o "$work/small.wasm"
  mv "$work/small.wasm" "$work/app.wasm"
else
  echo "pkg/wasm/build.sh: no wasm-opt (Binaryen) here, so the web app comes out a seventh larger" >&2
fi
cp pkg/web/index.html pkg/wasm/boot.js pkg/web/assets/app.css pkg/web/assets/InterVariable.woff2 "$work/"
rm -rf "$out/assets" "$out/index.html"
mkdir "$out/assets"

font=$(keep "$work/InterVariable.woff2")
wasm=$(keep "$work/app.wasm")
name_in "$work/app.css" InterVariable.woff2 "$font"
name_in "$work/boot.js" app.wasm "$wasm"
css=$(keep "$work/app.css")
boot=$(keep "$work/boot.js")
name_in "$work/index.html" /assets/app.css "/assets/$css"
name_in "$work/index.html" /assets/boot.js "/assets/$boot"
mv "$work/index.html" "$out/index.html"
cp pkg/web/account.html pkg/web/account.css pkg/web/account.js pkg/web/library.html pkg/web/library.js "$out/"
name_in "$out/library.html" /assets/app.css "/assets/$css"
name_in "$out/library.html" /assets/boot.js "/assets/$boot"
name_in "$out/account.js" /assets/app.css "/assets/$css"
chmod 644 "$out/index.html"
