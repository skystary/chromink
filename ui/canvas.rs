//! The image canvas: image, gallery, crop selection and correction overlay,
//! drawn through the platform `Painter`. Buttons, toolbars and panels are
//! native controls owned by the platform layer.
use crate::app::*;
use crate::platform;
use crate::platform::draw::{self, Painter, TextAlign};
use chromink_core::library;

/// The adapter places an HDR layer or paints the native controls between the
/// shared image and the floating panels.
pub fn paint(
    app: &mut App,
    p: &mut Painter,
    native: impl FnOnce(&mut App, &mut Painter, Option<(f64, f64, f64, f64)>),
) {
    (app.client_w, app.client_h) = platform::view_size(app.window);
    app.clamp_pan();
    app.hits.clear();
    app.panel_rect = None;
    let theme = app.theme.clone();
    p.fill(0, 0, app.client_w, app.client_h, theme.bg);

    let overlay = app.layout().overlay;
    let hdr = match overlay {
        Overlay::Gallery => {
            draw_gallery(app, p);
            None
        }
        _ => draw_viewer(app, p, overlay),
    };
    let floating = matches!(app.panel, Panel::Info | Panel::Shortcuts)
        || (platform::NOTIFICATIONS_ON_CANVAS && app.panel == Panel::Notifications);
    native(app, p, hdr.filter(|_| !floating));
    match overlay {
        Overlay::CropBox => draw_crop_hint(app, p),
        Overlay::Quad if !app.borderless => draw_correction_hint(app, p),
        _ => {}
    }
    if floating {
        draw_panel(app, p);
    }
}

const SHORTCUTS: &[(&str, &str)] = &[
    ("滚轮", "同文件夹上一张 / 下一张"),
    ("⌘ + 滚轮", "以指针位置为中心缩放"),
    ("左键拖动", "移动窗口，编辑模式拖动平移"),
    ("空格 + 拖动", "平移图片"),
    ("双击 / S", "铺满窗口与物理 1:1 切换"),
    ("← → / PgUp PgDn", "翻页"),
    ("⌘O", "打开图片或文件夹"),
    ("F / E", "全屏 · 看图无边框"),
    ("T", "窗口置顶"),
    ("A / D", "向左 / 向右旋转 90°"),
    ("B", "打开或关闭图库"),
    ("Tab", "进入 / 退出编辑模式"),
    ("Q", "滤镜模式"),
    ("R", "透视校正模式"),
    ("V", "快速分类模式"),
    ("Y", "裁剪模式，再按 Y 应用裁剪"),
    ("Shift / ⌥（裁剪）", "正方形 · 10px 整数吸附"),
    ("X / Del / ⌥X", "标记删除 / 永久删除当前 / 删除全部标记"),
    ("⌘Z / ⇧⌘Z", "撤销 / 重做编辑"),
    ("I / ?", "图片信息 / 快捷键"),
    ("Esc", "退出当前模式、面板或取消裁剪"),
    ("⌘S / ⇧⌘S / ⌘P", "保存 / 另存为 / 打印"),
];

