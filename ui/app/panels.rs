//! Settings, about, shortcuts and the image information panel.
use super::*;

impl App {
    pub fn open_settings(&mut self) {
        self.last_pointer_move = std::time::Instant::now();
        self.panel = Panel::Settings;
        self.settings_message.clear();
        #[cfg(target_os = "macos")]
        self.association.refresh();
        self.invalidate();
    }

    pub fn open_about(&mut self) {
        self.last_pointer_move = std::time::Instant::now();
        self.panel = Panel::About;
        self.invalidate();
    }

    pub fn open_shortcuts(&mut self) {
        self.last_pointer_move = std::time::Instant::now();
        platform::live::stop();
        self.panel = if self.panel == Panel::Shortcuts {
            Panel::None
        } else {
            Panel::Shortcuts
        };
        self.shortcut_scroll = 0.0;
        self.invalidate();
    }

    pub fn close_panel(&mut self) {
        if self.panel == Panel::Info {
            self.core.clear_info();
        }
        self.panel = Panel::None;
        self.invalidate();
    }

    pub fn toggle_info(&mut self) {
        self.last_pointer_move = std::time::Instant::now();
        if self.panel == Panel::Info {
            self.close_panel();
            return;
        }
        if self.core.entry.is_some() && self.mode() != Mode::Gallery {
            platform::live::stop();
            self.core.load_info();
            self.info_scroll = 0.0;
            self.panel = Panel::Info;
            self.invalidate();
        }
    }

    pub fn open_default_apps(&mut self) {
        match crate::platform::associations::open_default_apps() {
            Ok(()) => self.settings_message = "已打开系统默认应用设置".into(),
            Err(error) => {
                self.settings_message = error.clone();
                self.status(error, true);
            }
        }
        self.invalidate();
    }

    pub fn notifications_text(&self) -> String {
        if self.messages.is_empty() {
            return "暂无消息".to_string();
        }
        let mut text = String::new();
        for message in self.messages.iter().rev().take(20) {
            text.push_str(&message.time);
            if message.error {
                text.push_str(" · 错误");
            }
            text.push('\n');
            text.push_str(&message.text);
            text.push_str("\n\n");
        }
        text
    }

    pub fn info_lines(&self) -> Vec<(String, u8)> {
        let mut lines = Vec::new();
        let Some(entry) = self.core.entry.as_ref() else {
            return lines;
        };
        let mut summary = Vec::new();
        if entry.width > 0 && entry.height > 0 && !entry.preview_only() {
            summary.push(format!("{} × {} 像素", entry.width, entry.height));
        }
        let bytes = self
            .core
            .info
            .as_ref()
            .map_or(entry.bytes, |(_, info)| info.bytes);
        if bytes > 0 {
            summary.push(chromink_core::controller::format_bytes(bytes));
        }
        if !summary.is_empty() {
            lines.push((summary.join(" · "), 0));
        }
        if let Some((page, image)) = entry.page() {
            lines.push((format!("第 {} 页 · 图片 {}", page + 1, image + 1), 0));
        } else if let Some(frame) = entry.frame() {
            lines.push((format!("第 {} 页 / 帧", frame + 1), 0));
        }
        if entry.in_archive() {
            let archive = codec::host_file(&entry.path);
            let name = archive.file_name().unwrap_or_default().to_string_lossy();
            if !name.is_empty() {
                lines.push((format!("压缩包：{name}"), 0));
            }
        }
        if let Some((_, info)) = &self.core.info {
            for field in info.details.iter().chain(&info.exif) {
                lines.push((format!("{}：{}", field.label, field.value), 0));
            }
            for section in &info.sections {
                lines.push((section.label.clone(), 1));
                for paragraph in section.text.lines() {
                    if !paragraph.trim().is_empty() {
                        lines.push((paragraph.to_owned(), 0));
                    }
                }
            }
        }
        lines
    }

    pub fn info_plain_text(&self) -> String {
        let Some(entry) = self.core.entry.as_ref() else {
            return String::new();
        };
        let mut text = String::new();
        text.push_str(&entry.name());
        text.push('\n');
        for (line, style) in self.info_lines() {
            if style == 1 {
                text.push('\n');
            }
            text.push_str(&line);
            text.push('\n');
        }
        text
    }

    pub fn copy_info(&mut self) {
        let text = self.info_plain_text();
        if text.is_empty() {
            return;
        }
        platform::copy_text(&text);
        self.status("图片信息已复制", false);
        self.invalidate();
    }
}
