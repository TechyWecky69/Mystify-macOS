// CPU rendering is deliberately independent of Metal. AppKit owns the view;
// this helper only adds a content layer and uploads a finished BGRA bitmap.
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>
#include <stdbool.h>
#include <stdint.h>
#include <limits.h>

static char rasterLayerKey;

bool rust_glass_macos_present(void *rawView, const uint8_t *pixels,
                              uint32_t width, uint32_t height, size_t length) {
    if (!rawView || !pixels || !width || !height ||
        height > SIZE_MAX / ((size_t)width * 4) ||
        length != (size_t)width * height * 4 || length > LONG_MAX ||
        ![NSThread isMainThread]) {
        return false;
    }
    @autoreleasepool {
        NSView *view = (__bridge NSView *)rawView;
        [view setWantsLayer:YES];
        CALayer *parent = view.layer;
        if (!parent) return false;

        // CFData copies the Rust buffer. The image and Core Animation can
        // retain the data even after Rust starts drawing the next frame.
        CFDataRef data = CFDataCreate(kCFAllocatorDefault, pixels, (CFIndex)length);
        if (!data) return false;
        CGDataProviderRef provider = CGDataProviderCreateWithCFData(data);
        CFRelease(data);
        if (!provider) return false;
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!space) {
            CGDataProviderRelease(provider);
            return false;
        }
        CGImageRef image = CGImageCreate(width, height, 8, 32, (size_t)width * 4,
            space, kCGBitmapByteOrder32Little | kCGImageAlphaNoneSkipFirst,
            provider, NULL, false, kCGRenderingIntentDefault);
        CGColorSpaceRelease(space);
        CGDataProviderRelease(provider);
        if (!image) return false;

        CALayer *layer = objc_getAssociatedObject(view, &rasterLayerKey);
        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        if (!layer) {
            layer = [CALayer layer];
            layer.opaque = YES;
            layer.contentsGravity = kCAGravityResize;
            layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
            objc_setAssociatedObject(view, &rasterLayerKey, layer,
                                     OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }
        if (layer.superlayer != parent) {
            [layer removeFromSuperlayer];
            [parent addSublayer:layer];
        }
        layer.frame = parent.bounds;
        layer.contentsScale = view.window.backingScaleFactor > 0 ?
            view.window.backingScaleFactor : 1.0;
        layer.contents = (__bridge id)image;
        [CATransaction commit];
        CGImageRelease(image);
        return true;
    }
}
