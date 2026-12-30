//! The application window: lifecycle, event routing, drag and drop, the
//! canvas view for the AppKit front end.
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "macos")]
#[allow(deprecated)]
mod macos {
    use crate::app::{self, Action, App, Command, Panel};
    use crate::controls::{self, Chrome};
    use crate::draw::Painter;
    use crate::framework::{Event, Modifiers, Scroll, Window};
    use crate::{
        menu::{handle_menu, MENU_ABOUT, MENU_SETTINGS},
        system::ALLOW_TERMINATE,
    };
    use chromink_core::params::FieldKind;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{
        define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly,
    };
    use objc2_app_kit::{
        NSAccessibility, NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn,
        NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
        NSApplicationTerminateReply, NSButton, NSDragOperation, NSDraggingDestination,
        NSDraggingInfo, NSEvent, NSEventMask, NSEventModifierFlags, NSImage, NSMenuItem,
        NSPasteboardTypeFileURL, NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindow,
        NSWindowDelegate,
    };
    use objc2_foundation::{
        NSArray, NSNotification, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
    };
    use std::cell::{Cell, RefCell, RefMut};
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;

    #[derive(Default)]
    pub(crate) struct AppViewIvars {
        app: RefCell<Option<App>>,
        pending_open: RefCell<Option<PathBuf>>,
        redraw: Cell<bool>,
        chrome: RefCell<Option<Chrome>>,
        key_monitor: RefCell<Option<Retained<AnyObject>>>,
    }

