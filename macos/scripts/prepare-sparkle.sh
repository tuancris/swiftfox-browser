#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VERSION=2.10.1
CACHE="$ROOT/target/macos"
SPARKLE="$CACHE/sparkle-$VERSION"
if [[ ! -x "$SPARKLE/bin/generate_appcast" ]]; then
    mkdir -p "$CACHE"
    stage="$(mktemp -d "$CACHE/.sparkle.XXXXXX")"
    trap 'rm -rf "$stage"' EXIT
    curl --proto '=https' --fail --location --silent --show-error --retry 2 \
        "https://github.com/sparkle-project/Sparkle/releases/download/$VERSION/Sparkle-$VERSION.tar.xz" \
        -o "$stage/sparkle.tar.xz"
    printf '%s  %s\n' 1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27 \
        "$stage/sparkle.tar.xz" | shasum -a 256 -c >&2
    mkdir "$stage/sparkle"
    tar -xf "$stage/sparkle.tar.xz" -C "$stage/sparkle"
    mv "$stage/sparkle" "$SPARKLE"
fi
printf '%s\n' "$SPARKLE"
