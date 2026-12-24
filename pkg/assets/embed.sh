#!/bin/sh
# embed.sh DIR: has the next build of `torrential` carry the built web app in DIR, packed with gzip where that saves a
# tenth or more.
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
    gzip -9nc "$path" > "$here/built/$n.bin"
    packed=1
    if [ "$(($(wc -c < "$here/built/$n.bin") * 10))" -gt "$(($(wc -c < "$path") * 9))" ]; then
        cp "$path" "$here/built/$n.bin"
        packed=0
    fi
    echo "/* $({ sha256sum "$path" 2>/dev/null || shasum -a 256 "$path"; } | cut -d' ' -f1) */"
    echo "static const unsigned char f$n[] = {"
    echo "#embed \"$n.bin\""
    echo "};"
    table="$table    {\"${path#.}\", f$n, sizeof f$n, $packed},
"
    n=$((n + 1))
done > "$here/built/table.h"
{
    echo "static const struct file files[] = {"
    printf '%s' "$table"
    echo "};"
    echo "static const uint32_t count = $n;"
} >> "$here/built/table.h"
