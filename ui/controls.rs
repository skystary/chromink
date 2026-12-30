//! Native AppKit chrome.
//!
//! Core Graphics draws the canvas, crop and image info overlays. AppKit hosts `NSButton` parameter buttons, a
//! native title label, `NSTextField` editors and `NSPopover` panels. Controls
//! live in the same flipped `NSView` as the canvas and are laid out manually so
//! the floating toolbar keeps its position while the window resizes.
#[cfg(target_os = "macos")]
pub(crate) use macos::*;

#[cfg(target_os = "macos")]
mod macos {
    use super::Edit;
    use crate::app::{Action, App, Command, Mode, Panel};
    use chromink_core::layout::Item;
    use chromink_core::params::{Field, FieldKind};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAccessibility, NSBezelStyle, NSButton, NSButtonType, NSCellImagePosition, NSControlSize,
        NSFont, NSImage, NSLineBreakMode, NSMenu, NSPopover, NSPopoverBehavior, NSScrollView,
        NSTextAlignment, NSTextField, NSTextView, NSView, NSVisualEffectBlendingMode,
        NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowButton,
    };
    use objc2_foundation::{NSRect, NSRectEdge, NSSize, NSString};

    const TOP_BUTTON: f64 = 26.0;
    const BAR_BUTTON_H: f64 = 30.0;
    const QUICK_BUTTON_H: f64 = 48.0;
    const BAR_GAP: f64 = 6.0;
    const BAR_PAD: f64 = 8.0;
    const FADE_STEP: f64 = 0.5;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(objc2_foundation::NSPoint::new(x, y), NSSize::new(w, h))
    }

    fn ns(text: &str) -> Retained<NSString> {
        NSString::from_str(text)
    }

    fn set_text_color(text: &NSTextField, color: &objc2_app_kit::NSColor) {
        text.setTextColor(Some(color));
    }

    objc2::extern_class!(
        #[unsafe(super(
            NSButton,
            objc2_app_kit::NSControl,
            NSView,
            objc2_app_kit::NSResponder,
            objc2_foundation::NSObject
        ))]
        pub(crate) struct ChromeButton;
    );
    objc2::extern_class!(
        #[unsafe(super(
            NSVisualEffectView,
            NSView,
            objc2_app_kit::NSResponder,
            objc2_foundation::NSObject
        ))]
        struct ChromeBackdrop;
    );
    objc2::extern_class!(
        #[unsafe(super(NSView, objc2_app_kit::NSResponder, objc2_foundation::NSObject))]
        struct ChromeTray;
    );
    impl ChromeButton {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            unsafe { msg_send![Self::alloc(mtm),initWithFrame:rect(0.,0.,0.,0.)] }
        }
        fn cancel_pending(&self) {
            unsafe {
                let _: () = msg_send![self, cancelPending];
            }
        }
    }
    impl ChromeBackdrop {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            unsafe { msg_send![Self::alloc(mtm),initWithFrame:rect(0.,0.,0.,0.)] }
        }
    }
    impl ChromeTray {
        fn view(mtm: MainThreadMarker) -> Retained<NSView> {
            let view: Retained<Self> =
                unsafe { msg_send![Self::alloc(mtm),initWithFrame:rect(0.,0.,0.,0.)] };
            view.into_super()
        }
    }

    fn set_symbol(button: &ChromeButton, symbol: &str) {
        if let Some(image) =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), Some(&ns("")))
        {
            image.setSize(NSSize::new(17.0, 17.0));
            button.setImage(Some(&image));
        }
    }

    fn style_icon_button(button: &ChromeButton, target: &AnyObject, tag: isize, symbol: &str) {
        set_symbol(button, symbol);
        button.setImagePosition(NSCellImagePosition::ImageOnly);
        button.setBordered(false);
        button.setButtonType(NSButtonType::MomentaryChange);
        button.setTag(tag);
        unsafe {
            button.setTarget(Some(target));
            button.setAction(Some(sel!(nativeAction:)));
        }
    }

    fn style_pill_button(button: &ChromeButton, target: &AnyObject, tag: isize) {
        button.setBezelStyle(NSBezelStyle::Push);
        button.setControlSize(NSControlSize::Small);
        button.setFont(Some(&NSFont::systemFontOfSize(11.5)));
        button.setTag(tag);
        unsafe {
            button.setTarget(Some(target));
            button.setAction(Some(sel!(nativeAction:)));
        }
    }

    fn rounded(view: &NSVisualEffectView, radius: f64) {
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setCornerRadius(radius);
            layer.setMasksToBounds(true);
        }
    }

    fn effect_view(
        mtm: MainThreadMarker,
        material: NSVisualEffectMaterial,
    ) -> Retained<NSVisualEffectView> {
        let view = ChromeBackdrop::new(mtm);
        view.setMaterial(material);
        view.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
        view.setState(NSVisualEffectState::Active);
        view.into_super()
    }

    fn label(
        mtm: MainThreadMarker,
        size: f64,
        color: &objc2_app_kit::NSColor,
    ) -> Retained<NSTextField> {
        let field = NSTextField::labelWithString(&ns(""), mtm);
        field.setFont(Some(&NSFont::systemFontOfSize(size)));
        set_text_color(&field, color);
        field.setAlignment(NSTextAlignment::Center);
        field.setEditable(false);
        field.setSelectable(false);
        field.setBordered(false);
        field.setDrawsBackground(false);
        if let Some(cell) = field.cell() {
            cell.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            cell.setUsesSingleLineMode(true);
        }
        field
    }

    pub(crate) struct EditorUi {
        pub field: Field,
        pub popover: Retained<NSPopover>,
        pub text: Retained<NSTextField>,
        pub error: Retained<NSTextField>,
    }

    pub(crate) struct Chrome {
        title_pill: Retained<NSVisualEffectView>,
        title: Retained<NSTextField>,
        hidden: Retained<ChromeButton>,
        up: Retained<ChromeButton>,
        info: Retained<ChromeButton>,
        notifications: Retained<ChromeButton>,
        bar: Retained<NSView>,
        status_pill: Retained<NSVisualEffectView>,
        status: Retained<NSTextField>,
        rows: Vec<Vec<(Retained<ChromeButton>, f64)>>,
        bar_height: f64,
        mode: Option<Mode>,
        has_source: bool,
        alpha: f64,
        pub popover: Option<Retained<NSPopover>>,
        pub panel: Panel,
        pub editor: Option<EditorUi>,
        panel_text: Option<Retained<NSTextView>>,
        panel_message: Option<Retained<NSTextField>>,
        panel_count: Option<Retained<NSTextField>>,
        panel_status: Option<Retained<NSTextField>>,
        settings_checks: Vec<Retained<ChromeButton>>,
    }

    impl Chrome {
        fn buttons(&self) -> impl Iterator<Item = &Retained<ChromeButton>> {
            self.rows
                .iter()
                .flat_map(|row| row.iter().map(|(button, _)| button))
                .chain([&self.hidden, &self.up, &self.info, &self.notifications])
        }

        fn cancel_pending(&self) {
            for button in self.buttons() {
                button.cancel_pending();
            }
        }
    }

    pub(crate) fn install(parent: &NSView, target: &AnyObject, mtm: MainThreadMarker) -> Chrome {
        let title_pill = effect_view(mtm, NSVisualEffectMaterial::HUDWindow);
        rounded(&title_pill, 15.0);
        let title = label(mtm, 13.0, &objc2_app_kit::NSColor::labelColor());
        title_pill.addSubview(&title);

        let hidden = ChromeButton::new(mtm);
        style_icon_button(
            &hidden,
            target,
            super::action_tag(Action::GalleryHidden),
            "eye",
        );
        hidden.setToolTip(Some(&ns("显示或隐藏项目")));
        hidden.setAccessibilityLabel(Some(&ns("显示或隐藏项目")));

        let up = ChromeButton::new(mtm);
        style_icon_button(
            &up,
            target,
            super::action_tag(Action::GalleryUp),
            "arrow.up",
        );
        up.setToolTip(Some(&ns("上一级文件夹")));
        up.setAccessibilityLabel(Some(&ns("上一级文件夹")));

        let info = ChromeButton::new(mtm);
        style_icon_button(
            &info,
            target,
            super::action_tag(Action::Info),
            "info.circle",
        );
        info.setToolTip(Some(&ns("图片信息")));
        info.setAccessibilityLabel(Some(&ns("图片信息")));

        let notifications = ChromeButton::new(mtm);
        style_icon_button(
            &notifications,
            target,
            super::action_tag(Action::Notifications),
            "bell",
        );
        notifications.setToolTip(Some(&ns("消息通知")));
        notifications.setAccessibilityLabel(Some(&ns("消息通知")));

        let bar = ChromeTray::view(mtm);

        let status_pill = effect_view(mtm, NSVisualEffectMaterial::HUDWindow);
        rounded(&status_pill, 14.0);
        let status = label(mtm, 12.0, &objc2_app_kit::NSColor::labelColor());
        status_pill.addSubview(&status);

        for view in [
            &*title_pill as &NSView,
            &*hidden,
            &*up,
            &*info,
            &*notifications,
            &*bar,
            &*status_pill,
        ] {
            view.setHidden(true);
            parent.addSubview(view);
        }

        Chrome {
            title_pill,
            title,
            hidden,
            up,
            info,
            notifications,
            bar,
            status_pill,
            status,
            rows: Vec::new(),
            bar_height: 0.0,
            mode: None,
            has_source: false,
            alpha: 0.0,
            popover: None,
            panel: Panel::None,
            editor: None,
            panel_text: None,
            panel_message: None,
            panel_count: None,
            panel_status: None,
            settings_checks: Vec::new(),
        }
    }

    fn rebuild_bar(chrome: &mut Chrome, target: &AnyObject, mtm: MainThreadMarker, app: &App) {
        chrome.cancel_pending();
        for row in chrome.rows.drain(..) {
            for (button, _) in row {
                button.removeFromSuperview();
            }
        }
        // Core decides the sections; this only turns items into buttons.
        let layout = app.layout();
        chrome.bar_height = layout.toolbar_height;
        for section in &layout.sections {
            let mut row = Vec::new();
            for item in &section.items {
                let button = ChromeButton::new(mtm);
                let (tag, title, kind, min, max, pad, height) = match item {
                    Item::Field(field) => (
                        super::field_tag(*field),
                        field.short_label(),
                        Some(field.kind()),
                        48.0,
                        150.0,
                        10.0,
                        BAR_BUTTON_H,
                    ),
                    Item::Command(Command::SortSlot(slot)) => (
                        super::action_tag(Action::Command(Command::SortSlot(*slot))),
                        Command::SortSlot(*slot).label(),
                        None,
                        126.0,
                        126.0,
                        0.0,
                        QUICK_BUTTON_H,
                    ),
                    Item::Command(command) => (
                        super::action_tag(Action::Command(*command)),
                        command.label(),
                        None,
                        52.0,
                        160.0,
                        12.0,
                        BAR_BUTTON_H,
                    ),
                };
                style_pill_button(&button, target, tag);
                button.setButtonType(if matches!(kind, Some(FieldKind::Toggle)) {
                    NSButtonType::PushOnPushOff
                } else {
                    NSButtonType::MomentaryPushIn
                });
                button.setTitle(&ns(title));
                button.sizeToFit();
                let width = button.frame().size.width.clamp(min, max) + pad;
                button.setFrameSize(NSSize::new(width, height));
                chrome.bar.addSubview(&button);
                row.push((button, width));
            }
            chrome.rows.push(row);
        }
    }

    fn update_buttons(chrome: &Chrome, app: &App) {
        for button in chrome.buttons() {
            let tag = button.tag();
            if let Some(field) = super::field_from_tag(tag) {
                let enabled = app.field_enabled(field);
                button.setEnabled(enabled);
                let active = app.field_active(field);
                if matches!(field.kind(), FieldKind::Toggle) {
                    button.setState(if active {
                        objc2_app_kit::NSControlStateValueOn
                    } else {
                        objc2_app_kit::NSControlStateValueOff
                    });
                }
                if active {
                    button.setContentTintColor(Some(&objc2_app_kit::NSColor::controlAccentColor()));
                } else {
                    button.setContentTintColor(None);
                }
                let tooltip = format!(
                    "{}：{}\n{}",
                    field.name(),
                    app.field_text(field),
                    field.hint()
                );
                button.setToolTip(Some(&ns(&tooltip)));
            } else if let Some(action) = super::action_from_tag(tag) {
                match action {
                    Action::Command(Command::SaveImage)
                    | Action::Command(Command::SaveSvg)
                    | Action::Command(Command::FilterSave)
                    | Action::Command(Command::CorrectionSave) => {
                        button.setToolTip(Some(&ns("保存（⌘S）· 右键另存为")));
                    }
                    Action::Command(Command::Print) => button.setToolTip(Some(&ns("打印（⌘P）"))),
                    Action::Command(Command::PlayLive) => {
                        let live = app.core.live_video().is_some();
                        button.setEnabled(live);
                        button.setToolTip(Some(&ns(if live {
                            "播放实况照片"
                        } else {
                            "不是实况照片"
                        })));
                    }
                    Action::Notifications => {
                        let symbol = if app.messages.is_empty() {
                            "bell"
                        } else {
                            "bell.badge"
                        };
                        set_symbol(button, symbol);
                        button.setToolTip(Some(&ns(if app.messages.is_empty() {
                            "消息通知"
                        } else {
                            "消息通知（有新消息）"
                        })));
                    }
                    Action::Command(Command::SortSlot(slot)) => {
                        button.setTitle(&ns(&match app.core.sort.folders[slot].as_ref() {
                            Some(path) => path
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.display().to_string()),
                            None => "选择文件夹".to_string(),
                        }));
                        let tooltip = match app.core.sort.folders[slot].as_ref() {
                            Some(path) => {
                                format!("{} · 点击移入 · 右键重新选择", path.display())
                            }
                            None => "点击选择文件夹".to_string(),
                        };
                        button.setToolTip(Some(&ns(&tooltip)));
                    }
                    _ => {}
                }
            }
        }
    }

    fn layout(chrome: &mut Chrome, app: &mut App, parent: &NSView) {
        let size = parent.bounds().size;
        let width = size.width;
        let height = size.height;
        app.client_w = width.max(1.0) as i32;
        app.client_h = height.max(1.0) as i32;

        // AppKit positions the traffic lights. Convert their bounds to the flipped canvas.
        let mut center_y = 18.0;
        let mut x: f64 = 12.0;
        let mut lights = Vec::new();
        if let Some(window) = parent.window() {
            for kind in [
                NSWindowButton::CloseButton,
                NSWindowButton::MiniaturizeButton,
                NSWindowButton::ZoomButton,
            ] {
                if let Some(button) = window.standardWindowButton(kind) {
                    if !app.fullscreen {
                        let frame = parent.convertRect_fromView(button.bounds(), Some(&button));
                        center_y = frame.origin.y + frame.size.height / 2.0;
                        x = x.max(frame.origin.x + frame.size.width + 10.0);
                    }
                    lights.push(button);
                }
            }
        }
        let top_y = center_y - TOP_BUTTON / 2.0;
        let gallery = app.layout().overlay == chromink_core::layout::Overlay::Gallery;
        chrome
            .hidden
            .setFrame(rect(x, top_y, TOP_BUTTON, TOP_BUTTON));
        if gallery {
            x += TOP_BUTTON + 8.0;
        }
        chrome.up.setFrame(rect(x, top_y, TOP_BUTTON, TOP_BUTTON));

        let mut right = width - 12.0 - TOP_BUTTON;
        chrome
            .info
            .setFrame(rect(right, top_y, TOP_BUTTON, TOP_BUTTON));
        right -= TOP_BUTTON + 6.0;
        chrome
            .notifications
            .setFrame(rect(right, top_y, TOP_BUTTON, TOP_BUTTON));
        if gallery {
            x += TOP_BUTTON + 8.0;
        }

        let info_text = if gallery {
            app.core
                .gallery
                .listing
                .as_ref()
                .map(|listing| listing.path.display().to_string())
                .unwrap_or_else(|| "图库".into())
        } else {
            app.title_info()
        };
        chrome.title.setStringValue(&ns(&info_text));
        chrome.title.sizeToFit();
        let label = chrome.title.frame().size;
        let margin = x.max(width - right + 8.0);
        let available = (width - 2.0 * margin).clamp(80.0, 640.0);
        let title_w = (label.width + 24.0).clamp(80.0, available);
        let pill_h = 24.0;
        chrome.title_pill.setFrame(rect(
            (width - title_w) / 2.0,
            center_y - pill_h / 2.0,
            title_w,
            pill_h,
        ));
        chrome.title.setFrame(rect(
            12.0,
            (pill_h - label.height) / 2.0,
            title_w - 24.0,
            label.height,
        ));

        // Bottom toolbar: buttons only, no shared backdrop.
        let rows: Vec<f64> = chrome
            .rows
            .iter()
            .map(|row| {
                row.iter().map(|(_, w)| *w).sum::<f64>()
                    + BAR_GAP * row.len().saturating_sub(1) as f64
            })
            .collect();
        let bar_w = (rows.iter().cloned().fold(0.0, f64::max) + BAR_PAD * 2.0).max(80.0);
        let bar_h = chrome.bar_height;
        let bar_x = (width - bar_w) / 2.0;
        let bar_y = height - bar_h - 12.0;
        chrome.bar.setFrame(rect(bar_x, bar_y, bar_w, bar_h));
        let quick = app.layout().large_buttons;
        let button_h = if quick { QUICK_BUTTON_H } else { BAR_BUTTON_H };
        for (row_index, row) in chrome.rows.iter().enumerate() {
            let row_w = rows.get(row_index).copied().unwrap_or(0.0);
            let mut bx = (bar_w - row_w) / 2.0;
            let by = if quick {
                (bar_h - button_h) / 2.0
            } else {
                bar_h - 8.0 - button_h - row_index as f64 * (button_h + BAR_GAP)
            };
            for (button, button_w) in row {
                button.setFrame(rect(bx, by, *button_w, button_h));
                bx += *button_w + BAR_GAP;
            }
        }

        // Status pill sits just above the toolbar (or near the bottom without it).
        chrome.status.sizeToFit();
        let status_w =
            (chrome.status.frame().size.width + 24.0).clamp(80.0, (width - 40.0).max(80.0));
        let status_y = if bar_h > 0.0 {
            bar_y - 34.0
        } else {
            height - 44.0
        };
        chrome
            .status_pill
            .setFrame(rect((width - status_w) / 2.0, status_y, status_w, 28.0));
        chrome
            .status
            .setFrame(rect(12.0, 4.0, status_w - 24.0, 20.0));

        // Native controls can consume mouseMoved: before it reaches the canvas.
        let shown = app.layout();
        let allowed = !app.borderless && shown.chrome;
        let info = !gallery && app.core.entry.is_some();
        let notifications = shown.notifications && !app.messages.is_empty();
        let bar = bar_h > 0.0 && !gallery;
        let over = |view: &NSView| {
            let Some(window) = parent.window() else {
                return false;
            };
            let point =
                view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
            let bounds = view.bounds();
            point.x >= 0.0
                && point.y >= 0.0
                && point.x < bounds.size.width
                && point.y < bounds.size.height
        };
        let hovering = allowed
            && (over(&chrome.title_pill)
                || (gallery && (over(&chrome.hidden) || over(&chrome.up)))
                || (info && over(&chrome.info))
                || (notifications && over(&chrome.notifications))
                || (bar && over(&chrome.bar))
                || (!app.fullscreen && lights.iter().any(|button| over(button))));
        let visible = app.controls_visible(&shown, hovering || chrome.editor.is_some());
        chrome.alpha = fade(chrome.alpha, if visible { 1.0 } else { 0.0 });
        let alpha = if allowed { chrome.alpha } else { 0.0 };
        for (view, visible) in [
            (&*chrome.title_pill as &NSView, true),
            (&*chrome.hidden, gallery),
            (&*chrome.up, gallery),
            (&*chrome.info, info),
            (&*chrome.notifications, notifications),
            (&*chrome.bar, bar),
            (&*chrome.status_pill, !app.status.is_empty()),
        ] {
            apply_alpha(view, if visible { alpha } else { 0.0 });
        }
        for button in lights {
            if !app.fullscreen {
                apply_alpha(&button, if app.borderless { 0.0 } else { chrome.alpha });
            }
        }
    }

    fn fade(current: f64, target: f64) -> f64 {
        if (current - target).abs() <= FADE_STEP {
            target
        } else if current < target {
            current + FADE_STEP
        } else {
            current - FADE_STEP
        }
    }

    fn apply_alpha(view: &NSView, alpha: f64) {
        view.setAlphaValue(alpha);
        view.setHidden(alpha <= 0.01);
    }

    pub(crate) fn sync(parent: &NSView, target: &AnyObject, chrome: &mut Chrome, app: &mut App) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let mode = app.mode();
        let has_source = app.core.doc.is_some() || app.core.frame().0.is_some();
        if chrome.mode != Some(mode) || chrome.has_source != has_source {
            chrome.mode = Some(mode);
            chrome.has_source = has_source;
            rebuild_bar(chrome, target, mtm, app);
        }
        update_buttons(chrome, app);

        chrome.status.setStringValue(&ns(&app.status));
        let status_color = if app.status_error {
            objc2_app_kit::NSColor::systemRedColor()
        } else {
            objc2_app_kit::NSColor::labelColor()
        };
        chrome.status.setTextColor(Some(&status_color));
        layout(chrome, app, parent);
        sync_panel(parent, target, chrome, app, mtm);
    }

    /// Update or present the transient native panel associated with `app.panel`.
    struct PanelContent {
        view: Retained<NSView>,
        size: NSSize,
        text: Option<Retained<NSTextView>>,
        message: Option<Retained<NSTextField>>,
        count: Option<Retained<NSTextField>>,
        status: Option<Retained<NSTextField>>,
        checks: Vec<Retained<ChromeButton>>,
    }

    impl PanelContent {
        fn new(view: Retained<NSView>, size: NSSize) -> Self {
            Self {
                view,
                size,
                text: None,
                message: None,
                count: None,
                status: None,
                checks: Vec::new(),
            }
        }
    }

    fn clear_panel_state(chrome: &mut Chrome) {
        chrome.panel = Panel::None;
        chrome.panel_text = None;
        chrome.panel_message = None;
        chrome.panel_count = None;
        chrome.panel_status = None;
        chrome.settings_checks.clear();
    }

    fn sync_panel(
        _parent: &NSView,
        target: &AnyObject,
        chrome: &mut Chrome,
        app: &mut App,
        mtm: MainThreadMarker,
    ) {
        let panel = app.panel;
        if panel == chrome.panel {
            refresh_panel(chrome, app);
            return;
        }
        if let Some(popover) = chrome.popover.take() {
            popover.close();
        }
        chrome.editor = None;
        clear_panel_state(chrome);
        if panel == Panel::None {
            return;
        }
        let Some(anchor) = (match panel {
            Panel::Notifications => Some(&*chrome.notifications as &NSView),
            Panel::Settings => Some(&*chrome.title_pill as &NSView),
            _ => None,
        }) else {
            return;
        };
        let content = match panel {
            Panel::Settings => settings_panel(target, app, mtm),
            Panel::Notifications => notifications_panel(target, app),
            _ => return,
        };
        let Some(content) = content else {
            return;
        };
        let PanelContent {
            view,
            size,
            text,
            message,
            count,
            status,
            checks,
        } = content;
        // A hidden view cannot position a popover. Keep the anchor laid out but
        // invisible when the chrome itself is hidden (crop or borderless mode).
        let chrome_allowed = !app.borderless && app.layout().chrome;
        if anchor.isHidden() {
            anchor.setHidden(false);
            anchor.setAlphaValue(if chrome_allowed { 1.0 } else { 0.0 });
        }
        let controller = objc2_app_kit::NSViewController::new(mtm);
        view.setFrame(rect(0.0, 0.0, size.width, size.height));
        controller.setView(&view);
        let popover = NSPopover::new(mtm);
        popover.setBehavior(NSPopoverBehavior::Transient);
        popover.setContentSize(size);
        popover.setContentViewController(Some(&controller));
        popover.setAnimates(true);
        popover.showRelativeToRect_ofView_preferredEdge(anchor.bounds(), anchor, NSRectEdge::MaxY);
        chrome.popover = Some(popover);
        chrome.panel = panel;
        chrome.panel_text = text;
        chrome.panel_message = message;
        chrome.panel_count = count;
        chrome.panel_status = status;
        chrome.settings_checks = checks;
    }

    fn refresh_panel(chrome: &mut Chrome, app: &App) {
        match chrome.panel {
            Panel::Notifications => {
                if let Some(text) = &chrome.panel_text {
                    text.setString(&ns(&app.notifications_text()));
                }
            }
            Panel::Settings => {
                if let Some(message) = &chrome.panel_message {
                    message.setStringValue(&ns(&app.settings_message));
                    message.setHidden(app.settings_message.is_empty());
                }
                if let Some(count) = &chrome.panel_count {
                    count.setStringValue(&ns(&format!(
                        "已选择 {} / {} 个格式",
                        app.association.checked.len(),
                        crate::platform::associations::FORMATS.len()
                    )));
                }
                if let Some(status) = &chrome.panel_status {
                    status.setStringValue(&ns(&app.association.status()));
                }
                for (button, format) in chrome
                    .settings_checks
                    .iter()
                    .zip(crate::platform::associations::FORMATS.iter())
                {
                    button.setState(if app.association.checked.contains(*format) {
                        objc2_app_kit::NSControlStateValueOn
                    } else {
                        objc2_app_kit::NSControlStateValueOff
                    });
                }
            }
            _ => {}
        }
    }

    fn text_view(
        mtm: MainThreadMarker,
        text: &str,
        size: NSSize,
    ) -> (Retained<NSView>, Retained<NSTextView>) {
        let scroll = NSScrollView::new(mtm);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        scroll.setFrame(rect(0.0, 0.0, size.width, size.height));
        let view = NSTextView::new(mtm);
        view.setEditable(false);
        view.setSelectable(true);
        view.setRichText(false);
        view.setDrawsBackground(false);
        view.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        view.setTextColor(Some(&objc2_app_kit::NSColor::labelColor()));
        view.setString(&ns(text));
        view.setFrame(rect(0.0, 0.0, size.width, size.height));
        view.setTextContainerInset(NSSize::new(8.0, 8.0));
        view.setVerticallyResizable(true);
        view.setHorizontallyResizable(false);
        scroll.setDocumentView(Some(&view));
        (scroll.into_super(), view)
    }

    fn settings_panel(
        target: &AnyObject,
        app: &App,
        mtm: MainThreadMarker,
    ) -> Option<PanelContent> {
        let rows = crate::platform::associations::FORMATS.len().div_ceil(4);
        let extra = rows.saturating_sub(4) as f64 * 28.0;
        let size = NSSize::new(620.0, 320.0 + extra);
        let root =
            NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, size.width, size.height));
        let heading = label(mtm, 15.0, &objc2_app_kit::NSColor::labelColor());
        heading.setStringValue(&ns("设置"));
        heading.setAlignment(NSTextAlignment(0));
        heading.setFrame(rect(20.0, size.height - 42.0, 200.0, 24.0));
        root.addSubview(&heading);
        let description = label(mtm, 11.0, &objc2_app_kit::NSColor::secondaryLabelColor());
        description.setStringValue(&ns(
        "通过 macOS LaunchServices 注册文件关联。勾选格式后点“应用关联”，Finder 的“打开方式”会出现 Chromink。",
    ));
        description.setAlignment(NSTextAlignment(0));
        description.setFrame(rect(20.0, size.height - 74.0, size.width - 40.0, 20.0));
        root.addSubview(&description);

        let status = label(mtm, 11.0, &objc2_app_kit::NSColor::secondaryLabelColor());
        status.setStringValue(&ns(&app.association.status()));
        status.setAlignment(NSTextAlignment(0));
        status.setFrame(rect(20.0, 218.0 + extra, size.width - 40.0, 18.0));
        root.addSubview(&status);

        let formats = crate::platform::associations::FORMATS;
        let columns = 4usize;
        let cell_w = (size.width - 40.0) / columns as f64;
        let start_y = 188.0 + extra;
        let mut checks = Vec::new();
        for (index, format) in formats.iter().enumerate() {
            let column = index % columns;
            let row = index / columns;
            let button = ChromeButton::new(mtm);
            button.setButtonType(NSButtonType::Switch);
            button.setFont(Some(&NSFont::systemFontOfSize(12.0)));
            button.setTitle(&ns(&format.to_ascii_uppercase()));
            button.setTag(super::action_tag(Action::Association(Edit::Toggle(index))));
            unsafe {
                button.setTarget(Some(target));
                button.setAction(Some(sel!(nativeAction:)));
            }
            button.setState(if app.association.checked.contains(*format) {
                objc2_app_kit::NSControlStateValueOn
            } else {
                objc2_app_kit::NSControlStateValueOff
            });
            button.sizeToFit();
            button.setFrame(rect(
                20.0 + column as f64 * cell_w,
                start_y - row as f64 * 28.0,
                cell_w - 8.0,
                24.0,
            ));
            root.addSubview(&button);
            checks.push(button);
        }
        let count = label(mtm, 11.0, &objc2_app_kit::NSColor::secondaryLabelColor());
        count.setStringValue(&ns(&format!(
            "已选择 {} / {} 个格式",
            app.association.checked.len(),
            formats.len()
        )));
        count.setAlignment(NSTextAlignment(0));
        count.setFrame(rect(20.0, 78.0, 300.0, 20.0));
        root.addSubview(&count);

        let message = label(mtm, 11.0, &objc2_app_kit::NSColor::systemRedColor());
        message.setStringValue(&ns(&app.settings_message));
        message.setAlignment(NSTextAlignment(0));
        message.setFrame(rect(20.0, 52.0, size.width - 40.0, 18.0));
        message.setHidden(app.settings_message.is_empty());
        root.addSubview(&message);

        let buttons = [
            ("应用关联", Action::Association(Edit::Apply), 96.0),
            ("全选", Action::Association(Edit::Select(true)), 66.0),
            ("清空", Action::Association(Edit::Select(false)), 66.0),
            ("移除全部", Action::Association(Edit::Remove), 88.0),
            ("默认应用", Action::SettingsDefaultApps, 88.0),
        ];
        let mut x = 20.0;
        for (title, action, width) in buttons {
            let button = ChromeButton::new(mtm);
            style_pill_button(&button, target, super::action_tag(action));
            button.setTitle(&ns(title));
            button.setFrame(rect(x, 18.0, width, 28.0));
            root.addSubview(&button);
            x += width + 8.0;
        }
        let mut content = PanelContent::new(root, size);
        content.message = Some(message);
        content.count = Some(count);
        content.status = Some(status);
        content.checks = checks;
        Some(content)
    }

    fn notifications_panel(target: &AnyObject, app: &App) -> Option<PanelContent> {
        let mtm = MainThreadMarker::new()?;
        let size = NSSize::new(380.0, 420.0);
        let root =
            NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, size.width, size.height));
        let heading = label(mtm, 15.0, &objc2_app_kit::NSColor::labelColor());
        heading.setStringValue(&ns("消息通知"));
        heading.setAlignment(NSTextAlignment(0));
        heading.setFrame(rect(20.0, size.height - 44.0, 200.0, 26.0));
        root.addSubview(&heading);
        let clear = ChromeButton::new(mtm);
        style_pill_button(&clear, target, super::action_tag(Action::NotificationClear));
        clear.setTitle(&ns("清空"));
        clear.setFrame(rect(size.width - 92.0, size.height - 42.0, 76.0, 26.0));
        root.addSubview(&clear);
        let (scroll, text) = text_view(
            mtm,
            &app.notifications_text(),
            NSSize::new(size.width - 24.0, size.height - 62.0),
        );
        scroll.setFrame(rect(12.0, 10.0, size.width - 24.0, size.height - 62.0));
        root.addSubview(&scroll);
        let mut content = PanelContent::new(root, size);
        content.text = Some(text);
        Some(content)
    }

    /// Present the native numeric/text editor anchored to a parameter button.
    pub(crate) fn open_editor(
        chrome: &mut Chrome,
        app: &App,
        target: &AnyObject,
        button: &NSButton,
    ) {
        let Some(field) = super::field_from_tag(button.tag()) else {
            return;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if let Some(editor) = chrome.editor.take() {
            editor.popover.close();
        }
        let size = NSSize::new(320.0, 132.0);
        let root =
            NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, size.width, size.height));
        let title = label(mtm, 12.0, &objc2_app_kit::NSColor::secondaryLabelColor());
        title.setStringValue(&ns(field.name()));
        title.setAlignment(NSTextAlignment(0));
        title.setFrame(rect(16.0, 100.0, size.width - 32.0, 20.0));
        root.addSubview(&title);

        let text =
            NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(16.0, 62.0, 226.0, 26.0));
        text.setStringValue(&ns(&if field == Field::ExportSuffix {
            app.core.export.suffix.clone()
        } else {
            app.field_text(field)
        }));
        text.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        unsafe {
            text.setTarget(Some(target));
            text.setAction(Some(sel!(nativeEditorApply:)));
        }
        root.addSubview(&text);

        let apply = ChromeButton::new(mtm);
        style_pill_button(&apply, target, 0);
        unsafe { apply.setAction(Some(sel!(nativeEditorApply:))) };
        apply.setTitle(&ns("应用"));
        apply.setFrame(rect(250.0, 62.0, 54.0, 26.0));
        root.addSubview(&apply);

        let error = label(mtm, 11.0, &objc2_app_kit::NSColor::systemRedColor());
        error.setStringValue(&ns(""));
        error.setAlignment(NSTextAlignment(0));
        error.setFrame(rect(16.0, 24.0, size.width - 32.0, 30.0));
        root.addSubview(&error);

        let controller = objc2_app_kit::NSViewController::new(mtm);
        controller.setView(&root);
        let popover = NSPopover::new(mtm);
        popover.setBehavior(NSPopoverBehavior::Transient);
        popover.setContentSize(size);
        popover.setContentViewController(Some(&controller));
        popover.setAnimates(true);
        popover.showRelativeToRect_ofView_preferredEdge(button.bounds(), button, NSRectEdge::MaxY);
        chrome.popover = Some(popover.clone());
        chrome.panel = Panel::None;
        chrome.editor = Some(EditorUi {
            field,
            popover,
            text,
            error,
        });
    }

    pub(crate) fn close_popover(chrome: &mut Chrome) {
        if let Some(popover) = chrome.popover.take() {
            popover.close();
        }
        chrome.panel = Panel::None;
        chrome.editor = None;
    }

    pub(crate) fn editor_apply(chrome: &mut Chrome, app: &mut App) {
        let Some(editor) = chrome.editor.as_ref() else {
            return;
        };
        let field = editor.field;
        let text = editor.text.stringValue().to_string();
        match app.commit_field_text(field, &text) {
            Ok(()) => {
                let editor = chrome.editor.take();
                if let Some(editor) = editor {
                    editor.popover.close();
                }
                if let Some(popover) = chrome.popover.take() {
                    popover.close();
                }
            }
            Err(error) => {
                editor.error.setStringValue(&ns(&error));
            }
        }
    }

    /// Close any open transient panel (Esc, mode change, window close).
    pub(crate) fn dismiss(chrome: &mut Chrome, app: &mut App) {
        close_popover(chrome);
        if app.panel != Panel::None && app.panel != Panel::About && app.panel != Panel::DeleteClose
        {
            app.panel = Panel::None;
        }
    }

    /// Show the native menu for a select-style parameter button.
    pub(crate) fn select_menu(target: &AnyObject, selected: usize, button: &NSButton) {
        let Some(field) = super::field_from_tag(button.tag()) else {
            return;
        };
        let Some(options) = field.options() else {
            return;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let menu = NSMenu::new(mtm);
        for (index, (_, label)) in options.iter().enumerate() {
            let item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &ns(label),
                    Some(sel!(nativeSelectItem:)),
                    &ns(""),
                )
            };
            item.setTag(super::field_tag(field) * 100 + index as isize);
            item.setState(if index == selected {
                objc2_app_kit::NSControlStateValueOn
            } else {
                objc2_app_kit::NSControlStateValueOff
            });
            unsafe { item.setTarget(Some(target)) };
        }
        menu.popUpMenuPositioningItem_atLocation_inView(
            None,
            objc2_foundation::NSPoint::new(0.0, button.bounds().size.height),
            Some(button),
        );
    }

    /// Native context menu for the canvas and chrome background.
    pub(crate) fn context_menu(
        target: &AnyObject,
        view: &NSView,
        at: objc2_foundation::NSPoint,
        items: &[(&str, isize)],
    ) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let menu = NSMenu::new(mtm);
        for (title, tag) in items {
            if *tag == 0 {
                menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
                continue;
            }
            let item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &ns(title),
                    Some(sel!(menuAction:)),
                    &ns(""),
                )
            };
            item.setTag(*tag);
            unsafe { item.setTarget(Some(target)) };
        }
        menu.popUpMenuPositioningItem_atLocation_inView(None, at, Some(view));
    }
}

