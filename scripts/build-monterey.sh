#!/bin/bash
# Builds an Intel .app with a real macOS 12 deployment target.
# Run from any directory on a Mac with Rust and Xcode Command Line Tools.
set -euo pipefail

die() { printf 'Mystify build: %s\n' "$*" >&2; exit 1; }
[[ "$(uname -s)" == Darwin ]] || die "This must run on macOS (or a macOS CI runner)."
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
export PATH="$HOME/.cargo/bin:$PATH"

command -v cargo >/dev/null || die "Rust is not installed. Install stable Rust from https://rustup.rs/ and retry."
command -v rustc >/dev/null || die "rustc is missing; install stable Rust."
xcode-select -p >/dev/null 2>&1 || die "Install Xcode Command Line Tools with xcode-select --install, then retry."
SDKROOT="$(xcrun --sdk macosx --show-sdk-path)" || die "No macOS SDK found."
export SDKROOT

target=x86_64-apple-darwin
if command -v rustup >/dev/null; then
    rustup target add "$target"
else
    rust_target="$(rustc --print target-libdir --target "$target")"
    [[ -d "$rust_target" ]] || die "The Rust target $target is not installed."
fi

# Keep link/compile memory reasonable on the 8–16 GB 2012 Mac mini.
export MACOSX_DEPLOYMENT_TARGET=12.0
export CARGO_TARGET_DIR="$root/target"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-8}"

printf 'Building Mystify for %s (macOS %s)\n' "$target" "$MACOSX_DEPLOYMENT_TARGET"
cargo build --locked --release -p mystify --target "$target"
binary="$CARGO_TARGET_DIR/$target/release/Mystify"
[[ -x "$binary" ]] || die "The app binary was not produced."
[[ "$(lipo -archs "$binary")" == x86_64 ]] || die "The binary is not Intel x86_64."

# Check the real minimum OS recorded in the Mach-O executable, not just the
# bundle's Info.plist (which by itself does NOT make a program compatible).
minimum="$(otool -l "$binary" | awk '
    $1 == "cmd" { kind = $2 }
    kind == "LC_BUILD_VERSION" && $1 == "minos" && !found { print $2; found=1 }
    kind == "LC_VERSION_MIN_MACOSX" && $1 == "version" && !found { print $2; found=1 }
')"
[[ -n "$minimum" ]] || die "Could not read the executable's minimum OS."
awk -v v="$minimum" 'BEGIN { n=split(v,a,"."); exit !(n>=2 && (a[1]+0<12 || (a[1]+0==12 && a[2]+0==0 && a[3]+0==0))) }' ||
    die "The linker recorded macOS $minimum, newer than the requested 12.0 target."

bash "$root/scripts/package-macos.sh" "$binary"
app="$root/dist/macos/Mystify.app"
app_minimum="$(/usr/libexec/PlistBuddy -c 'Print LSMinimumSystemVersion' "$app/Contents/Info.plist")"
[[ "$app_minimum" == 12.0 ]] || die "Unexpected bundle minimum system version $app_minimum."
codesign --verify --strict "$app"
{
    printf 'Target: %s\nMach-O minimum OS: %s\nBundle minimum OS: %s\n' "$target" "$minimum" "$app_minimum"
    rustc --version
    otool -L "$app/Contents/MacOS/Mystify"
} > "$root/dist/macos/BUILD-INFO.txt"
printf '\nBuilt: %s\n' "$app"
printf 'Open Finder with: open "%s"\n' "$root/dist/macos"
printf 'To force the CPU renderer: RUST_GLASS_SOFTWARE=1 "%s/Contents/MacOS/Mystify"\n' "$app"
