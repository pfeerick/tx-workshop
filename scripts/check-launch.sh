#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Starts the app that package.sh packed and checks that it is still running
# after a few seconds. The app exits by itself if it can't open its window.
set -euo pipefail
cd "$(dirname "$0")/.."

shopt -s nullglob
apps=(
    dist/tx-workshop-linux-*/tx-workshop
    dist/tx-workshop-windows-*/tx-workshop.exe
    "dist/tx-workshop-macos-"*"/TX Workshop.app/Contents/MacOS/tx-workshop"
)
if [ ${#apps[@]} -ne 1 ]; then
    echo "Expected one packed app in dist/, found ${#apps[@]}. Run scripts/package.sh first." >&2
    exit 1
fi

echo "Starting ${apps[0]}"
"${apps[0]}" &
pid=$!
for _ in $(seq 15); do
    sleep 1
    if ! kill -0 "$pid" 2>/dev/null; then
        status=0
        wait "$pid" || status=$?
        echo "The app stopped by itself, with exit code $status." >&2
        exit 1
    fi
done
kill "$pid"
wait "$pid" 2>/dev/null || true
echo "The app started and kept running."