fn draw_panel(app: &mut App, p: &mut Painter) {
    let theme = app.theme.clone();
    let shortcuts = app.panel == Panel::Shortcuts;
    let notifications = app.panel == Panel::Notifications;
    let w = (app.client_w - 32).min(if shortcuts { 540 } else { 440 });
    let y = 44;
    let x = if shortcuts {
        (app.client_w - w) / 2
    } else {
        app.client_w - w - 16
    };
    let max_h = app.client_h - y - app.layout().toolbar_height as i32 - 58;
    if w < 180 || max_h < 96 {
        return;
    }
    let body_w = w - 36;
    let font = app.font_scale(13.0);
    let lines = if shortcuts {
        SHORTCUTS
            .iter()
            .map(|(_, label)| (label.to_string(), 0))
            .collect()
    } else if notifications {
        app.notifications_text()
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| (line.to_string(), 0))
            .collect()
    } else {
        let mut lines = app.info_lines();
        if let Some(entry) = &app.core.entry {
            lines.insert(0, (entry.name(), 1));
        }
        lines
    };
    let inset = if shortcuts {
        platform::SHORTCUT_WIDTH
    } else {
        0
    };
    let mut content_h = 0;
    let mut rows = Vec::with_capacity(lines.len());
    for (text, style) in lines {
        let heading = style == 1;
        if heading && content_h > 0 {
            content_h += 8;
        }
        let line_h = p
            .wrapped_height(&text, body_w - inset, font, heading)
            .max(16);
        rows.push((text, heading, content_h, line_h));
        content_h += line_h + 6;
    }
    let h = (content_h + 72).min(max_h);
    let body_h = h - 72;
    let body_y = y + 56;
    app.panel_rect = Some((x, y, w, h));
    app.hits.clear();
    p.round_rect(x, y, w, h, 14, theme.panel_bg());
    p.stroke_round(x, y, w, h, 14, theme.line, 1.0);
    p.text(
        match app.panel {
            Panel::Shortcuts => "快捷键",
            Panel::Notifications => "消息通知",
            _ => "图片信息",
        },
        x + 18,
        y,
        w - 134,
        44,
        app.font_scale(15.0),
        theme.text,
        true,
        TextAlign::Left,
        false,
        true,
    );
    let primary = if notifications {
        ("清空", Action::NotificationClear)
    } else {
        ("复制", Action::CopyInfo)
    };
    for (label, action, left, width) in [
        (primary.0, primary.1, x + w - 104, 54),
        ("×", Action::PanelClose, x + w - 42, 30),
    ] {
        if (shortcuts || app.core.loading_info()) && action == Action::CopyInfo {
            continue;
        }
        let top = y + 8;
        let (cx, cy) = app.cursor_pos;
        let hover = cx >= left && cx < left + width && cy >= top && cy < top + 28;
        p.round_rect(
            left,
            top,
            width,
            28,
            8,
            if hover { theme.line } else { theme.hover },
        );
        p.text(
            label,
            left,
            top,
            width,
            28,
            if action == Action::PanelClose {
                18.0
            } else {
                13.0
            },
            theme.text,
            false,
            TextAlign::Center,
            false,
            false,
        );
        app.hits.push(Hit {
            rect: (left, top, width, 28),
            action,
        });
    }
    p.line(x + 16, y + 44, x + w - 16, y + 44, theme.line, 1.0);
    let max_scroll = (content_h - body_h).max(0);
    let offset = if shortcuts {
        &mut app.shortcut_scroll
    } else {
        &mut app.info_scroll
    };
    *offset = offset.clamp(0.0, max_scroll as f64);
    let scroll = offset.round() as i32;
    p.clip(x + 18, body_y, body_w, body_h);
    for (i, (text, heading, offset, line_h)) in rows.into_iter().enumerate() {
        if offset + line_h > scroll && offset < scroll + body_h {
            if shortcuts {
                p.text(
                    &platform::shortcut(SHORTCUTS[i].0),
                    x + 18,
                    body_y + offset - scroll,
                    inset - 8,
                    line_h,
                    font,
                    theme.accent,
                    true,
                    TextAlign::Left,
                    false,
                    true,
                );
            }
            p.text(
                &text,
                x + 18 + inset,
                body_y + offset - scroll,
                body_w - inset,
                line_h,
                font,
                theme.text,
                heading,
                TextAlign::Left,
                true,
                false,
            );
        }
    }
    p.reset_clip();
    if max_scroll > 0 {
        let thumb = (body_h as f64 * body_h as f64 / content_h as f64)
            .round()
            .max(18.0) as i32;
        let pos = (scroll as f64 / max_scroll as f64 * (body_h - thumb) as f64).round() as i32;
        p.round_rect(x + w - 9, body_y + pos, 3, thumb, 1, theme.muted);
    }
}

