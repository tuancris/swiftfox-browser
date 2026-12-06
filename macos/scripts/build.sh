#!/bin/bash
# Build SwiftFox.app and a drag-to-install .dmg.
#   ./macos/scripts/build.sh            universal (Apple Silicon + Intel)
#   SWIFTFOX_ARCH=arm64 ./macos/scripts/build.sh   single architecture, faster
set -euo pipefail

MACOS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$MACOS/.." && pwd)"
SOURCE="$MACOS/SwiftFox"
BUILD="$ROOT/target/macos"
DIST="$ROOT/dist"
VERSION="$(plutil -extract CFBundleShortVersionString raw "$MACOS/Info.plist")"
ARCHS="${SWIFTFOX_ARCH:-arm64 x86_64}"
SUFFIX=$([[ "$ARCHS" == *" "* ]] && echo universal || echo "$ARCHS")
DMG="$DIST/SwiftFox-$VERSION-macos-$SUFFIX.dmg"

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/swiftfox-build.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$BUILD/module-cache" "$DIST"

APP="$STAGE/image/SwiftFox.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

binaries=()
for arch in $ARCHS; do
    printf '==> Compiling SwiftFox %s for %s\n' "$VERSION" "$arch"
    xcrun swiftc -O -whole-module-optimization -target "$arch-apple-macos14.0" \
        -module-cache-path "$BUILD/module-cache" -framework AppKit -framework WebKit \
        "$SOURCE"/*.swift -o "$BUILD/SwiftFox-$arch"
    binaries+=("$BUILD/SwiftFox-$arch")
done
lipo -create "${binaries[@]}" -output "$APP/Contents/MacOS/SwiftFox"
strip -x "$APP/Contents/MacOS/SwiftFox"

cp "$MACOS/Info.plist" "$APP/Contents/Info.plist"
cp "$SOURCE"/Resources/* "$APP/Contents/Resources/"
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# Ad-hoc signature: required on Apple Silicon. Not notarized (see README).
codesign --force --sign - --timestamp=none "$APP"
codesign --verify --strict "$APP"

# Disk image with a pre-built Finder layout (background + arrow to Applications).
IMAGE="$STAGE/image"
mkdir -p "$IMAGE/.background"
cp "$MACOS/scripts/dmg/background.png" "$IMAGE/.background/background.png"
cp "$MACOS/scripts/dmg/FinderLayout.dsstore" "$IMAGE/.DS_Store"
ln -s /Applications "$IMAGE/Applications"
# The Finder layout refers to the volume by this name; keep it in sync with prepare_layout.py.
hdiutil makehybrid -quiet -hfs -hfs-volume-name SwiftFox -hfs-openfolder "$IMAGE" \
    -o "$STAGE/raw.dmg" "$IMAGE"
rm -f "$DMG"
hdiutil convert -quiet "$STAGE/raw.dmg" -format UDZO -imagekey zlib-level=9 -o "$DMG"

rm -rf "$BUILD/SwiftFox.app"
mv "$APP" "$BUILD/SwiftFox.app"
printf '==> App: %s\n==> DMG: %s (%s)\n' "$BUILD/SwiftFox.app" "$DMG" "$(du -h "$DMG" | cut -f1)"