// AppKit tags are an adapter detail. Array indices are private to this process,
// and the field range is also recognised by the native parameter button.
use crate::app::{Action, Command};
use crate::associations::Edit;
use chromink_core::params::Field;
const FIELDS: isize = 1000;
const FORMATS: isize = 500;
const SLOTS: isize = 120;
const ACTIONS: &[Action] = &[
    Action::Info,
    Action::Notifications,
    Action::GalleryHidden,
    Action::GalleryUp,
    Action::Command(Command::SaveImage),
    Action::Command(Command::SaveSvg),
    Action::Command(Command::Print),
    Action::Command(Command::PlayLive),
    Action::Command(Command::FilterSave),
    Action::Command(Command::CorrectionSave),
    Action::Association(Edit::Apply),
    Action::Association(Edit::Select(true)),
    Action::Association(Edit::Select(false)),
    Action::Association(Edit::Remove),
    Action::SettingsDefaultApps,
    Action::NotificationClear,
    Action::PanelClose,
    Action::Maximize,
    Action::Open,
    Action::SaveImageAs,
    Action::SaveSvgAs,
    Action::EditorApply,
    Action::EditorClose,
    Action::DeleteAllAndExit,
    Action::KeepAndExit,
    Action::CancelExit,
    Action::OpenSettings,
    Action::OpenAbout,
    Action::CopyInfo,
];

