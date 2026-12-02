#!/usr/bin/env bash
# Prints the whole GB (GiB) free on the disk holding PATH. POSIX `df -Pk`, so it runs on macOS and
# Linux alike (`df -g` is BSD-only). Exits non-zero, printing nothing, when PATH can't be measured.
set -u -o pipefail
[ $# -eq 1 ] || { echo "usage: free_gb.sh PATH" >&2; exit 64; }
kb=$(df -Pk "$1" 2>/dev/null | awk 'NR==2 {print $4}') || exit 1
[ -n "$kb" ] || exit 1
echo $((kb / 1048576))
