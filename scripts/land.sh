#!/bin/sh
# Rebase this workspace's branch onto main and fast-forward the main bookmark.
set -eu

pending="$(jj log --no-graph -r 'main..@ & ~empty()' -T 'commit_id ++ "\n"')"
if [ -z "$pending" ]; then
  echo "Nothing to land." >&2
  exit 1
fi

jj rebase -b @ -d main

if [ -n "$(jj log --no-graph -r 'main..@ & conflicts()' -T '"x"')" ]; then
  echo "conflicts: resolve them, then run jj land again" >&2
  exit 1
fi

jj bookmark move main --to 'heads(main..@ & ~empty())'
jj new main
