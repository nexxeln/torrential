#!/bin/sh
# embed.sh DIR: has the next build of `torrential` carry the built web app in DIR.
set -eu
dist=$(cd "$1" && pwd)
[ -f "$dist/index.html" ] || { echo "$dist has no index.html, so it is not a built web app" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
rm -rf "$here/built"
mkdir -p "$here/built"
n=0
table=
cd "$dist"
for path in $(find . -type f | LC_ALL=C sort); do
    cp "$path" "$here/built/$n.bin"
    echo "/* $({ sha256sum "$path" 2>/dev/null || shasum -a 256 "$path"; } | cut -d' ' -f1) */"
    echo "static const unsigned char f$n[] = {"
    echo "#embed \"$n.bin\""
    echo "};"
    table="$table    {\"${path#.}\", f$n, sizeof f$n},
"
    n=$((n + 1))
done > "$here/built/table.h"
{
    echo "static const struct file files[] = {"
    printf '%s' "$table"
    echo "};"
    echo "static const uint32_t count = $n;"
} >> "$here/built/table.h"
