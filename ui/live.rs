//! Live Photo playback: the movie beside the photo plays once, muted, over
//! the image and under the chrome, then the photo shows again. The system
//! player decodes the video; nothing here decodes video.
//!
//! - macOS: AVFoundation (`AVPlayerLayer` in a subview).
//! - Windows: the Media Foundation media engine rendering into a child
//!   window (QuickTime HEVC needs the system's HEVC extension).
//! - Linux (X11): GStreamer `playbin`, loaded from the system at run time,
//!   drawing into the window through `GstVideoOverlay`.
//!
//! Every platform offers `play`, `stop` and `playing`; the window handle
//! type is the platform's own.
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(windows)]
pub use win32::*;

#[cfg(target_os = "macos")]
mod macos {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindowOrderingMode};
    use objc2_av_foundation::{
        AVLayerVideoGravityResizeAspect, AVLayerVideoGravityResizeAspectFill, AVPlayer,
        AVPlayerItemDidPlayToEndTimeNotification, AVPlayerLayer,
    };
    use objc2_foundation::{
        NSNotificationCenter, NSObjectProtocol, NSOperationQueue, NSString, NSURL,
    };
    use objc2_quartz_core::CAAutoresizingMask;
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};

    struct Playing {
        movie: PathBuf,
        view: Retained<NSView>,
        player: Retained<AVPlayer>,
        observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    }

    thread_local! {
        static PLAYING: RefCell<Option<Playing>> = const { RefCell::new(None) };
    }

    /// The movie playing now, if any.
    pub fn playing() -> Option<PathBuf> {
        PLAYING.with(|playing| playing.borrow().as_ref().map(|now| now.movie.clone()))
    }

    /// Stop playback and show the photo again.
    pub fn stop() {
        let Some(now) = PLAYING.with(|playing| playing.borrow_mut().take()) else {
            return;
        };
        // SAFETY: main-thread AppKit/AVFoundation calls on live objects.
        unsafe {
            now.player.pause();
            NSNotificationCenter::defaultCenter().removeObserver(now.observer.as_ref());
        }
        now.view.removeFromSuperview();
    }

    /// Play `movie` over `host`'s content, filling it like the photo
    /// (`cover`) or fitting inside it.
    pub fn play(host: &NSView, movie: &Path, cover: bool) -> Result<(), String> {
        stop();
        let mtm = MainThreadMarker::new().ok_or("实况照片只能在主线程播放")?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(&movie.to_string_lossy()));
        // SAFETY: main-thread calls; every object is retained by `Playing`
        // until `stop` releases it.
        unsafe {
            let player = AVPlayer::playerWithURL(&url, mtm);
            player.setMuted(true);
            let layer = AVPlayerLayer::playerLayerWithPlayer(Some(&player));
            let gravity = if cover {
                AVLayerVideoGravityResizeAspectFill
            } else {
                AVLayerVideoGravityResizeAspect
            };
            if let Some(gravity) = gravity {
                layer.setVideoGravity(gravity);
            }
            let view = NSView::initWithFrame(NSView::alloc(mtm), host.bounds());
            view.setWantsLayer(true);
            view.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            let backing = view.layer().ok_or("无法创建播放图层")?;
            layer.setFrame(view.bounds());
            layer.setAutoresizingMask(
                CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
            );
            backing.addSublayer(&layer);
            // Below every chrome control, above the image the host draws.
            host.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
            let ended = RcBlock::new(|_| stop());
            let item = player.currentItem();
            let observer = NSNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(AVPlayerItemDidPlayToEndTimeNotification),
                    item.as_deref().map(|item| item as &AnyObject),
                    Some(&NSOperationQueue::mainQueue()),
                    &ended,
                );
            player.play();
            PLAYING.with(|playing| {
                *playing.borrow_mut() = Some(Playing {
                    movie: movie.to_path_buf(),
                    view,
                    player,
                    observer,
                });
            });
        }
        Ok(())
    }
}

