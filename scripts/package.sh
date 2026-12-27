#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds the release app for this computer and packs it, ready to run, in dist/.
# Needs Python 3. On Windows, run it from Git Bash.
set -euo pipefail
cd "$(dirname "$0")/.."

host=$(rustc -vV | sed -n 's/^host: //p')
version=$(cargo pkgid -p tx-workshop | sed 's/.*[#@]//')

case $host in
    x86_64-*) arch=x64 ;;
    aarch64-*) arch=arm64 ;;
    *) echo "Unsupported processor: $host" >&2; exit 1 ;;
esac
case $host in
    *-apple-darwin) os=macos ;;
    *-windows-msvc) os=windows ;;
    *-linux-gnu) os=linux ;;
    *) echo "Unsupported system: $host" >&2; exit 1 ;;
esac

# The oldest macOS that the app is built for.
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-12.0}

cargo build --release --locked -p tx-workshop
built=${CARGO_TARGET_DIR:-target}/release

name=tx-workshop-$os-$arch
rm -rf "dist/$name" "dist/$name".{dmg,zip,tar.gz}
mkdir -p "dist/$name"
cp LICENSE README.md "dist/$name/"

# The licences of everything inside the app, which most of them ask for.
# On Windows, python3 can be a stub that only opens the Microsoft Store.
python=python3
"$python" --version >/dev/null 2>&1 || python=python
licences="dist/$name/licences"
mkdir -p "$licences"
"$python" scripts/collect-licences.py "$host" "$licences/LIBRARY-LICENCES.html"
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" \
    "$licences/RUST-LIBRARY-LICENCES.html"

case $os in
    macos)
        # A program that uses this doesn't start before macOS 14.2. crates/sound has
        # a stand-in for it, which must keep working when cpal is updated.
        if nm -u "$built/tx-workshop" | grep ProcessTap; then
            echo "The app would need macOS 14.2" >&2
            exit 1
        fi
        app="dist/$name/TX Workshop.app"
        mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
        cp "$built/tx-workshop" "$app/Contents/MacOS/"
        # Also inside the app, because people move it out of this folder.
        cp -R LICENSE "$licences" "$app/Contents/Resources/"
        sed -e "s/@VERSION@/$version/" -e "s/@MACOS_VERSION@/$MACOSX_DEPLOYMENT_TARGET/" \
            packaging/macos/Info.plist > "$app/Contents/Info.plist"
        plutil -lint "$app/Contents/Info.plist"
        # An ad-hoc signature. Macs with Apple silicon won't run an app without one.
        codesign --force --sign - "$app"
        codesign --verify --strict "$app"
        # A disk image, not a zip: some unzip tools drop the permission that lets
        # the program run, and then macOS only says that the app can't be opened.
        ln -s /Applications "dist/$name/Applications"
        hdiutil create -quiet -volname "TX Workshop" -srcfolder "dist/$name" \
            -fs HFS+ -format UDZO "dist/$name.dmg"
        ;;
    windows)
        cp "$built/tx-workshop.exe" "dist/$name/"
        (cd dist && powershell.exe -NoProfile -Command "Compress-Archive -Path '$name' -DestinationPath '$name.zip'")
        ;;
    linux)
        cp "$built/tx-workshop" packaging/linux/*.desktop "dist/$name/"
        tar -C dist -czf "dist/$name.tar.gz" "$name"
        ;;
esac

ls -l dist