/// Draws the picture; returns where its HDR rendition may show: plain
/// view only, not while marked (the red frame stays visible) or while a
/// Live Photo plays.
fn draw_viewer(app: &mut App, p: &mut Painter, overlay: Overlay) -> Option<(f64, f64, f64, f64)> {
    if app.display.is_none() && app.core.entry.is_none() {
        draw_empty(app, p);
        return None;
    }
    let rect = app.image_rect()?;
    let mut hdr = (overlay == Overlay::None && platform::live::playing().is_none())
        .then_some((rect.x, rect.y, rect.w, rect.h));
    let clip = (0, 0, app.client_w, app.client_h);
    let theme = app.theme.clone();
    if overlay == Overlay::Split {
        if let Some(vector) = app.display.as_ref() {
            let original = app.original.as_ref().unwrap_or(vector);
            let split = (app.client_w as f64 * app.split).round() as i32;
            if split > 0 {
                p.clip(0, 0, split, app.client_h);
                p.image_visible(
                    original,
                    (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32),
                    clip,
                );
                p.reset_clip();
            }
            if split < app.client_w {
                p.clip(split, 0, app.client_w - split, app.client_h);
                p.image_visible(
                    vector,
                    (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32),
                    clip,
                );
                p.reset_clip();
            }
            p.line(split, 0, split, app.client_h, theme.accent, 2.0);
            let handle = app.scale(16);
            p.round_rect(
                split - handle / 2,
                app.client_h / 2 - app.scale(24),
                handle,
                app.scale(48),
                app.scale(5),
                theme.accent,
            );
        }
    } else if let Some(image) = app.display.as_ref() {
        p.image_visible(
            image,
            (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32),
            clip,
        );
    }

    if let Some(path) = app.core.entry.as_ref().map(|entry| entry.path.clone()) {
        if app.core.marks.contains(&path) {
            let left = rect.x.max(0.0) as i32;
            let top = rect.y.max(0.0) as i32;
            let right = (rect.x + rect.w).min(app.client_w as f64) as i32;
            let bottom = (rect.y + rect.h).min(app.client_h as f64) as i32;
            hdr = None;
            if right > left && bottom > top {
                p.stroke_round(
                    left,
                    top,
                    right - left,
                    bottom - top,
                    0,
                    draw::rgb(220, 52, 69),
                    10.0,
                );
            }
        }
    }

    match overlay {
        Overlay::CropBox => draw_crop(app, p, &rect),
        Overlay::Quad if !app.perspective() => draw_correction(app, p, &rect),
        _ => {}
    }
    hdr
}

fn draw_empty(app: &mut App, p: &mut Painter) {
    let theme = app.theme.clone();
    let center_x = app.client_w / 2;
    let center_y = app.client_h / 2;
    let size = app.scale(108);
    p.app_icon(center_x - size / 2, center_y - size / 2, size);
    p.text(
        "每一张，都清晰。",
        0,
        center_y + app.scale(70),
        app.client_w,
        app.scale(32),
        app.font_scale(18.0),
        theme.text,
        true,
        TextAlign::Center,
        false,
        false,
    );
    p.text(
        "打开一张图片，滚轮浏览同文件夹中的图片。B 打开图库，Tab 进入编辑，I 查看图片信息。",
        0,
        center_y + app.scale(108),
        app.client_w,
        app.scale(28),
        app.font_scale(13.0),
        theme.muted,
        false,
        TextAlign::Center,
        false,
        false,
    );
    p.text(
        "支持 PNG、JPEG、WebP、GIF、TIFF、JPEG 2000、JBIG2、PDF 等格式 · ⌘O 打开",
        0,
        center_y + app.scale(142),
        app.client_w,
        app.scale(24),
        app.font_scale(12.0),
        theme.muted,
        false,
        TextAlign::Center,
        false,
        false,
    );
}

