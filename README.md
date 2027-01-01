# Mystify macOS

An **unofficial, experimental macOS Monterey (12.x) port** of [Mystify](https://github.com/Angelydapeely56/Mystify), a native Rust desktop music client.

This fork is based on Mystify **0.10.3** (upstream commit [032e79a](https://github.com/Angelydapeely56/Mystify/commit/032e79a43c8aa579e2ff33b81983898de856af69)). The focus is on older Intel Macs, particularly the 2012 Mac mini with Intel HD 4000 graphics running Monterey via OpenCore Legacy Patcher.

> [!WARNING]
> This is an experimental **source port**, not a verified production release. The earlier port was reported working on a 2012 Mac mini. This optimized revision has been reviewed and the packaging scripts syntax-checked, but still needs a native Rust build and runtime performance test on Monterey. Compatibility and frame rate are not guaranteed.

## What's changed

- The Intel build explicitly targets macOS 12.0 and produces a native `Mystify.app` bundle.
- An AppKit-based CPU renderer provides a fallback when the normal Metal renderer cannot initialize.
- The 2012 Intel Mac mini (Macmini6,1 / Macmini6,2) defaults to CPU rendering to avoid initializing the modern GPU backend on legacy graphics.
- **Legacy Mac performance update:** the CPU renderer retains 128-pixel tiles and repaints only changed regions. It caches wallpaper pixels and texture/mask revisions, uses two CPU jobs for large redraws, and uses fast spans for fully covered shape interiors.
- Preserves the prior Monterey port’s Liquid Glass rendering, native pixel resolution, colours, rounded corners, clipping, gradients and animations. The software path still has the original limitations compared with modern Metal glass.
- Increases the CPU ceiling to the display refresh rate (up to 60 FPS); explicit lower limits and Energy Saver are respected. Actual frame rate depends on workload and hardware.
- Fixes the wgpu surface configuration build error (missing `color_space`) and compiles the main UI crate with speed-focused release optimization.
- An Intel-specific build script uses lower-memory compilation defaults, checks the Mach-O architecture/minimum OS, packages the app, and verifies its ad-hoc code signature.
- A manual GitHub Actions build workflow is included.

## Setup guide

### Requirements

- macOS Monterey 12.x or a newer macOS version, targeting an Intel x86-64 Mac.
- Xcode Command Line Tools (the full Xcode app is not required).
- Stable Rust/Cargo, at least Rust 1.90; locked dependencies may require a newer version.
- Internet connection to download dependencies and adequate free disk space for the first build.

### 1. Install the required tools

In Terminal:

```bash
xcode-select --install
```

If Terminal says that the Command Line Tools are already installed, continue. Complete the installation dialog if one appears.

If Rust is missing, install it using the official instructions at [rustup.rs](https://rustup.rs/), then start a new Terminal session or run:

```bash
source "$HOME/.cargo/env"
rustc --version
cargo --version
```

### 2. Clone and build

```bash
git clone https://github.com/TechyWecky69/Mystify-macOS.git
cd Mystify-macOS
bash scripts/build-monterey.sh
```

The first build may take a while on older Intel hardware. When it finishes successfully, open the output folder:

```bash
open dist/macos/Mystify.app
```

Drag `Mystify.app` into Applications if desired. The folder also contains the app ZIP, checksum and build information. The bundle is locally ad-hoc signed, not Apple-notarized.

### 3. Troubleshooting

If the app opens to a blank window or the GPU path fails, quit any running Mystify instance and launch the CPU renderer explicitly from the cloned repository:

```bash
RUST_GLASS_SOFTWARE=1 ./dist/macos/Mystify.app/Contents/MacOS/Mystify
```

To prefer the Metal renderer on hardware that supports it, set `RUST_GLASS_SOFTWARE=0`. GPU initialization errors can still fall back to software rendering.

On a low-memory machine, retry a failed build with:

```bash
CARGO_BUILD_JOBS=1 CARGO_PROFILE_RELEASE_LTO=false bash scripts/build-monterey.sh
```

CPU rendering does not reproduce all modern GPU effects, but this revision does not further reduce the Liquid Glass appearance. For lower power use, enable Energy Saver. Animated covers and other streamed textures retain the earlier software-mode limitations.

More technical details and test instructions are in [MONTEREY.md](MONTEREY.md). When reporting errors, include the macOS version, Mac model, first compiler error or sanitized crash log. Never include login credentials or access tokens.

## Optional GitHub Actions build

The [Build Monterey (Intel)](.github/workflows/monterey.yml) workflow compiles the source on a macOS runner, checks the native CPU presenter, and produces a downloadable Intel app ZIP as a workflow artifact. Forks may require workflows to be enabled by their owner. Run it manually from the **Actions** tab and check the logs and artifacts. A successful build still does not guarantee the app runs on Monterey.

## AI disclosure

The Monterey compatibility modifications, retained-tile renderer optimization, CPU presenter integration, regression tests, build scripts, workflow and documentation in this fork were developed with the assistance of **OpenAI ChatGPT**. The original Mystify application was created by its upstream contributors, not by this fork's maintainer or by ChatGPT.

AI-generated code can contain bugs and compatibility or security issues. Review the changes before use, and treat this fork as experimental until it has been verified on the intended hardware.

## Credits and licence

- Original project: [Angelydapeely56/Mystify](https://github.com/Angelydapeely56/Mystify)
- Credit to [Angelydapeely56](https://github.com/Angelydapeely56), [Livasky](https://github.com/Livasky), the Mystify and Rustify contributors, and the vendored project authors.
- The original [MIT licence](LICENSE) and [third-party licence notices](THIRD_PARTY_LICENSES.md) remain in place; bundled resources may have separate terms.
- This is an independent fork, not an official Mystify release or a Spotify-affiliated product. Spotify's terms apply when using its service.

The upstream code and its historical attribution have been preserved in the fork. Windows/Linux packaging and upstream-only CI/release automation have been removed from the current working tree to focus this repository on the macOS port.