#[cfg(windows)]
mod win32 {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Receiver, Sender};
    use windows::core::{implement, Interface, BSTR, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_CHILD, WS_DISABLED, WS_VISIBLE,
    };

    enum PlaybackEvent {
        Metadata,
        Ended,
    }

    struct Playing {
        movie: PathBuf,
        child: HWND,
        engine: IMFMediaEngine,
        events: Receiver<PlaybackEvent>,
        fill: bool,
        size: (i32, i32),
    }

    thread_local! {
        static PLAYING: std::cell::RefCell<Option<Playing>> = const { std::cell::RefCell::new(None) };
    }

    /// Media engine events, on a Media Foundation thread.
    #[implement(IMFMediaEngineNotify)]
    struct Notify {
        events: Sender<PlaybackEvent>,
        wake: Box<dyn Fn() + Send + Sync>,
    }

    impl IMFMediaEngineNotify_Impl for Notify_Impl {
        fn EventNotify(&self, event: u32, _: usize, _: u32) -> windows::core::Result<()> {
            let event = MF_MEDIA_ENGINE_EVENT(event as i32);
            let event = match event {
                MF_MEDIA_ENGINE_EVENT_ENDED | MF_MEDIA_ENGINE_EVENT_ERROR => PlaybackEvent::Ended,
                MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => PlaybackEvent::Metadata,
                _ => return Ok(()),
            };
            if self.events.send(event).is_ok() {
                (self.wake)();
            }
            Ok(())
        }
    }

    /// Each playback owns a queue, so a late event cannot stop its successor.
    /// All engine calls stay on the window thread.
    pub fn on_event() {
        let ended = PLAYING.with(|slot| {
            let playing = slot.borrow();
            let Some(now) = playing.as_ref() else {
                return false;
            };
            for event in now.events.try_iter() {
                match event {
                    PlaybackEvent::Ended => return true,
                    PlaybackEvent::Metadata if now.fill => cover(&now.engine, now.size),
                    PlaybackEvent::Metadata => {}
                }
            }
            false
        });
        if ended {
            stop();
        }
    }

    fn cover(engine: &IMFMediaEngine, size: (i32, i32)) {
        let (mut width, mut height) = (0u32, 0u32);
        // SAFETY: COM calls on a live engine; the rectangles are locals.
        unsafe {
            if engine
                .GetNativeVideoSize(Some(&mut width), Some(&mut height))
                .is_err()
                || width == 0
                || height == 0
            {
                return;
            }
            let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
            let scale = (w / width as f32).max(h / height as f32);
            let (shown_w, shown_h) = (w / (width as f32 * scale), h / (height as f32 * scale));
            let source = MFVideoNormalizedRect {
                left: (1.0 - shown_w) / 2.0,
                top: (1.0 - shown_h) / 2.0,
                right: (1.0 + shown_w) / 2.0,
                bottom: (1.0 + shown_h) / 2.0,
            };
            let target = RECT {
                left: 0,
                top: 0,
                right: size.0,
                bottom: size.1,
            };
            if let Ok(extended) = engine.cast::<IMFMediaEngineEx>() {
                let _ = extended.UpdateVideoStream(Some(&source), Some(&target), None);
            }
        }
    }

    pub fn playing() -> Option<PathBuf> {
        PLAYING.with(|playing| playing.borrow().as_ref().map(|now| now.movie.clone()))
    }

    /// Stop playback on the window thread.
    pub fn stop() {
        let Some(now) = PLAYING.with(|playing| playing.borrow_mut().take()) else {
            return;
        };
        // SAFETY: the engine and window were created by `play` on this
        // thread and are released once.
        unsafe {
            let _ = now.engine.Shutdown();
            let _ = DestroyWindow(now.child);
        }
    }

    /// Play `movie` in a child window of `parent` at `rect` (x, y, width,
    /// height in client pixels). The callback wakes the window thread.
    pub fn play(
        parent: HWND,
        rect: (i32, i32, i32, i32),
        movie: &Path,
        fill: bool,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        stop();
        let fail = |error: windows::core::Error| format!("无法播放实况照片：{}", error.message());
        // SAFETY: COM and window calls on the UI thread; every object is
        // kept in `PLAYING` until `stop` releases it.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(fail)?;
            let (x, y, width, height) = rect;
            let child = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                &HSTRING::from("STATIC"),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WS_DISABLED,
                x,
                y,
                width,
                height,
                Some(parent),
                None,
                None,
                None,
            )
            .map_err(fail)?;
            let (tx, events) = mpsc::channel();
            let notify: IMFMediaEngineNotify = Notify { events: tx, wake }.into();
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 2).map_err(fail)?;
            let attributes = attributes.ok_or("无法播放实况照片")?;
            attributes
                .SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)
                .map_err(fail)?;
            attributes
                .SetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND, child.0 as u64)
                .map_err(fail)?;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(fail)?;
            let engine = factory.CreateInstance(0, &attributes).map_err(fail)?;
            engine.SetMuted(true).map_err(fail)?;
            let url = url::from_path(movie);
            engine.SetSource(&BSTR::from(url)).map_err(fail)?;
            engine.Play().map_err(fail)?;
            PLAYING.with(|playing| {
                *playing.borrow_mut() = Some(Playing {
                    movie: movie.to_path_buf(),
                    child,
                    engine,
                    events,
                    fill,
                    size: (width, height),
                });
            });
        }
        Ok(())
    }

    mod url {
        /// A `file:///` URL for `path`.
        pub(super) fn from_path(path: &std::path::Path) -> String {
            let text = path.to_string_lossy().replace('\\', "/");
            format!("file:///{}", text.trim_start_matches('/'))
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::RefCell;
    use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    type Element = c_void;
    type Bus = c_void;

    const STATE_NULL: c_int = 1;
    const STATE_PLAYING: c_int = 4;
    const MESSAGE_EOS: c_int = 1 << 0;
    const MESSAGE_ERROR: c_int = 1 << 1;
    const CLOCK_TIME_NONE: u64 = u64::MAX;

    struct Gst {
        init: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char),
        factory_make: unsafe extern "C" fn(*const c_char, *const c_char) -> *mut Element,
        object_set: unsafe extern "C" fn(*mut c_void, *const c_char, ...),
        set_state: unsafe extern "C" fn(*mut Element, c_int) -> c_int,
        get_bus: unsafe extern "C" fn(*mut Element) -> *mut Bus,
        timed_pop_filtered: unsafe extern "C" fn(*mut Bus, u64, c_int) -> *mut c_void,
        set_flushing: unsafe extern "C" fn(*mut Bus, c_int),
        message_unref: unsafe extern "C" fn(*mut c_void),
        object_unref: unsafe extern "C" fn(*mut c_void),
        set_window_handle: unsafe extern "C" fn(*mut c_void, usize),
        set_render_rectangle:
            unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int) -> c_int,
    }

    // SAFETY: plain C function pointers.
    unsafe impl Send for Gst {}
    unsafe impl Sync for Gst {}

    fn gst() -> Result<&'static Gst, String> {
        static GST: OnceLock<Option<Gst>> = OnceLock::new();
        GST.get_or_init(|| {
            // SAFETY: GStreamer's documented C API with these signatures;
            // the libraries stay loaded.
            unsafe {
                let core = libc::dlopen(c"libgstreamer-1.0.so.0".as_ptr(), libc::RTLD_NOW);
                let video = libc::dlopen(c"libgstvideo-1.0.so.0".as_ptr(), libc::RTLD_NOW);
                let object = libc::dlopen(c"libgobject-2.0.so.0".as_ptr(), libc::RTLD_NOW);
                if core.is_null() || video.is_null() || object.is_null() {
                    return None;
                }
                macro_rules! symbol {
                    ($library:expr, $name:literal) => {{
                        let symbol = libc::dlsym($library, $name.as_ptr());
                        if symbol.is_null() {
                            return None;
                        }
                        std::mem::transmute::<*mut c_void, _>(symbol)
                    }};
                }
                let gst = Gst {
                    init: symbol!(core, c"gst_init"),
                    factory_make: symbol!(core, c"gst_element_factory_make"),
                    object_set: symbol!(object, c"g_object_set"),
                    set_state: symbol!(core, c"gst_element_set_state"),
                    get_bus: symbol!(core, c"gst_element_get_bus"),
                    timed_pop_filtered: symbol!(core, c"gst_bus_timed_pop_filtered"),
                    set_flushing: symbol!(core, c"gst_bus_set_flushing"),
                    message_unref: symbol!(core, c"gst_message_unref"),
                    object_unref: symbol!(core, c"gst_object_unref"),
                    set_window_handle: symbol!(video, c"gst_video_overlay_set_window_handle"),
                    set_render_rectangle: symbol!(video, c"gst_video_overlay_set_render_rectangle"),
                };
                (gst.init)(std::ptr::null_mut(), std::ptr::null_mut());
                Some(gst)
            }
        })
        .as_ref()
        .ok_or_else(|| "此系统没有 GStreamer，无法播放实况照片".into())
    }

    struct Playing {
        movie: PathBuf,
        pipeline: *mut Element,
        bus: *mut Bus,
        watcher: Option<std::thread::JoinHandle<()>>,
    }

    thread_local! {
        static PLAYING: RefCell<Option<Playing>> = const { RefCell::new(None) };
    }

    pub fn playing() -> Option<PathBuf> {
        PLAYING.with(|playing| playing.borrow().as_ref().map(|now| now.movie.clone()))
    }

    /// Stop playback; call on the window's thread.
    pub fn stop() {
        let Some(mut now) = PLAYING.with(|playing| playing.borrow_mut().take()) else {
            return;
        };
        let Ok(gst) = gst() else {
            return;
        };
        // SAFETY: the pipeline and bus came from `play` and are released
        // once; flushing the bus wakes the watcher so it can be joined.
        unsafe {
            (gst.set_flushing)(now.bus, 1);
            if let Some(watcher) = now.watcher.take() {
                let _ = watcher.join();
            }
            (gst.set_state)(now.pipeline, STATE_NULL);
            (gst.object_unref)(now.bus);
            (gst.object_unref)(now.pipeline);
        }
    }

    /// Play `movie` muted in X11 window `window` at `rect` (x, y, width,
    /// height). The movie keeps its aspect ratio inside the rectangle
    /// (`fill` is not available through `GstVideoOverlay`). `ended` is
    /// called from a watcher thread when playback finishes or fails.
    pub fn play(
        window: c_ulong,
        rect: (i32, i32, i32, i32),
        movie: &Path,
        _fill: bool,
        ended: Box<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        stop();
        let gst = gst()?;
        let path = std::fs::canonicalize(movie).map_err(|error| error.to_string())?;
        let uri = CString::new(format!("file://{}", path.display())).map_err(|e| e.to_string())?;
        // SAFETY: GStreamer calls with live objects; property lists end in
        // NULL; the pipeline is kept in `PLAYING` until `stop`.
        unsafe {
            let pipeline = (gst.factory_make)(c"playbin".as_ptr(), std::ptr::null());
            if pipeline.is_null() {
                return Err("GStreamer 缺少 playbin 插件".into());
            }
            (gst.object_set)(
                pipeline,
                c"uri".as_ptr(),
                uri.as_ptr(),
                std::ptr::null::<c_char>(),
            );
            (gst.object_set)(
                pipeline,
                c"mute".as_ptr(),
                1 as c_int,
                std::ptr::null::<c_char>(),
            );
            (gst.set_window_handle)(pipeline, window as usize);
            let (x, y, width, height) = rect;
            (gst.set_render_rectangle)(pipeline, x, y, width, height);
            let bus = (gst.get_bus)(pipeline);
            let bus_address = bus as usize;
            let watcher = std::thread::spawn(move || {
                let Ok(gst) = self::gst() else {
                    return;
                };
                // The bus outlives the watcher (`stop` joins first).
                let message = (gst.timed_pop_filtered)(
                    bus_address as *mut Bus,
                    CLOCK_TIME_NONE,
                    MESSAGE_EOS | MESSAGE_ERROR,
                );
                if !message.is_null() {
                    (gst.message_unref)(message);
                    ended();
                }
            });
            (gst.set_state)(pipeline, STATE_PLAYING);
            PLAYING.with(|playing| {
                *playing.borrow_mut() = Some(Playing {
                    movie: movie.to_path_buf(),
                    pipeline,
                    bus,
                    watcher: Some(watcher),
                });
            });
        }
        Ok(())
    }
}