    objc2::extern_class!(
        #[unsafe(super(NSView, objc2_app_kit::NSResponder, objc2_foundation::NSObject))]
        pub(crate) struct InkCanvas;
    );
    define_class!(
        // SAFETY: NSView has no extra subclassing requirements and the class does
        // not implement Drop. All AppKit access happens on the main thread.
        #[unsafe(super(InkCanvas))]
        #[thread_kind = MainThreadOnly]
        #[ivars = AppViewIvars]
        pub(crate) struct AppView;

        unsafe impl NSObjectProtocol for AppView {}

        unsafe impl NSApplicationDelegate for AppView {
            #[unsafe(method(applicationShouldTerminate:))]
            fn application_should_terminate(
                &self,
                _sender: &NSApplication,
            ) -> NSApplicationTerminateReply {
                if ALLOW_TERMINATE.load(Ordering::SeqCst) {
                    return NSApplicationTerminateReply::TerminateNow;
                }
                let Some(mut app)=self.app_mut() else {
                    return NSApplicationTerminateReply::TerminateCancel;
                };
                match app.core.quit() {
                    chromink_core::controller::Quit::Ready => {
                        return NSApplicationTerminateReply::TerminateNow;
                    }
                    chromink_core::controller::Quit::Marked => {
                        app.panel = Panel::DeleteClose;
                    }
                    chromink_core::controller::Quit::Cancel => {}
                }
                app.sync();
                NSApplicationTerminateReply::TerminateCancel
            }

            #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
            fn application_should_terminate_after_last_window_closed(
                &self,
                _sender: &NSApplication,
            ) -> bool {
                true
            }

            #[unsafe(method(application:openFile:))]
            fn application_open_file(&self, _sender: &NSApplication, filename: &NSString) -> bool {
                let path = PathBuf::from(filename.to_string());
                self.open_path(&path)
            }

            #[unsafe(method(application:openURLs:))]
            fn application_open_urls(
                &self,
                _sender: &NSApplication,
                urls: &NSArray<NSURL>,
            ) {
                for url in urls {
                    if let Some(path) = url.path() {
                        if self.open_path(&PathBuf::from(path.to_string())) {
                            return;
                        }
                    }
                }
            }

            #[unsafe(method(applicationWillTerminate:))]
            fn application_will_terminate(&self, _notification: &NSNotification) {
                self.with_app(App::save_session);
                ALLOW_TERMINATE.store(true, Ordering::SeqCst);
            }
        }

        unsafe impl NSWindowDelegate for AppView {
            #[unsafe(method(windowShouldClose:))]
            fn window_should_close(&self, _sender: &NSWindow) -> bool {
                if ALLOW_TERMINATE.load(Ordering::SeqCst) {
                    true
                } else {
                    self.with_app(App::close_or_prompt);
                    false
                }
            }

            #[unsafe(method(windowDidResize:))]
            fn window_did_resize(&self, _notification: &NSNotification) {
                self.invalidate_app();
                self.sync_native();
            }

            #[unsafe(method(windowDidMove:))]
            fn window_did_move(&self, _notification: &NSNotification) {
                self.invalidate_app();
            }

            #[unsafe(method(windowDidBecomeKey:))]
            fn window_did_become_key(&self, _notification: &NSNotification) {
                self.invalidate_app();
                self.sync_native();
            }

            #[unsafe(method(windowDidResignKey:))]
            fn window_did_resign_key(&self, _notification: &NSNotification) {
                self.with_app(|app|{
                    app.hover=None;
                    app.space=false;
                    app.invalidate();
                });
            }

            #[unsafe(method(windowDidEnterFullScreen:))]
            fn window_did_enter_full_screen(&self, _notification: &NSNotification) {
                self.set_fullscreen(true);
            }

            #[unsafe(method(windowDidExitFullScreen:))]
            fn window_did_exit_full_screen(&self, _notification: &NSNotification) {
                self.set_fullscreen(false);
            }
        }

        unsafe impl NSDraggingDestination for AppView {
            #[unsafe(method(draggingEntered:))]
            fn dragging_entered(
                &self,
                sender: &ProtocolObject<dyn NSDraggingInfo>,
            ) -> NSDragOperation {
                if self.dragged_path(sender).is_some() {
                    NSDragOperation::Copy
                } else {
                    NSDragOperation::None
                }
            }

            #[unsafe(method(prepareForDragOperation:))]
            fn prepare_for_drag_operation(
                &self,
                _sender: &ProtocolObject<dyn NSDraggingInfo>,
            ) -> bool {
                true
            }

            #[unsafe(method(performDragOperation:))]
            fn perform_drag_operation(
                &self,
                sender: &ProtocolObject<dyn NSDraggingInfo>,
            ) -> bool {
                if let Some(path)=self.dragged_path(sender) {
                    let opened = self.open_path(&path);
                    self.sync_native();
                    opened
                } else {
                    false
                }
            }
        }

        impl AppView {
            #[unsafe(method(menuAction:))]
            fn menu_action(&self, sender: &NSMenuItem) {
                let tag = sender.tag();
                self.with_app(|app| handle_menu(app, tag));
                self.sync_native();
            }

            #[unsafe(method(engineReady:))]
            fn engine_ready(&self, _sender: Option<&AnyObject>) {
                self.with_app(App::on_ready);
                self.sync_native();
            }

            #[unsafe(method(tick:))]
            fn tick(&self, _timer: &objc2_foundation::NSTimer) {
                self.with_app(|app|{
                    if let Some(path)=self.ivars().pending_open.take(){app.open_path(&path);}
                    if self.ivars().redraw.replace(false){app.invalidate();}
                    app.tick();
                });
                self.sync_native();
            }

            #[unsafe(method(nativeAction:))]
            fn native_action(&self, sender: &NSButton) {
                let tag=sender.tag();
                let Some(mut app)=self.app_mut() else {return;};
                app.last_pointer_move=std::time::Instant::now();
                if let Some(field)=controls::field_from_tag(tag) {
                    if let Some(chrome)=self.ivars().chrome.borrow_mut().as_mut() {
                        controls::dismiss(chrome,&mut app);
                    }
                    match field.kind() {
                        FieldKind::Select(_) => {
                            // NSMenu sends the selection synchronously in a nested loop.
                            let selected=app.core.field_select_index(field);
                            drop(app);
                            controls::select_menu(self,selected,sender);
                            self.sync_native();
                            return;
                        }
                        FieldKind::Toggle => app.click_field(field),
                        FieldKind::Number | FieldKind::Text => {
                            if chromink_core::params::FILTER_FIELDS.contains(&field) && !app.field_active(field) {
                                app.focus_field(field,false);
                            } else if let Some(chrome)=self.ivars().chrome.borrow_mut().as_mut(){
                                controls::open_editor(chrome, &app, self, sender);
                            }
                        }
                    }
                } else if let Some(action)=controls::action_from_tag(tag){
                    app.handle_action(action);
                }
                drop(app);
                self.sync_native();
            }

            #[unsafe(method(nativeDoubleAction:))]
            fn native_double_action(&self, sender: &NSButton) {
                self.control_action(|app|{
                    if let Some(field)=controls::field_from_tag(sender.tag()) {
                        app.reset_field(field);
                    }
                });
            }

            #[unsafe(method(nativeScrollAction:))]
            fn native_scroll_action(&self, sender: &NSButton) {
                let Some(field)=controls::field_from_tag(sender.tag()) else {return;};
                let Some(mtm)=MainThreadMarker::new() else {return;};
                if let Some(event)=NSApplication::sharedApplication(mtm).currentEvent(){
                    let delta=wheel_delta(&event);
                    if delta!=0 {self.control_action(|app|app.scroll_field(field,delta));}
                }
            }

            #[unsafe(method(nativeRightAction:))]
            fn native_right_action(&self, sender: &NSButton) {
                self.control_action(|app|{
                    match controls::action_from_tag(sender.tag()) {
                        Some(Action::Field(field))=>app.reset_field(field),
                        Some(Action::Command(Command::SaveImage))=>app.handle_action(Action::SaveImageAs),
                        Some(Action::Command(Command::SaveSvg))=>app.handle_action(Action::SaveSvgAs),
                        Some(Action::Command(Command::SortSlot(slot)))=>app.run(|core|core.choose_sort_folder(slot)),
                        _=>app.panel=Panel::Menu,
                    }
                });
            }

            #[unsafe(method(nativeSelectItem:))]
            fn native_select_item(&self, sender: &objc2_app_kit::NSMenuItem) {
                let tag=sender.tag();
                if let Some(field)=controls::field_from_tag(tag/100){
                    self.control_action(|app|app.run(|core|core.set_field_select(field,(tag%100) as usize)));
                }
            }

            #[unsafe(method(nativeEditorApply:))]
            fn native_editor_apply(&self, _sender: &AnyObject) {
                self.control_action(|app|{
                    if let Some(chrome)=self.ivars().chrome.borrow_mut().as_mut() {
                        controls::editor_apply(chrome,app);
                    }
                });
            }
        }
    );