fn draw_crop(app: &mut App, p: &mut Painter, rect: &RectD) {
    let theme = app.theme.clone();
    let shade = draw::argb(150, 0, 0, 0);
    let image_left = rect.x.max(0.0) as i32;
    let image_top = rect.y.max(0.0) as i32;
    let image_right = (rect.x + rect.w).min(app.client_w as f64) as i32;
    let image_bottom = (rect.y + rect.h).min(app.client_h as f64) as i32;
    if let Some(selection) = app.crop_rect() {
        let x = (rect.x + selection.x / app.display_size().0 * rect.w).round() as i32;
        let y = (rect.y + selection.y / app.display_size().1 * rect.h).round() as i32;
        let w = (selection.w / app.display_size().0 * rect.w).round() as i32;
        let h = (selection.h / app.display_size().1 * rect.h).round() as i32;
        p.fill(
            image_left,
            image_top,
            image_right - image_left,
            (y - image_top).max(0),
            shade,
        );
        p.fill(
            image_left,
            (y + h).min(image_bottom),
            image_right - image_left,
            (image_bottom - y - h).max(0),
            shade,
        );
        p.fill(image_left, y, (x - image_left).max(0), h.max(0), shade);
        p.fill(
            (x + w).min(image_right),
            y,
            (image_right - x - w).max(0),
            h.max(0),
            shade,
        );
        p.stroke_round(x, y, w, h, 0, theme.accent, 2.0);
        let handle = app.scale(10);
        for (hx, hy) in [
            (x, y),
            (x + w / 2, y),
            (x + w, y),
            (x + w, y + h / 2),
            (x + w, y + h),
            (x + w / 2, y + h),
            (x, y + h),
            (x, y + h / 2),
        ] {
            p.round_rect(
                hx - handle / 2,
                hy - handle / 2,
                handle,
                handle,
                3,
                theme.accent,
            );
            p.stroke_round(
                hx - handle / 2,
                hy - handle / 2,
                handle,
                handle,
                3,
                theme.surface,
                1.0,
            );
        }
    } else {
        p.fill(
            image_left,
            image_top,
            image_right - image_left,
            image_bottom - image_top,
            draw::argb(70, 0, 0, 0),
        );
    }
}

fn draw_crop_hint(app: &mut App, p: &mut Painter) {
    let theme = app.theme.clone();
    let text = if let Some(rect) = app.crop_rect() {
        let (full_w, full_h) = app
            .core
            .doc
            .as_ref()
            .map_or((1.0, 1.0), |doc| doc.dimensions());
        let (preview_w, preview_h) = app.display_size();
        let scale_x = full_w / preview_w.max(1.0);
        let scale_y = full_h / preview_h.max(1.0);
        format!(
            "{} × {} px · 拖动调整 · Y 应用 · Esc 取消",
            (rect.w * scale_x).round() as u32,
            (rect.h * scale_y).round() as u32
        )
    } else {
        "拖动鼠标框选，再按 Y 裁剪 · Shift 正方形 · Alt 10px 吸附 · Esc 取消".to_string()
    };
    let width =
        (p.text_width(&text, app.font_scale(12.0), false) + app.scale(24)).min(app.client_w - 20);
    let x = (app.client_w - width) / 2;
    let y = app.scale(14);
    p.round_rect(x, y, width, app.scale(30), app.scale(15), theme.surface);
    p.text(
        &text,
        x + app.scale(10),
        y,
        width - app.scale(20),
        app.scale(30),
        app.font_scale(12.0),
        theme.text,
        false,
        TextAlign::Center,
        false,
        true,
    );
}

