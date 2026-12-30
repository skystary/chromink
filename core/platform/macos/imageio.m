#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>

// Inputs are borrowed until Finalize. The caller owns the returned CFData.
CFDataRef ink_encode(const uint8_t *bytes, size_t width, size_t height, int quality,
                     const uint8_t *profile, size_t length) {
    @autoreleasepool {
        bool jpeg = quality > 0;
        size_t stride = width * (jpeg ? 3 : 4);
        CGDataProviderRef provider = CGDataProviderCreateWithData(NULL, bytes, stride * height, NULL);
        if (!provider) return NULL;
        CGColorSpaceRef space = NULL;
        if (length) {
            NSData *icc = [NSData dataWithBytes:profile length:length];
            space = CGColorSpaceCreateWithICCData((__bridge CFDataRef)icc);
            if (space && CGColorSpaceGetModel(space) != kCGColorSpaceModelRGB) {
                CGColorSpaceRelease(space);
                space = NULL;
            }
        }
        if (!space) space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGImageAlphaInfo info = jpeg ? kCGImageAlphaNone :
            (quality < 0 ? kCGImageAlphaPremultipliedLast : kCGImageAlphaLast);
        CGImageRef image = CGImageCreate(width, height, 8, jpeg ? 24 : 32, stride,
            space, (CGBitmapInfo)info, provider, NULL, false, kCGRenderingIntentDefault);
        CGColorSpaceRelease(space);
        CGDataProviderRelease(provider);
        if (!image) return NULL;
        NSMutableData *output = [NSMutableData data];
        CGImageDestinationRef dst = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)output,
            jpeg ? CFSTR("public.jpeg") : CFSTR("public.png"), 1, NULL);
        bool ok = false;
        if (dst) {
            NSDictionary *options = jpeg ? @{(__bridge NSString *)kCGImageDestinationLossyCompressionQuality:
                @(quality / 100.0)} : nil;
            CGImageDestinationAddImage(dst, image, (__bridge CFDictionaryRef)options);
            ok = CGImageDestinationFinalize(dst);
            CFRelease(dst);
        }
        CGImageRelease(image);
        return ok ? CFBridgingRetain(output) : NULL;
    }
}

// Render compressed PDF image streams in their own component model.
CFDataRef ink_pdf_pixels(const uint8_t *bytes, size_t len, size_t *w, size_t *h, int *channels) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytesNoCopy:(void *)bytes length:len freeWhenDone:NO];
        CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
        if (!source) return NULL;
        CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
        CFRelease(source);
        if (!image) return NULL;
        *w = CGImageGetWidth(image);
        *h = CGImageGetHeight(image);
        if (!*w || !*h || *w > (128UL << 20) / *h) { CGImageRelease(image); return NULL; }
        CGColorSpaceModel model = CGColorSpaceGetModel(CGImageGetColorSpace(image));
        bool gray = model == kCGColorSpaceModelMonochrome, cmyk = model == kCGColorSpaceModelCMYK;
        *channels = gray ? 1 : (cmyk ? 4 : 3);
        CGColorSpaceRef space = gray ? CGColorSpaceCreateDeviceGray() :
            (cmyk ? CGColorSpaceCreateDeviceCMYK() : CGColorSpaceCreateDeviceRGB());
        size_t stride = *w * (gray ? 1 : 4);
        NSMutableData *out = [NSMutableData dataWithLength:stride * *h];
        CGContextRef ctx = CGBitmapContextCreate(out.mutableBytes,*w,*h,8,stride,space,
            (CGBitmapInfo)((gray || cmyk) ? kCGImageAlphaNone : kCGImageAlphaPremultipliedLast));
        CGColorSpaceRelease(space);
        if (ctx) {
            CGContextSetBlendMode(ctx,kCGBlendModeCopy);
            CGContextDrawImage(ctx,CGRectMake(0,0,*w,*h),image);
            CGContextRelease(ctx);
        }
        CGImageRelease(image);
        return ctx ? CFBridgingRetain(out) : NULL;
    }
}
