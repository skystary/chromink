//! HDR display: core's HDR rendition of an unprocessed image is shown in an
//! extended-dynamic-range layer exactly over the SDR picture, below every
//! control. The system compositor maps it to the screen's current headroom.
//! Shown only where it adds something: macOS 14+ (EDR layers) and a screen
//! that can go above SDR white; otherwise the SDR picture stays.
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "macos")]
mod macos {
    use chromink_core::codec::HdrImage;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::sel;
    use objc2_app_kit::NSView;
    use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        kCGColorSpaceExtendedLinearSRGB, CGBitmapInfo, CGColorRenderingIntent, CGColorSpace,
        CGDataProvider, CGImage,
    };
    use objc2_foundation::NSObjectProtocol;
    use objc2_quartz_core::{kCAGravityResize, CALayer, CATransaction};
    use std::cell::RefCell;
    use std::sync::Arc;

    struct Shown {
        source: Arc<HdrImage>,
        layer: Retained<CALayer>,
    }

    thread_local! {
        static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    }

    /// `kCGImageAlphaPremultipliedLast | kCGBitmapFloatComponents |
    /// kCGBitmapByteOrder16Little`.
    const RGBA_HALF: u32 = 1 | (1 << 8) | (1 << 12);

    fn image(hdr: &HdrImage) -> Option<CFRetained<CGImage>> {
        let bytes = hdr.samples();
        // SAFETY: CFData copies the samples; the image reads `height` rows
        // of `width * 8` bytes from it.
        unsafe {
            let data = CFData::new(None, bytes.as_ptr().cast(), (bytes.len() * 2) as isize)?;
            let provider = CGDataProvider::with_cf_data(Some(&data))?;
            let space = CGColorSpace::with_name(Some(kCGColorSpaceExtendedLinearSRGB))?;
            CGImage::new(
                hdr.width() as usize,
                hdr.height() as usize,
                16,
                64,
                hdr.width() as usize * 8,
                Some(&space),
                CGBitmapInfo(RGBA_HALF),
                Some(&provider),
                std::ptr::null(),
                true,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
        }
    }

    fn without_animation(change: impl FnOnce()) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        change();
        CATransaction::commit();
    }

    /// Show `hdr` over `host`'s picture from now on (`None` removes it).
    pub fn set(host: &NSView, hdr: Option<&Arc<HdrImage>>) {
        SHOWN.with(|shown| {
            let mut shown = shown.borrow_mut();
            if shown.as_ref().map(|now| Arc::as_ptr(&now.source)) == hdr.map(Arc::as_ptr) {
                return;
            }
            if let Some(old) = shown.take() {
                without_animation(|| old.layer.removeFromSuperlayer());
            }
            let Some(hdr) = hdr else {
                return;
            };
            let layer = CALayer::new();
            // EDR layers exist from macOS 14.
            if !layer.respondsToSelector(sel!(setWantsExtendedDynamicRangeContent:)) {
                return;
            }
            let Some(picture) = image(hdr) else {
                return;
            };
            host.setWantsLayer(true);
            let Some(parent) = host.layer() else {
                return;
            };
            without_animation(|| {
                // `preferredDynamicRange` replaces it only from macOS 26.
                #[allow(deprecated)]
                layer.setWantsExtendedDynamicRangeContent(true);
                // SAFETY: a CGImage is a valid layer contents object.
                unsafe {
                    layer.setContents(Some(
                        &*(CFRetained::as_ptr(&picture).as_ptr() as *const AnyObject),
                    ));
                    layer.setContentsGravity(kCAGravityResize);
                }
                layer.setHidden(true);
                // Above the drawn picture, below every control's layer.
                parent.insertSublayer_atIndex(&layer, 0);
            });
            *shown = Some(Shown {
                source: hdr.clone(),
                layer,
            });
        });
    }

    /// Place the HDR picture at `rect` (view coordinates, as drawn), or hide
    /// it. Hidden too when the window's screen has no headroom above SDR.
    pub fn place(host: &NSView, rect: Option<(f64, f64, f64, f64)>) {
        SHOWN.with(|shown| {
            let shown = shown.borrow();
            let Some(now) = shown.as_ref() else {
                return;
            };
            let capable = host
                .window()
                .and_then(|window| window.screen())
                .is_some_and(|screen| {
                    screen.maximumPotentialExtendedDynamicRangeColorComponentValue() > 1.0
                });
            without_animation(|| match rect.filter(|_| capable) {
                Some((x, y, w, h)) => {
                    // Layer coordinates run up from the bottom.
                    let height = host.bounds().size.height;
                    now.layer.setFrame(CGRect::new(
                        CGPoint::new(x, height - y - h),
                        CGSize::new(w, h),
                    ));
                    now.layer.setHidden(false);
                }
                None => now.layer.setHidden(true),
            });
        });
    }
}
