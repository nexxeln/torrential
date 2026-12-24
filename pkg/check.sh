#!/bin/sh
# Checks every package of torrential. A bare `blood check` also checks btorrent's own tests, which only its workspace can.
cd "$(dirname "$0")/.." && exec blood check $(dirname pkg/*/package.blood) "$@"
