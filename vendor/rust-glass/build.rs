// Only macOS needs the native CPU-frame presenter. Use the target OS rather
// than cfg!(...) so the build script also works for Intel builds on Apple Silicon.
fn main() {
    println!("cargo:rerun-if-changed=src/raster_macos.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/raster_macos.m")
            .flag("-fobjc-arc")
            .compile("rust_glass_raster_macos");
        println!("cargo:rustc-link-lib=objc");
        for framework in ["AppKit", "CoreGraphics", "QuartzCore", "CoreFoundation"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
