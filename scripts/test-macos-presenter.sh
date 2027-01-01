#!/bin/bash
set -euo pipefail
[[ "$(uname -s)" == Darwin ]] || { echo "Requires macOS." >&2; exit 1; }
root="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export MACOSX_DEPLOYMENT_TARGET=12.0
xcrun --sdk macosx clang -fobjc-arc \
    "$root/vendor/rust-glass/src/raster_macos.m" \
    "$root/vendor/rust-glass/tests/macos-presenter.m" \
    -framework AppKit -framework QuartzCore -framework CoreGraphics -framework CoreFoundation \
    -o "$tmp/macos-presenter-test"
"$tmp/macos-presenter-test"
echo "Native CPU presenter smoke test passed."
