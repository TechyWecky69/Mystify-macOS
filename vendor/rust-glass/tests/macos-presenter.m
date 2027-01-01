// Native smoke test for the independent CPU presenter. Uses an offscreen
// NSView; no music account, network, or GPU device is needed.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <QuartzCore/QuartzCore.h>
#include <assert.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

extern bool rust_glass_macos_present(void *, const uint8_t *, uint32_t, uint32_t, size_t);

int main(void) {
    @autoreleasepool {
        NSView *view = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 2, 2)];
        uint8_t pixels[16] = { 0,0,255,255, 0,255,0,255, 255,0,0,255, 255,255,255,255 };
        assert(!rust_glass_macos_present(NULL, pixels, 2, 2, sizeof pixels));
        assert(!rust_glass_macos_present((__bridge void *)view, pixels, 2, 2, 3));
        assert(rust_glass_macos_present((__bridge void *)view, pixels, 2, 2, sizeof pixels));
        CALayer *layer = view.layer.sublayers.lastObject;
        assert(layer && layer.contents);
        CGImageRef image = (__bridge CGImageRef)layer.contents;
        assert(CGImageGetWidth(image) == 2 && CGImageGetHeight(image) == 2);
        // The image data must survive reuse of Rust's original frame buffer.
        memset(pixels, 0, sizeof pixels);
        CFDataRef copied = CGDataProviderCopyData(CGImageGetDataProvider(image));
        assert(copied && CFDataGetLength(copied) == 16);
        assert(CFDataGetBytePtr(copied)[2] == 255);
        CFRelease(copied);
        assert(rust_glass_macos_present((__bridge void *)view, pixels, 2, 2, sizeof pixels));
        assert(view.layer.sublayers.lastObject == layer);
    }
    return 0;
}
