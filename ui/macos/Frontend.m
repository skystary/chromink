#import <AppKit/AppKit.h>

extern void ink_paint(NSView *, CGContextRef);
extern void ink_pointer(NSView *, int kind, int x, int y, bool twice, NSUInteger flags);
extern void ink_scroll(NSView *, int x, int y, double dy, bool precise, bool discrete,
                       bool began, bool momentum, NSUInteger flags);
extern void ink_keyboard(NSView *, unsigned key, bool down, NSUInteger flags);

@interface InkCanvas : NSView
@end

@implementation InkCanvas
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (void)drawRect:(NSRect)rect {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    if (!ctx) return;
    CGContextSaveGState(ctx);
    ink_paint(self,ctx);
    CGContextRestoreGState(ctx);
}
- (void)pointer:(NSEvent *)event kind:(int)kind {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    ink_pointer(self,kind,lround(p.x),lround(p.y),kind==1 && event.clickCount==2,event.modifierFlags);
}
- (void)mouseMoved:(NSEvent *)event { [self pointer:event kind:0]; }
- (void)mouseEntered:(NSEvent *)event { [self mouseMoved:event]; }
- (void)mouseDragged:(NSEvent *)event { [self mouseMoved:event]; }
- (void)rightMouseDragged:(NSEvent *)event { [self mouseMoved:event]; }
- (void)mouseDown:(NSEvent *)event { [self pointer:event kind:1]; }
- (void)mouseUp:(NSEvent *)event { [self pointer:event kind:2]; }
- (void)rightMouseDown:(NSEvent *)event { [self pointer:event kind:3]; }
- (void)rightMouseUp:(NSEvent *)event { [self pointer:event kind:4]; }
- (void)mouseExited:(NSEvent *)event { [self pointer:event kind:5]; [NSCursor.arrowCursor set]; }
- (void)scrollWheel:(NSEvent *)event {
    if (!event.scrollingDeltaY) return;
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    ink_scroll(self,lround(p.x),lround(p.y),event.scrollingDeltaY,event.hasPreciseScrollingDeltas,
               event.phase==NSEventPhaseNone,(event.phase & NSEventPhaseBegan)!=0,
               event.momentumPhase!=NSEventPhaseNone,event.modifierFlags);
}
- (unsigned)key:(NSEvent *)event {
    switch (event.keyCode) {
        case 36: case 76: return 13;
        case 53: return 27;
        case 51: return 8;
        case 117: return 46;
        case 48: return 9;
        case 49: return 32;
        case 123: return 37;
        case 124: return 39;
        case 116: return 33;
        case 121: return 34;
        case 115: return 36;
        case 119: return 35;
        case 44: if (event.modifierFlags & NSEventModifierFlagShift) return 0xbf;
    }
    NSString *text = (event.modifierFlags & NSEventModifierFlagOption) ?
        event.charactersIgnoringModifiers : event.characters;
    if (!text.length) return 0;
    unichar c = [text.lowercaseString characterAtIndex:0];
    // Virtual key values 35–46 overlap punctuation, including period/Delete.
    return (c >= 'a' && c <= 'z') || c == '?' ? c : 0;
}
- (void)keyDown:(NSEvent *)event {
    unsigned key = [self key:event];
    if (!key || (key == 46 && event.isARepeat)) return;
    ink_keyboard(self,key,true,event.modifierFlags);
}
- (void)keyUp:(NSEvent *)event { ink_keyboard(self,[self key:event],false,event.modifierFlags); }
- (void)flagsChanged:(NSEvent *)event { ink_keyboard(self,0,false,event.modifierFlags); }
@end

// The same parameter control handles every native toolbar field.
@interface ChromeButton : NSButton
@property(nonatomic,strong) NSTimer *pending;
@end
@implementation ChromeButton
- (BOOL)isField { return self.tag >= 1000 && self.tag < 1064; }
- (void)cancelPending { [self.pending invalidate]; self.pending = nil; }
- (void)fire:(SEL)action {
    [self cancelPending];
    if (self.enabled && self.target) [self sendAction:action to:self.target];
}
- (void)mouseDown:(NSEvent *)event {
    if (!self.isField) { [super mouseDown:event]; return; }
    [self cancelPending];
    if (self.enabled) [self highlight:YES];
}
- (void)mouseDragged:(NSEvent *)event {
    if (!self.isField) [super mouseDragged:event];
}
- (void)mouseUp:(NSEvent *)event {
    if (!self.isField) { [super mouseUp:event]; return; }
    [self highlight:NO];
    if (!self.enabled || !NSPointInRect([self convertPoint:event.locationInWindow fromView:nil],self.bounds)) return;
    if (event.clickCount >= 2) {
        [self fire:NSSelectorFromString(@"nativeDoubleAction:")];
    } else {
        self.pending = [NSTimer scheduledTimerWithTimeInterval:0.28 repeats:NO block:^(NSTimer * __unused timer) {
            [self fire:self.action];
        }];
    }
}
- (void)rightMouseDown:(NSEvent *)event { [self fire:NSSelectorFromString(@"nativeRightAction:")]; }
- (void)scrollWheel:(NSEvent *)event {
    if (self.isField) [self fire:NSSelectorFromString(@"nativeScrollAction:")];
    else [super scrollWheel:event];
}
@end

@interface ChromeBackdrop : NSVisualEffectView
@end
@implementation ChromeBackdrop
- (NSView *)hitTest:(NSPoint)point { return nil; }
@end
@interface ChromeTray : NSView
@end
@implementation ChromeTray
- (NSView *)hitTest:(NSPoint)point {
    NSView *hit = [super hitTest:point];
    return [hit isKindOfClass:NSButton.class] ? hit : nil;
}
@end

NSWindow *ink_window(NSView *view) NS_RETURNS_RETAINED {
    NSSize screen = NSScreen.mainScreen.visibleFrame.size;
    NSRect r = NSMakeRect(0,0,MIN(1280,MAX(760,screen.width-80)),MIN(860,MAX(520,screen.height-80)));
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
        NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView;
    NSWindow *window = [[NSWindow alloc] initWithContentRect:r styleMask:style
        backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.title = @"Chromink · 描彩";
    window.titlebarAppearsTransparent = YES;
    window.titleVisibility = NSWindowTitleHidden;
    window.acceptsMouseMovedEvents = YES;
    window.contentMinSize = NSMakeSize(960,620);
    window.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary;
    window.contentView = view;
    [window center];
    return window;
}

void ink_run(NSWindow *window, NSView<NSWindowDelegate> *view) {
    window.delegate = view;
    [window makeFirstResponder:view];
    NSTimer *timer = [NSTimer timerWithTimeInterval:0.12 target:view
        selector:NSSelectorFromString(@"tick:") userInfo:nil repeats:YES];
    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
    [window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
    [NSApp run];
    [timer invalidate];
}