fn draw_correction(app: &mut App, p: &mut Painter, rect: &RectD) {
    let theme = app.theme.clone();
    let (source_w, source_h) = app.source_size();
    let screen = |corner: &[f64; 2]| -> (i32, i32) {
        (
            (rect.x + corner[0] / source_w * rect.w).round() as i32,
            (rect.y + corner[1] / source_h * rect.h).round() as i32,
        )
    };
    let Some(corners) = app.core.correction().map(|draft| draft.corners) else {
        return;
    };
    let points: Vec<(i32, i32)> = corners.iter().map(screen).collect();
    for pair in [(0, 1), (1, 2), (2, 3), (3, 0)] {
        p.line(
            points[pair.0].0,
            points[pair.0].1,
            points[pair.1].0,
            points[pair.1].1,
            theme.accent,
            2.0,
        );
    }
    for point in points {
        p.ellipse(
            point.0 - app.scale(8),
            point.1 - app.scale(8),
            app.scale(16),
            app.scale(16),
            draw::rgb(225, 29, 72),
            true,
        );
        p.ellipse(
            point.0 - app.scale(8),
            point.1 - app.scale(8),
            app.scale(16),
            app.scale(16),
            draw::rgb(255, 255, 255),
            false,
        );
    }
}

fn draw_correction_hint(app: &mut App, p: &mut Painter) {
    let theme = app.theme.clone();
    let text = if app.perspective() {
        "透视校正预览 · 关闭“透视校正”后拖动四角 · Z 撤销 · Esc 退出"
    } else {
        "拖动四角调整；再次开启透视校正查看结果 · Z 撤销 · Esc 退出"
    };
    let width =
        (p.text_width(text, app.font_scale(12.0), false) + app.scale(24)).min(app.client_w - 20);
    let x = (app.client_w - width) / 2;
    let y = app.scale(50);
    p.round_rect(x, y, width, app.scale(30), app.scale(15), theme.surface);
    p.text(
        text,
        x + app.scale(10),
        y,
        width - app.scale(20),
        app.scale(30),
        app.font_scale(12.0),
        theme.text,
        false,
        TextAlign::Center,
        false,
        true,
    );
}

