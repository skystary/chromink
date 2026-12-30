//! Bind the Win32 message loop to the shared controller and canvas.
use crate::{
    app::*,
    draw::{Painter, TextAlign},
    live,
};
use chromink_core::layout::Item;
use std::{
    ffi::{c_void, OsString},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_APP, WM_CHAR, WM_CLOSE, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_TIMER,
};

use crate::framework::{Event, Modifiers, Scroll, Window};
extern "C" {
    fn ink_run(startup: *mut c_void) -> bool;
}
pub fn run(mut startup: Option<PathBuf>) -> Result<(), String> {
    if unsafe { ink_run(std::ptr::from_mut(&mut startup).cast()) } {
        Ok(())
    } else {
        Err("无法创建 Windows 窗口".into())
    }
}
#[no_mangle]
extern "C" fn ink_start(h: Window, startup: &mut Option<PathBuf>) -> *mut App {
    match App::new(h, startup.take()) {
        Ok(app) => Box::into_raw(Box::new(app)),
        Err(_) => std::ptr::null_mut(),
    }
}
#[no_mangle]
unsafe extern "C" fn ink_finish(ptr: *mut App) {
    live::stop();
    let mut app = Box::from_raw(ptr);
    app.save_session();
}
#[no_mangle]
extern "C" fn ink_logo(len: &mut usize) -> *const u8 {
    let data = include_bytes!("Chromink.icns");
    // Use the same embedded PNG representation as the Mac bundle.
    let mut rest = &data[8..];
    while rest.len() >= 8 {
        let n = u32::from_be_bytes(rest[4..8].try_into().unwrap()) as usize;
        if n < 8 || n > rest.len() {
            break;
        }
        if rest[8..n].starts_with(b"\x89PNG\r\n\x1a\n") {
            *len = n - 8;
            return rest[8..].as_ptr();
        }
        rest = &rest[n..];
    }
    *len = 0;
    std::ptr::null()
}
#[no_mangle]
unsafe extern "C" fn ink_open(app: &mut App, path: *const u16, len: usize) {
    app.open_path(Path::new(&OsString::from_wide(std::slice::from_raw_parts(
        path, len,
    ))));
}
#[no_mangle]
extern "C" fn ink_paint(app: &mut App, ctx: *mut c_void) {
    crate::canvas::paint(app, &mut Painter(ctx), |app, painter, _| {
        chrome(app, painter)
    });
}
#[no_mangle]
extern "C" fn ink_event(app: &mut App, msg: u32, x: i32, y: i32, value: i32, flags: u32) {
    let modifiers = Modifiers {
        shift: flags & 1 != 0,
        control: flags & 2 != 0,
        alt: flags & 4 != 0,
        command: false,
    };
    let key = value as u32;
    let event = match msg {
        WM_MOUSEMOVE if (x, y) == (-1, -1) => Some(Event::Leave),
        WM_MOUSEMOVE => Some(Event::Move(x, y)),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Some(Event::Down {
            button: 0,
            x,
            y,
            twice: msg == WM_LBUTTONDBLCLK,
        }),
        WM_LBUTTONUP => Some(Event::Up(x, y)),
        WM_RBUTTONDOWN => Some(Event::Down {
            button: 2,
            x,
            y,
            twice: false,
        }),
        WM_MOUSEWHEEL => Some(Event::Scroll(
            x,
            y,
            Scroll {
                units: f64::from(value),
                ..Default::default()
            },
        )),
        WM_KEYDOWN | WM_KEYUP => Some(Event::Key(key, msg == WM_KEYDOWN)),
        _ => None,
    };
    if let Some(event) = event {
        return app.dispatch(event, modifiers);
    }
    match msg {
        WM_CHAR => {
            if let Some(c) = char::from_u32(key) {
                app.char_input(c)
            }
        }
        WM_TIMER => {
            app.tick();
            if app.chrome_shown != visible(app) {
                app.invalidate();
            }
        }
        WM_CLOSE => app.close_or_prompt(),
        n if n == WM_APP + 1 => app.on_ready(),
        n if n == WM_APP + 2 => {
            live::on_event();
            app.invalidate();
        }
        _ => {}
    }
}
fn visible(app: &App) -> bool {
    let layout = app.layout();
    let (x, y) = app.cursor_pos;
    // The hit list is rebuilt during painting. Hover also covers disabled
    // buttons and the empty spaces between controls.
    let hovering = (0..app.client_w).contains(&x)
        && (0..app.client_h).contains(&y)
        && (y < 38 || y >= app.client_h - layout.toolbar_height as i32);
    app.controls_visible(&layout, hovering)
}
fn button(
    app: &mut App,
    p: &mut Painter,
    rect: (i32, i32, i32, i32),
    text: &str,
    action: Action,
    enabled: bool,
) {
    let (x, y, w, h) = rect;
    let (mx, my) = app.cursor_pos;
    let hover = enabled && (x..x + w).contains(&mx) && (y..y + h).contains(&my);
    let t = &app.theme;
    p.round_rect(x, y, w, h, 7, if hover { t.hover } else { t.surface });
    p.text(
        text,
        x + 3,
        y,
        w - 6,
        h,
        13.,
        match action {
            _ if !enabled => t.muted,
            Action::Field(field) if app.field_active(field) => t.accent,
            _ => t.text,
        },
        false,
        TextAlign::Center,
        false,
        true,
    );
    if enabled {
        app.hits.push(Hit { rect, action });
    }
}
fn chrome(app: &mut App, p: &mut Painter) {
    let (w, h) = (app.client_w, app.client_h);
    let layout = app.layout();
    let theme = app.theme.clone();
    app.chrome_shown = visible(app);
    if app.chrome_shown && (app.core.entry.is_some() || app.mode() == Mode::Gallery) {
        if app.mode() == Mode::Gallery {
            button(app, p, (12, 10, 80, 30), "上一级", Action::GalleryUp, true);
            button(
                app,
                p,
                (96, 10, 82, 30),
                "隐藏项目",
                Action::GalleryHidden,
                true,
            );
        } else if app.display.is_some() {
            let notifications = layout.notifications && !app.messages.is_empty();
            let inset = if notifications { 100 } else { 48 };
            p.text(
                &app.title_info(),
                inset,
                6,
                w - 2 * inset,
                30,
                14.,
                theme.text,
                true,
                TextAlign::Center,
                false,
                true,
            );
            if notifications {
                button(
                    app,
                    p,
                    (w - 96, 6, 42, 30),
                    "消息",
                    Action::Notifications,
                    true,
                );
            }
            button(app, p, (w - 48, 6, 38, 30), "信息", Action::Info, true);
        }
        let rows = layout.sections.len() as i32;
        for (i, section) in layout.sections.iter().enumerate() {
            let count = section.items.len() as i32;
            let cell = ((w - 24) / count.max(1)).min(if layout.large_buttons { 110 } else { 96 });
            let height = if layout.large_buttons { cell - 5 } else { 32 };
            let y = h - 12 - (rows - i as i32) * (height + 5);
            for (j, item) in section.items.iter().enumerate() {
                let x = (w - cell * count) / 2 + j as i32 * cell;
                let (text, action, enabled) = match *item {
                    Item::Field(f) => (
                        if (x..x + cell).contains(&app.cursor_pos.0)
                            && (y..y + height).contains(&app.cursor_pos.1)
                        {
                            app.field_text(f)
                        } else {
                            f.short_label().to_owned()
                        },
                        Action::Field(f),
                        app.field_enabled(f),
                    ),
                    Item::Command(c) => (
                        match c {
                            Command::SortSlot(slot) => app.core.sort.folders[slot]
                                .as_deref()
                                .and_then(Path::file_name)
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_else(|| format!("选择文件夹 {}", slot + 1)),
                            _ => c.label().to_owned(),
                        },
                        Action::Command(c),
                        app.core.doc.is_some()
                            && (c != Command::PlayLive || app.core.live_video().is_some()),
                    ),
                };
                button(app, p, (x, y, cell - 4, height), &text, action, enabled);
            }
        }
    }
    if !app.status.is_empty() {
        p.text(
            &app.status,
            16,
            44,
            w - 32,
            26,
            14.,
            theme.accent,
            true,
            TextAlign::Center,
            false,
            true,
        );
    }
    if let Some(editor) = &app.editor {
        let text = format!("{}   {}", editor.field.short_label(), editor.text);
        let x = (w - 320) / 2;
        let y = h - layout.toolbar_height as i32 - 68;
        p.round_rect(x, y, 320, 42, 9, theme.surface);
        p.text(
            &text,
            x + 10,
            y,
            210,
            42,
            14.,
            theme.text,
            false,
            TextAlign::Left,
            false,
            true,
        );
        button(
            app,
            p,
            (x + 222, y + 5, 54, 32),
            "确定",
            Action::EditorApply,
            true,
        );
        button(
            app,
            p,
            (x + 280, y + 5, 34, 32),
            "×",
            Action::EditorClose,
            true,
        );
    }
    if app.panel != Panel::None {
        app.hits.clear();
    }
    let (title, items): (&str, &[(&str, Action)]) = match app.panel {
        Panel::Menu => (
            "",
            &[("设置", Action::OpenSettings), ("关于", Action::OpenAbout)],
        ),
        Panel::About => ("Chromink · 描彩", &[("关闭", Action::PanelClose)]),
        Panel::Settings => (
            "文件关联",
            &[
                ("打开 Windows 默认应用", Action::SettingsDefaultApps),
                ("关闭", Action::PanelClose),
            ],
        ),
        Panel::DeleteClose => (
            "有已标记的图片",
            &[
                ("永久删除并退出", Action::DeleteAllAndExit),
                ("保留并退出", Action::KeepAndExit),
                ("返回", Action::CancelExit),
            ],
        ),
        _ => return,
    };
    let height = items.len() as i32 * 38 + if title.is_empty() { 14 } else { 52 };
    let (x, y) = if app.panel == Panel::Menu {
        (app.menu_pos.0.min(w - 236), app.menu_pos.1.min(h - height))
    } else {
        ((w - 236) / 2, (h - height) / 2)
    };
    app.panel_rect = Some((x, y, 236, height));
    p.round_rect(x, y, 236, height, 10, theme.surface);
    let mut top = y + 7;
    if !title.is_empty() {
        let label = if app.panel == Panel::About {
            format!("{title} {VERSION}")
        } else {
            title.to_string()
        };
        p.text(
            &label,
            x,
            top,
            236,
            34,
            15.,
            theme.text,
            true,
            TextAlign::Center,
            false,
            true,
        );
        top += 38;
    }
    for &(text, action) in items {
        button(app, p, (x + 7, top, 222, 34), text, action, true);
        top += 38;
    }
}
