#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Unpacks the file that package.sh made, starts the app from it, and checks that
# the app is still running after a few seconds. The app exits by itself if it
# can't open its window.
set -euo pipefail
cd "$(dirname "$0")/.."

shopt -s nullglob
packages=(dist/tx-workshop-*.{dmg,zip,tar.gz})
if [ ${#packages[@]} -ne 1 ]; then
    echo "Expected one package in dist/, found ${#packages[@]}. Run scripts/package.sh first." >&2
    exit 1
fi
package=${packages[0]}
unpacked=$(mktemp -d)
pid=

clean_up() {
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    case $package in
        *.dmg) hdiutil detach -quiet -force "$unpacked" || true ;;
    esac
    rm -rf "$unpacked" || true
}
trap clean_up EXIT

case $package in
    *.dmg)
        hdiutil attach -quiet -nobrowse -readonly -mountpoint "$unpacked" "$package"
        app="$unpacked/TX Workshop.app/Contents/MacOS/tx-workshop"
        codesign --verify --strict "$unpacked/TX Workshop.app"
        ;;
    *.zip)
        powershell.exe -NoProfile -Command \
            "Expand-Archive -Path '$package' -DestinationPath '$(cygpath -w "$unpacked")'"
        app="$unpacked/$(basename "$package" .zip)/tx-workshop.exe"
        ;;
    *.tar.gz)
        tar -C "$unpacked" -xzf "$package"
        app="$unpacked/$(basename "$package" .tar.gz)/tx-workshop"
        ;;
esac

echo "Starting the app from $package"
"$app" &
pid=$!
for _ in $(seq 15); do
    sleep 1
    if ! kill -0 "$pid" 2>/dev/null; then
        status=0
        wait "$pid" || status=$?
        pid=
        echo "The app stopped by itself, with exit code $status." >&2
        exit 1
    fi
done
echo "The app started and kept running."