pub fn field_tag(field: Field) -> isize {
    FIELDS + field.index() as isize
}

pub fn field_from_tag(tag: isize) -> Option<Field> {
    Field::from_index(usize::try_from(tag.checked_sub(FIELDS)?).ok()?)
}

pub fn action_tag(action: Action) -> isize {
    match action {
        Action::Field(field) => field_tag(field),
        Action::Command(Command::SortSlot(slot)) => SLOTS + slot as isize,
        Action::Association(Edit::Toggle(index)) => FORMATS + index as isize,
        _ => ACTIONS
            .iter()
            .position(|&item| item == action)
            .map_or(0, |i| i as isize + 1),
    }
}

pub fn action_from_tag(tag: isize) -> Option<Action> {
    if tag >= FIELDS {
        return field_from_tag(tag).map(Action::Field);
    }
    if tag >= FORMATS {
        let index = (tag - FORMATS) as usize;
        return (index < crate::associations::FORMATS.len())
            .then_some(Action::Association(Edit::Toggle(index)));
    }
    if (SLOTS..SLOTS + 5).contains(&tag) {
        return Some(Action::Command(Command::SortSlot((tag - SLOTS) as usize)));
    }
    ACTIONS
        .get(usize::try_from(tag).ok()?.checked_sub(1)?)
        .copied()
}

#[cfg(test)]
mod tag_tests {
    use super::*;
    #[test]
    fn native_tags_round_trip_and_reject_invalid_actions() {
        for action in ACTIONS.iter().copied().chain([
            Action::Field(Field::Grayscale),
            Action::Association(Edit::Toggle(0)),
            Action::Command(Command::SortSlot(4)),
        ]) {
            assert_eq!(action_from_tag(action_tag(action)), Some(action));
        }
        assert_eq!(action_from_tag(0), None);
        assert_eq!(action_from_tag(isize::MIN), None);
        assert_eq!(action_from_tag(SLOTS + 5), None);
    }
}
