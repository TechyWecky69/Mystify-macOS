# Mystify 0.10.3 — experimental Monterey / Intel port

This is an AI-assisted source adaptation of the [upstream Mystify project](https://github.com/Angelydapeely56/Mystify), not an official Mystify release. It specifically targets macOS Monterey 12.x on
Intel x86_64, including the 2012 Mac mini (Macmini6,1 / Macmini6,2).

## What's changed

- The upstream project already includes Mac audio, input, native menus and a
  macOS packaging script. The previous source also set macOS 12 as the
  deployment target in CI; that alone doesn't guarantee that its Metal
  renderer can run on legacy graphics.
- Added a native AppKit/Core Animation presenter for the existing scanline
  software renderer. The CPU mode doesn't create a Metal adapter, device or
  surface. Other Mac models try the existing GPU renderer first, then use
  the CPU renderer if adapter/device initialization returns an error.
- Automatically select CPU rendering when macOS reports Macmini6,1 or
  Macmini6,2. This avoids starting unsupported GPU paths on the Intel HD
  4000 machines. OpenCore model spoofing can affect automatic detection;
  the manual override below works independently of the reported model.
- CPU rendering uses simplified glass effects, disables streamed textures
  where the original software-rendering path does, skips identical frames
  and now paces CPU animation to the display refresh rate (up to 60 FPS). Energy Saver and lower explicit limits are retained; this is not a promise of 60 FPS on old hardware.
- Added an Intel-specific build and package script with the actual Mach-O
  minimum-OS and architecture checks, lighter build defaults for low-RAM
  Macs, and an on-demand macOS CI workflow. The app is ad-hoc signed
  locally; it is not Apple-notarized.
- Retained the upstream version, license notices, application data paths,
  and account/playback implementation. No upstream release is published.

## Build on your Mac

1. Clone the fork or extract its source archive and open Terminal in the
   `Mystify-macOS` folder. The commands below assume you are in that
   folder, where `Cargo.toml` is located.
2. Install Apple's Xcode Command Line Tools if you haven't already:

   ```sh
   xcode-select --install
   ```

   Complete the macOS installation dialog before continuing. Use the
   Command Line Tools version compatible with your Monterey installation.
   You do not need to install the full Xcode app.
3. If Rust is not installed, follow the official installation instructions
   at https://rustup.rs/. The source requires Rust 1.90 or newer, and the
   pinned dependencies may require a newer toolchain. Use stable Rust.
   Open a new Terminal after installing, or run `export PATH="$HOME/.cargo/bin:$PATH"`.
4. Build, package, and open the output folder:

   ```sh
   bash scripts/build-monterey.sh && open dist/macos
   ```

   The first build downloads Rust dependencies and may take a while on a
   2012 dual-core i5, with substantial temporary disk usage. Use the
   existing external SSD if possible. The script defaults to two build
   jobs and thin LTO; on memory exhaustion try:

   ```sh
   CARGO_BUILD_JOBS=1 CARGO_PROFILE_RELEASE_LTO=false bash scripts/build-monterey.sh
   ```

5. Open `dist/macos/Mystify.app` locally. You can copy it to Applications
   using Finder. The ZIP next to it contains the app bundle. No installer,
   system security changes, administrator access or external GPU runtime is
   needed by the build script.

## If the window won't launch or is blank

Quit any other Mystify instance first (it has single-instance handling).
Run the built executable in Terminal with CPU rendering selected explicitly:

```sh
RUST_GLASS_SOFTWARE=1 ./dist/macos/Mystify.app/Contents/MacOS/Mystify
```

To try the GPU path on a machine with working Metal, use
`RUST_GLASS_SOFTWARE=0` instead. An initialization error can still fall
back to the CPU path. A GPU driver crash or shader failure may require
starting with the explicit CPU setting.

The optimized build keeps Liquid Glass enabled and renders at the existing
native resolution. CPU mode retains its earlier simplified-glass limitations.
Energy Saver and a smaller window can still reduce load if needed.

## Retained CPU renderer

The previous scanline renderer repainted the whole framebuffer during motion.
This revision bins shapes into 128×128 pixel tiles, preserves their original
order and keeps unchanged pixels in the frame buffer. Tile signatures include
shape bytes, their mask ancestry and texture revisions. A scaled wallpaper
cache seeds dirty tiles without resampling the source each frame. Large
redraws use two disjoint scanline jobs; small changes avoid thread creation.
Uniform rounded-rectangle interiors use constant spans, while original
distance, gradient, texture and alpha formulas are retained for edges.
Texture row addressing is hoisted outside the pixel loop. A frame with no
dirty tiles skips the expensive native bitmap upload unless exposed/resized
or due for periodic refresh. Newly replaced wallpaper textures correctly
invalidate cached pixels, and the clear colour is now applied beneath
transparent wallpaper rather than reusing stale background pixels.

No new external Rust dependencies were added. Native presentation still
copies a complete BGRA buffer when visible pixels change; actual full-window
scrolling/animation performance depends on CPU speed and workload.

Run the original-vs-tiled pixel regression tests locally:

```sh
cargo test --locked --release -p rust-glass --lib raster::tests
```

Tests compare the new painter against the original untiled painter for
rounded/transparent shapes, masks, gradients, image and glyph revisions,
partial dirty tiles, movement, removal and resize. The workflow also runs
these tests. They require a Rust toolchain; no native build, FPS benchmark
or Monterey runtime test of this optimized revision has yet been performed.

## Build on GitHub Actions (optional)

In this fork, the
included **Build Monterey (Intel)** manual workflow runs the native
presenter smoke test, builds the Intel macOS 12-targeted binary, checks
its Mach-O deployment target, and produces a signed-but-not-notarized
`Mystify-Monterey-Intel` build artifact. It doesn't publish a release.
Download the artifact and extract the contained macOS ZIP on the Mac.
Only upload source to a repository you are authorized to use.

## Verification

The packaging and shell syntax and Cargo manifests were checked in the
Linux workspace. The source includes a macOS native presenter smoke test:

```sh
bash scripts/test-macos-presenter.sh
```

The script tests invalid input, image dimensions, ownership of image bytes
after the original buffer is reused, and reuse of the same AppKit layer.
A build on macOS will additionally perform Rust's type checking, link the
native macOS frameworks, generate the app, and check the code signature and
minimum OS. The minimum OS check does not prove every runtime API is
available on Monterey.

**Limitations:** the editing environment did not contain macOS, the macOS
SDK, or Rust/Cargo. No Rust compilation, native presenter execution, app
launch or Spotify sign-in was performed here. The actual Monterey runtime
and OCLP graphics performance still need testing on your Mac. A native
macOS build may reveal further compatibility issues in upstream
dependencies. If the build fails, copy the first compiler error and final
error lines. If it launches but the UI is faulty, share a screenshot and
the sanitized logs/debug info. Do not share credentials or tokens.
