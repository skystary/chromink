#import <AppKit/AppKit.h>
#import "../painting.h"

static CGRect bounds(InkRect r) { return CGRectMake(r.x, r.y, r.w, r.h); }

void *ink_image(const uint8_t *rgba, int w, int h) {
    CFDataRef bytes = CFDataCreate(NULL, rgba, (CFIndex)w * h * 4);
    if (!bytes) return NULL;
    CGDataProviderRef provider = CGDataProviderCreateWithCFData(bytes);
    CFRelease(bytes);
    if (!provider) return NULL;
    CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
    CGImageRef image = CGImageCreate(w, h, 8, 32, w * 4, space,
        kCGImageAlphaLast | kCGBitmapByteOrder32Big, provider, NULL, true, kCGRenderingIntentDefault);
    CGColorSpaceRelease(space);
    CGDataProviderRelease(provider);
    return image;
}
void ink_release(void *image) { CGImageRelease(image); }

void ink_draw(void *ctx, void *image, InkRect r) {
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, r.x, r.y + r.h);
    CGContextScaleCTM(ctx, 1, -1);
    CGContextDrawImage(ctx, CGRectMake(0, 0, r.w, r.h), image);
    CGContextRestoreGState(ctx);
}

void ink_icon(void * __unused ctx, InkRect r) {
    [NSApp.applicationIconImage drawInRect:bounds(r) fromRect:NSZeroRect
        operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES hints:nil];
}
void ink_clip(void *ctx, InkRect r) {
    CGContextSaveGState(ctx);
    CGContextClipToRect(ctx, bounds(r));
}
void ink_restore(void *ctx) { CGContextRestoreGState(ctx); }

static CGFloat component(uint32_t argb, int shift) { return ((argb >> shift) & 255) / 255.0; }
static void color(CGContextRef ctx, uint32_t argb, float stroke) {
    CGFloat red = component(argb,16), green = component(argb,8);
    CGFloat blue = component(argb,0), alpha = component(argb,24);
    if (stroke > 0) {
        CGContextSetRGBStrokeColor(ctx,red,green,blue,alpha);
        CGContextSetLineWidth(ctx,stroke);
    } else {
        CGContextSetRGBFillColor(ctx,red,green,blue,alpha);
    }
}

void ink_rect(void *ctx, InkRect r, int radius, uint32_t argb, float stroke) {
    if (r.w <= 0 || r.h <= 0) return;
    color(ctx,argb,stroke);
    if (radius > 0) {
        CGFloat corner = MIN(radius, MIN(r.w, r.h) / 2.0);
        CGPathRef path = CGPathCreateWithRoundedRect(bounds(r),corner,corner,NULL);
        CGContextAddPath(ctx,path);
        CGPathRelease(path);
    } else {
        CGContextAddRect(ctx,bounds(r));
    }
    CGContextDrawPath(ctx,stroke > 0 ? kCGPathStroke : kCGPathFill);
}

void ink_line(void *ctx,int x,int y,int x2,int y2,uint32_t argb,float width) {
    color(ctx,argb,width);
    CGContextMoveToPoint(ctx,x,y);
    CGContextAddLineToPoint(ctx,x2,y2);
    CGContextStrokePath(ctx);
}

void ink_ellipse(void *ctx,InkRect r,uint32_t argb,bool fill) {
    color(ctx,argb,fill ? 0 : 1);
    if (fill) CGContextFillEllipseInRect(ctx,bounds(r));
    else CGContextStrokeEllipseInRect(ctx,bounds(r));
}

int ink_text(void * __unused ctx,const uint8_t *text,size_t len,InkRect r,InkText style) {
    NSString *label = [[NSString alloc] initWithBytes:text length:len encoding:NSUTF8StringEncoding];
    NSMutableParagraphStyle *paragraph = [NSMutableParagraphStyle new];
    paragraph.alignment = style.center ? NSTextAlignmentCenter : NSTextAlignmentLeft;
    paragraph.lineBreakMode = style.wrap ? NSLineBreakByWordWrapping :
        (style.ellipsis ? NSLineBreakByTruncatingTail : NSLineBreakByClipping);
    NSColor *ink = [NSColor colorWithSRGBRed:component(style.color,16) green:component(style.color,8)
        blue:component(style.color,0) alpha:component(style.color,24)];
    NSFont *font = style.bold ? [NSFont boldSystemFontOfSize:style.size] : [NSFont systemFontOfSize:style.size];
    NSDictionary *attributes = @{NSFontAttributeName:font, NSForegroundColorAttributeName:ink,
        NSParagraphStyleAttributeName:paragraph};
    NSStringDrawingOptions options = NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading;
    NSSize size = [label sizeWithAttributes:attributes];
    if (!r.h) {
        if (!style.wrap) return ceil(size.width);
        return ceil([label boundingRectWithSize:NSMakeSize(r.w,CGFLOAT_MAX)
            options:options attributes:attributes].size.height);
    }
    NSRect rect = bounds(r);
    if (!style.wrap) {
        rect.origin.y += MAX(0,(r.h-size.height)/2);
        rect.size.height = size.height;
    }
    [label drawWithRect:rect options:options attributes:attributes];
    return 0;
}
