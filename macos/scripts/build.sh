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
MOUNT="$STAGE/mounted"
mounted=false
cleanup() {
    if $mounted; then hdiutil detach -quiet "$MOUNT" || return; fi
    rm -rf "$STAGE"
}
trap cleanup EXIT
mkdir -p "$BUILD/module-cache" "$DIST"

SPARKLE="$("$MACOS/scripts/prepare-sparkle.sh")"
APP="$STAGE/image/SwiftFox.app"
FRAMEWORKS="$APP/Contents/Frameworks"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$FRAMEWORKS"
ditto "$SPARKLE/Sparkle.framework" "$FRAMEWORKS/Sparkle.framework"
cp "$SPARKLE/LICENSE" "$APP/Contents/Resources/Sparkle-LICENSE.txt"

binaries=()
for arch in $ARCHS; do
    printf '==> Compiling SwiftFox %s for %s\n' "$VERSION" "$arch"
    xcrun swiftc -O -whole-module-optimization -target "$arch-apple-macos14.0" \
        -module-cache-path "$BUILD/module-cache" -framework AppKit -framework WebKit \
        -F "$FRAMEWORKS" -framework Sparkle -Xlinker -rpath -Xlinker @executable_path/../Frameworks \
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
codesign --verify --deep --strict "$APP"

# Disk image with a pre-built Finder layout (background + arrow to Applications).
IMAGE="$STAGE/image"
mkdir -p "$IMAGE/.background"
cp "$MACOS/scripts/dmg/background.png" "$IMAGE/.background/background.png"
cp "$MACOS/scripts/dmg/FinderLayout.dsstore" "$IMAGE/.DS_Store"
ln -s /Applications "$IMAGE/Applications"
# The Finder layout refers to the volume by this name; keep it in sync with prepare_layout.py.
# Build an HFS+ disk image directly so the bundle stays free of FinderInfo
# and resource forks that would invalidate strict signature verification.
hdiutil create -quiet -srcfolder "$IMAGE" -fs 'HFS+' -volname SwiftFox \
    -format UDZO -imagekey zlib-level=9 "$STAGE/SwiftFox.dmg"
mkdir "$MOUNT"
hdiutil attach -quiet -readonly -nobrowse -mountpoint "$MOUNT" "$STAGE/SwiftFox.dmg"
mounted=true
codesign --verify --deep --strict "$MOUNT/SwiftFox.app"
hdiutil detach -quiet "$MOUNT"
mounted=false
mv -f "$STAGE/SwiftFox.dmg" "$DMG"

rm -rf "$BUILD/SwiftFox.app"
mv "$APP" "$BUILD/SwiftFox.app"
printf '==> App: %s\n==> DMG: %s (%s)\n' "$BUILD/SwiftFox.app" "$DMG" "$(du -h "$DMG" | cut -f1)"