fn draw_gallery(app: &mut App, p: &mut Painter) {
    let theme = app.theme.clone();
    let top = app.scale(68);
    let cell_w = app.scale(176);
    let cell_h = app.scale(156);
    let gap = app.scale(10);
    let columns = ((app.client_w - app.scale(20) + gap) / (cell_w + gap)).max(2) as usize;
    let Some(listing) = app.core.gallery.listing.as_ref() else {
        return;
    };
    let folders: Vec<library::GalleryItem> = listing.folders.clone();
    let images: Vec<library::GalleryItem> = listing.images.clone();
    let total = folders.len() + images.len();
    let rows = total.div_ceil(columns);
    let content_h = rows as i32 * (cell_h + gap);
    let max_scroll = (content_h - (app.client_h - top - app.scale(20))).max(0) as f64;
    if app.gallery.scroll > max_scroll {
        app.gallery.scroll = max_scroll;
    }
    let scroll = app.gallery.scroll.round() as i32;
    let left = (app.client_w - (columns as i32 * cell_w + (columns as i32 - 1) * gap)) / 2;

    for (index, folder) in folders.iter().enumerate() {
        let column = index % columns;
        let row = index / columns;
        let x = left + column as i32 * (cell_w + gap);
        let y = top + row as i32 * (cell_h + gap) - scroll;
        if y + cell_h < top || y > app.client_h {
            continue;
        }
        let rect = (x, y, cell_w, cell_h);
        let hover = hovered(app, rect);
        p.round_rect(
            x,
            y,
            cell_w,
            cell_h,
            app.scale(12),
            if hover { theme.hover } else { theme.surface },
        );
        p.stroke_round(x, y, cell_w, cell_h, app.scale(12), theme.line, 1.0);
        draw_folder_icon(
            p,
            app,
            x + cell_w / 2 - app.scale(24),
            y + app.scale(30),
            app.scale(48),
        );
        p.text(
            &folder.name,
            x + app.scale(8),
            y + cell_h - app.scale(38),
            cell_w - app.scale(16),
            app.scale(30),
            app.font_scale(12.0),
            theme.text,
            false,
            TextAlign::Center,
            false,
            true,
        );
        app.hits.push(Hit {
            rect,
            action: Action::GalleryFolder(index),
        });
    }
    for (index, image) in images.iter().enumerate() {
        let absolute = folders.len() + index;
        let column = absolute % columns;
        let row = absolute / columns;
        let x = left + column as i32 * (cell_w + gap);
        let y = top + row as i32 * (cell_h + gap) - scroll;
        if y + cell_h < top || y > app.client_h {
            continue;
        }
        let rect = (x, y, cell_w, cell_h);
        let current = app
            .core
            .entry
            .as_ref()
            .is_some_and(|entry| entry.path == image.path);
        let hover = hovered(app, rect);
        p.round_rect(
            x,
            y,
            cell_w,
            cell_h,
            app.scale(12),
            if hover { theme.hover } else { theme.surface },
        );
        p.stroke_round(
            x,
            y,
            cell_w,
            cell_h,
            app.scale(12),
            if current { theme.accent } else { theme.line },
            if current { 2.0 } else { 1.0 },
        );
        let art = (
            x + app.scale(8),
            y + app.scale(8),
            cell_w - app.scale(16),
            cell_h - app.scale(46),
        );
        p.round_rect(art.0, art.1, art.2, art.3, app.scale(8), theme.panel_bg());
        if let Some(thumb) = app.gallery.thumbs.get(&image.path) {
            let scale = (art.2 as f64 / thumb.width as f64).min(art.3 as f64 / thumb.height as f64);
            let w = (thumb.width as f64 * scale).round() as i32;
            let h = (thumb.height as f64 * scale).round() as i32;
            p.image(
                thumb,
                art.0 + (art.2 - w) / 2,
                art.1 + (art.3 - h) / 2,
                w,
                h,
            );
        } else {
            p.text(
                "…",
                art.0,
                art.1,
                art.2,
                art.3,
                app.font_scale(20.0),
                theme.muted,
                false,
                TextAlign::Center,
                false,
                false,
            );
        }
        p.text(
            &image.name,
            x + app.scale(8),
            y + cell_h - app.scale(36),
            cell_w - app.scale(16),
            app.scale(28),
            app.font_scale(11.0),
            theme.text,
            false,
            TextAlign::Center,
            false,
            true,
        );
        app.hits.push(Hit {
            rect,
            action: Action::GalleryImage(index),
        });
    }
    if total == 0 {
        p.text(
            "此文件夹中没有图片",
            0,
            app.client_h / 2,
            app.client_w,
            app.scale(30),
            app.font_scale(14.0),
            theme.muted,
            false,
            TextAlign::Center,
            false,
            false,
        );
    }
    // Floating scrollbar.
    if max_scroll > 0.0 {
        let track_h = app.client_h - top - app.scale(20);
        let thumb_h = (track_h as f64 * track_h as f64 / content_h as f64).max(40.0) as i32;
        let position = (app.gallery.scroll / max_scroll * (track_h - thumb_h) as f64) as i32;
        p.round_rect(
            app.client_w - app.scale(8),
            top + position,
            app.scale(3),
            thumb_h,
            app.scale(2),
            theme.muted,
        );
    }
}

fn draw_folder_icon(p: &mut Painter, app: &mut App, x: i32, y: i32, size: i32) {
    let theme = app.theme.clone();
    let h = size * 2 / 3;
    p.round_rect(x, y + size / 6, size, h, app.scale(6), theme.folder);
    p.round_rect(
        x + size / 12,
        y + size / 10,
        size / 2,
        size / 4,
        app.scale(4),
        theme.folder,
    );
    p.fill(
        x + size / 8,
        y + size / 3,
        size * 3 / 4,
        h / 2,
        draw::argb(40, 255, 255, 255),
    );
}

fn hovered(app: &App, rect: (i32, i32, i32, i32)) -> bool {
    let (x, y) = app.cursor_pos;
    x >= rect.0 && y >= rect.1 && x < rect.0 + rect.2 && y < rect.1 + rect.3
}