    fn wheel_delta(event: &NSEvent) -> i32 {
        let dy = event.scrollingDeltaY();
        if event.hasPreciseScrollingDeltas() {
            (dy * 12.0).round() as i32
        } else if dy != 0.0 {
            // Line deltas can be fractional even for a complete mouse-wheel detent.
            (dy.signum() * 120.0) as i32
        } else {
            0
        }
    }

    impl AppView {
        pub(crate) fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(AppViewIvars::default());
            let view: Retained<Self> = unsafe {
                msg_send![super(this), initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1280.0, 860.0))]
            };
            view.setAutoresizingMask(
                objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
                    | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            let options = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveInKeyWindow
                | NSTrackingAreaOptions::InVisibleRect;
            let tracking = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
                    options,
                    Some(&*view),
                    None,
                )
            };
            view.addTrackingArea(&tracking);
            unsafe {
                view.registerForDraggedTypes(&NSArray::from_slice(&[NSPasteboardTypeFileURL]));
            }
            let ns_view: &NSView = &view;
            let target: &AnyObject = &view;
            let chrome = controls::install(ns_view, target, mtm);
            *view.ivars().chrome.borrow_mut() = Some(chrome);
            view.setAccessibilityElement(true);
            view.setAccessibilityRole(Some(&NSString::from_str("AXGroup")));
            view.setAccessibilityLabel(Some(&NSString::from_str("Chromink 画布")));
            view.install_escape_monitor();
            view
        }

        pub(crate) fn install_escape_monitor(&self) {
            let weak_view = objc2::rc::Weak::new(self);
            let handler = block2::RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| {
                let code = unsafe { event.as_ref() }.keyCode();
                let Some(view) = weak_view.load() else {
                    return event.as_ptr();
                };
                let Some(mut app) = view.app_mut() else {
                    return event.as_ptr();
                };
                // Return applies the open value editor even though the popover's
                // text field lives in its own window.
                if code == 36 || code == 76 {
                    let open = view
                        .ivars()
                        .chrome
                        .borrow()
                        .as_ref()
                        .is_some_and(|chrome| chrome.editor.is_some());
                    if !open {
                        return event.as_ptr();
                    }
                    app.last_pointer_move = std::time::Instant::now();
                    if let Some(chrome) = view.ivars().chrome.borrow_mut().as_mut() {
                        controls::editor_apply(chrome, &mut app);
                    }
                    drop(app);
                    view.sync_native();
                    return std::ptr::null_mut();
                }
                if code != 53 {
                    return event.as_ptr();
                }
                let open = app.panel != Panel::None
                    || view.ivars().chrome.borrow().as_ref().is_some_and(|chrome| {
                        chrome.editor.is_some() || chrome.panel != Panel::None
                    });
                if !open {
                    return event.as_ptr();
                }
                if let Some(chrome) = view.ivars().chrome.borrow_mut().as_mut() {
                    if let Some(popover) = chrome.popover.take() {
                        popover.close();
                    }
                    chrome.editor = None;
                    chrome.panel = Panel::None;
                }
                app.close_panel();
                app.editor = None;
                app.last_pointer_move = std::time::Instant::now();
                drop(app);
                view.sync_native();
                std::ptr::null_mut()
            });
            let monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::KeyDown,
                    &handler,
                )
            };
            *self.ivars().key_monitor.borrow_mut() = monitor;
        }

        /// A native modal loop can re-enter a callback. Never hand out a
        /// second mutable reference to the running application.
        fn app_mut(&self) -> Option<RefMut<'_, App>> {
            RefMut::filter_map(self.ivars().app.try_borrow_mut().ok()?, Option::as_mut).ok()
        }

        fn with_app(&self, action: impl FnOnce(&mut App)) -> bool {
            let Some(mut app) = self.app_mut() else {
                return false;
            };
            action(&mut app);
            true
        }

        fn control_action(&self, action: impl FnOnce(&mut App)) {
            self.with_app(|app| {
                app.last_pointer_move = std::time::Instant::now();
                action(app);
            });
            self.sync_native();
        }

        fn set_fullscreen(&self, enabled: bool) {
            self.with_app(|app| app.fullscreen = enabled);
            self.invalidate_app();
            self.sync_native();
        }

        fn open_path(&self, path: &std::path::Path) -> bool {
            if !self.with_app(|app| app.open_path(path)) {
                self.ivars().pending_open.replace(Some(path.to_owned()));
            }
            true
        }

        fn invalidate_app(&self) {
            self.setNeedsDisplay(true);
        }

        fn sync_native(&self) {
            let Some(mut state) = self.app_mut() else {
                return;
            };
            let app = &mut *state;
            match app.panel {
                Panel::Menu => {
                    app.panel = Panel::None;
                    let point = self.context_point(app);
                    app.menu_pos = (0, 0);
                    drop(state);
                    let items = [("设置…", MENU_SETTINGS), ("关于 Chromink", MENU_ABOUT)];
                    controls::context_menu(self, self, point, &items);
                    return;
                }
                Panel::About => {
                    app.panel = Panel::None;
                    drop(state);
                    self.show_about();
                    return;
                }
                Panel::DeleteClose => {
                    app.panel = Panel::None;
                    let count = app.core.marks.len();
                    drop(state);
                    self.show_delete_close(count);
                    return;
                }
                _ => {}
            }
            if let Some(chrome) = self.ivars().chrome.borrow_mut().as_mut() {
                if chrome
                    .editor
                    .as_ref()
                    .is_some_and(|editor| !editor.popover.isShown())
                {
                    chrome.editor = None;
                    chrome.popover = None;
                }
                if chrome.panel != Panel::None
                    && chrome
                        .popover
                        .as_ref()
                        .is_some_and(|popover| !popover.isShown())
                {
                    chrome.panel = Panel::None;
                    chrome.popover = None;
                    app.panel = Panel::None;
                }
                let view: &NSView = self;
                let target: &AnyObject = self;
                controls::sync(view, target, chrome, app);
            }
        }

        pub(crate) fn context_point(&self, app: &App) -> NSPoint {
            if app.menu_pos != (0, 0) {
                return NSPoint::new(app.menu_pos.0 as f64, app.menu_pos.1 as f64);
            }
            let Some(window) = self.window() else {
                return NSPoint::new(10.0, 10.0);
            };
            let point = window.mouseLocationOutsideOfEventStream();
            let local = self.convertPoint_fromView(point, None);
            NSPoint::new(local.x, local.y)
        }

        fn show_about(&self) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let path = std::env::current_exe()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&NSString::from_str(&format!(
                "Chromink · 描彩 {}",
                app::VERSION
            )));
            alert.setInformativeText(&NSString::from_str(&format!(
            "位图查看、减色与 SVG 描摹。所有处理都在本机完成，不上传图片。\n\n主页：{}\n程序：{}",
            app::HOMEPAGE,
            path
        )));
            alert.addButtonWithTitle(&NSString::from_str("好"));
            alert.addButtonWithTitle(&NSString::from_str("查看快捷键"));
            if alert.runModal() == NSAlertSecondButtonReturn {
                self.with_app(App::open_shortcuts);
            }
            self.sync_native();
        }

        fn show_delete_close(&self, count: usize) {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&NSString::from_str("处理标记删除"));
            alert.setInformativeText(&NSString::from_str(&format!(
                "还有 {} 个文件被标记为删除。永久删除不会进入回收站。",
                count
            )));
            alert.addButtonWithTitle(&NSString::from_str("永久删除并退出"));
            alert.addButtonWithTitle(&NSString::from_str("保留并退出"));
            alert.addButtonWithTitle(&NSString::from_str("返回"));
            let response = alert.runModal();
            if response == NSAlertFirstButtonReturn {
                self.with_app(|app| app.handle_action(Action::DeleteAllAndExit));
            } else if response == NSAlertSecondButtonReturn {
                self.with_app(|app| app.handle_action(Action::KeepAndExit));
            }
            self.sync_native();
        }

        pub(crate) fn dragged_path(
            &self,
            sender: &ProtocolObject<dyn NSDraggingInfo>,
        ) -> Option<PathBuf> {
            let pasteboard = sender.draggingPasteboard();
            let property =
                unsafe { pasteboard.propertyListForType(objc2_app_kit::NSFilenamesPboardType) }?;
            let array = property.downcast::<NSArray>().ok()?;
            let first = array.firstObject()?;
            let name = first.downcast::<NSString>().ok()?;
            Some(PathBuf::from(name.to_string()))
        }

        pub(crate) fn update_cursor(&self) {
            let Some(window) = self.window() else {
                return;
            };
            let point = window.mouseLocationOutsideOfEventStream();
            let local = self.convertPoint_fromView(point, None);
            let (x, y) = (local.x.round() as i32, local.y.round() as i32);
            let Some(app) = self.app_mut() else {
                return;
            };
            let cursor = if let Some(_hit) = app.hit_at(x, y) {
                objc2_app_kit::NSCursor::pointingHandCursor()
            } else if app.layout().drag == chromink_core::layout::Drag::CropBox
                && app.image_rect().is_some()
            {
                objc2_app_kit::NSCursor::crosshairCursor()
            } else if app.space {
                objc2_app_kit::NSCursor::closedHandCursor()
            } else if app.layout().drag == chromink_core::layout::Drag::Window
                && app
                    .image_rect()
                    .is_some_and(|rect| rect.contains(x as f64, y as f64))
            {
                objc2_app_kit::NSCursor::openHandCursor()
            } else {
                objc2_app_kit::NSCursor::arrowCursor()
            };
            cursor.set();
        }
    }

    extern "C" {
        fn ink_install_menu(view: &AppView);
        fn ink_window(view: &AppView) -> *mut NSWindow;
        fn ink_run(window: &NSWindow, view: &AppView);
    }
    #[no_mangle]
    extern "C" fn ink_paint(view: &AppView, ctx: *mut c_void) {
        if !view.with_app(|app| {
            crate::canvas::paint(app, &mut Painter(ctx), |_, _, hdr| {
                crate::hdr::place(view, hdr)
            });
        }) {
            view.ivars().redraw.set(true);
        }
    }

    fn modifiers(bits: usize) -> Modifiers {
        let flags = NSEventModifierFlags(bits);
        Modifiers {
            shift: flags.contains(NSEventModifierFlags::Shift),
            command: flags.contains(NSEventModifierFlags::Command),
            control: flags.contains(NSEventModifierFlags::Control),
            alt: flags.contains(NSEventModifierFlags::Option),
        }
    }
    #[no_mangle]
    extern "C" fn ink_pointer(
        view: &AppView,
        kind: i32,
        x: i32,
        y: i32,
        twice: bool,
        flags: usize,
    ) {
        let event = match kind {
            0 => Event::Move(x, y),
            1 => Event::Down {
                button: 0,
                x,
                y,
                twice,
            },
            2 => Event::Up(x, y),
            3 => Event::Down {
                button: 2,
                x,
                y,
                twice: false,
            },
            5 => Event::Leave,
            _ => return,
        };
        view.with_app(|app| app.dispatch(event, modifiers(flags)));
        if kind == 3 {
            view.sync_native();
        }
        if kind != 5 {
            view.update_cursor();
        }
    }
    #[no_mangle]
    extern "C" fn ink_scroll(
        view: &AppView,
        x: i32,
        y: i32,
        dy: f64,
        precise: bool,
        discrete: bool,
        began: bool,
        momentum: bool,
        flags: usize,
    ) {
        if dy == 0. || !dy.is_finite() {
            return;
        }
        let scroll = Scroll {
            units: if discrete && !momentum || !precise {
                dy.signum() * 120.
            } else {
                dy * 12.
            },
            gesture: !discrete || momentum,
            began,
            momentum,
        };
        view.with_app(|app| app.dispatch(Event::Scroll(x, y, scroll), modifiers(flags)));
        view.update_cursor();
    }
    #[no_mangle]
    extern "C" fn ink_keyboard(view: &AppView, key: u32, down: bool, flags: usize) {
        view.with_app(|app| app.dispatch(Event::Key(key, down), modifiers(flags)));
        view.update_cursor();
    }

    pub fn run(startup: Option<PathBuf>) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("必须在主线程启动 AppKit")?;
        let application = NSApplication::sharedApplication(mtm);
        let data = objc2_foundation::NSData::with_bytes(include_bytes!("Chromink.icns"));
        if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &data) {
            // SAFETY: AppKit is running on the main thread and retains the image.
            unsafe { application.setApplicationIconImage(Some(&icon)) };
        }
        application.setActivationPolicy(NSApplicationActivationPolicy::Regular);

        let view = AppView::new(mtm);
        let window = unsafe { Retained::from_raw(ink_window(&view)) }.ok_or("无法创建窗口")?;
        // Install the application delegate before constructing `App`, so a file
        // opened from Finder during a cold launch is queued instead of dropped.
        application.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        let handle = Window(&*view as *const AppView as *mut c_void);
        let mut app = App::new(handle, startup)?;
        if let Some(path) = view.ivars().pending_open.take() {
            app.open_path(&path);
        }
        view.ivars().app.replace(Some(app));
        view.sync_native();

        unsafe {
            ink_install_menu(&view);
            ink_run(&window, &view);
        }
        Ok(())
    }
}
