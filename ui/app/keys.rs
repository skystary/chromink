//! Keyboard shortcuts and toolbar action dispatch.
use super::*;

impl App {
    pub fn handle_action(&mut self, action: Action) {
        match action {
            Action::Maximize => platform::maximize(self.window),
            Action::Open => {
                if let Some(path) = platform::pick_image() {
                    self.open_path(&path);
                }
            }
            Action::Info => self.toggle_info(),
            Action::Notifications => {
                self.info_scroll = 0.0;
                self.last_pointer_move = std::time::Instant::now();
                self.panel = if self.panel == Panel::Notifications {
                    Panel::None
                } else {
                    Panel::Notifications
                };
                self.invalidate();
            }
            Action::GalleryHidden => self.run(|core| core.gallery_toggle_hidden()),
            Action::GalleryUp => self.run(|core| core.gallery_up()),
            Action::Field(field) => self.click_field(field),
            Action::Command(command) => self.command(command),
            Action::SaveImageAs => self.run(|core| core.save_image(true)),
            Action::SaveSvgAs => self.run(|core| core.save_svg(true)),
            Action::GalleryFolder(index) => {
                self.gallery.scroll = 0.0;
                self.run(|core| core.gallery_open_folder(index));
            }
            Action::GalleryImage(index) => {
                self.run(|core| core.gallery_open_image(index));
            }
            Action::EditorApply => self.apply_editor(),
            Action::EditorClose => {
                self.editor = None;
                self.invalidate();
            }
            Action::PanelClose => self.close_panel(),
            #[cfg(target_os = "macos")]
            Action::Association(edit) => {
                match self.association.edit(edit) {
                    Ok(None) => {}
                    Ok(Some(message)) => {
                        self.settings_message = message.to_owned();
                        self.status(message, false);
                    }
                    Err(error) => {
                        self.settings_message = error.clone();
                        self.status(error, true);
                    }
                }
                self.invalidate();
            }
            Action::SettingsDefaultApps => self.open_default_apps(),
            Action::DeleteAllAndExit => {
                self.core.finish_quit(true);
                platform::terminate();
            }
            Action::KeepAndExit => {
                self.core.finish_quit(false);
                platform::terminate();
            }
            Action::CancelExit => {
                self.panel = Panel::None;
                self.invalidate();
            }
            Action::OpenSettings => self.open_settings(),
            Action::OpenAbout => self.open_about(),
            Action::NotificationClear => {
                self.messages.clear();
                self.close_panel();
            }
            Action::CopyInfo => self.copy_info(),
            Action::ScrollPanel(delta) => {
                let change = delta as f64;
                match self.panel {
                    Panel::Info | Panel::Notifications => {
                        self.info_scroll = (self.info_scroll + change).max(0.0)
                    }
                    Panel::Shortcuts => {
                        self.shortcut_scroll = (self.shortcut_scroll + change).max(0.0)
                    }
                    _ => {}
                }
                self.invalidate();
            }
        }
    }

    pub fn save_current(&mut self, as_new: bool) {
        if self.mode().has(chromink_core::tools::Tool::Trace) {
            self.run(|core| core.save_svg(as_new));
        } else {
            self.run(|core| core.save_image(as_new));
        }
    }

    /// A toolbar command from core's layout.
    pub fn command(&mut self, command: Command) {
        self.run(|core| match command {
            Command::SaveImage | Command::FilterSave => core.save_image(false),
            Command::Print => core.print(),
            Command::SaveSvg => core.save_svg(false),
            Command::CorrectionSave => core.save_correction(),
            Command::SortSlot(slot) => core.sort_into(slot),
            Command::PlayLive => core.play_live(),
        });
    }

    /// A mode shortcut: enter the mode or leave it.
    pub fn toggle(&mut self, mode: Mode) {
        self.run(|core| core.toggle(mode));
    }

    pub fn crop_key(&mut self) {
        self.run(|core| core.crop_key());
    }

    pub fn key_down(&mut self, key: u32, ctrl: bool, alt: bool, shift: bool) -> bool {
        self.hover = None;
        self.last_pointer_move = std::time::Instant::now();
        if self.editor.is_some() {
            match key {
                0x0D => self.apply_editor(),
                0x1B => {
                    self.editor = None;
                    self.invalidate();
                }
                0x08 => {
                    if let Some(editor) = &mut self.editor {
                        if editor.replace {
                            editor.text.clear();
                            editor.replace = false;
                        } else {
                            editor.text.pop();
                        }
                        editor.error = None;
                    }
                    self.invalidate();
                }
                _ => {}
            }
            return true;
        }
        if key == 0xBF {
            self.open_shortcuts();
            return true;
        }
        if key == 0x08 && self.layout().overlay == Overlay::Gallery {
            self.run(|core| core.gallery_up());
            return true;
        }
        let key_char = char::from_u32(key).map(|c| c.to_ascii_lowercase());
        match key {
            0x1B => {
                if self.panel != Panel::None {
                    self.close_panel();
                } else if self.core.escape() {
                    self.sync();
                } else if self.borderless {
                    self.toggle_borderless();
                } else if self.fullscreen {
                    self.toggle_fullscreen();
                } else {
                    self.run(|core| core.reset_operations());
                }
                self.invalidate();
                return true;
            }
            0x09 => {
                if let Some(mode) = Mode::for_shortcut('\t') {
                    self.toggle(mode);
                }
                return true;
            }
            0x20 => {
                self.space = true;
                return true;
            }
            0x25 => {
                self.next_image(-1);
                return true;
            }
            0x27 => {
                self.next_image(1);
                return true;
            }
            0x21 => {
                self.next_image(-1);
                return true;
            }
            0x22 => {
                self.next_image(1);
                return true;
            }
            0x24 => {
                self.run(|core| core.first_image());
                return true;
            }
            0x23 => {
                self.run(|core| core.last_image());
                return true;
            }
            0x2E => {
                self.run(|core| core.delete_current());
                return true;
            }
            _ => {}
        }
        if ctrl {
            match key_char {
                Some('s') => {
                    self.save_current(shift);
                    return true;
                }
                Some('p') => {
                    self.print();
                    return true;
                }
                Some('o') => {
                    self.handle_action(Action::Open);
                    return true;
                }
                Some('z') if shift => {
                    self.run(|core| core.redo());
                    return true;
                }
                Some('z') => {
                    self.undo();
                    return true;
                }
                Some('y') => {
                    self.run(|core| core.redo());
                    return true;
                }
                _ => {}
            }
            return false;
        }
        if alt && key_char == Some('x') {
            if self.core.marks.is_empty() {
                self.status("没有标记的文件", true);
            } else {
                self.run(|core| core.delete_marked());
            }
            return true;
        }
        if let Some(mode) = key_char.and_then(Mode::for_shortcut) {
            if mode == Mode::Crop {
                self.crop_key();
            } else {
                self.toggle(mode);
            }
            return true;
        }
        match key_char {
            Some('f') => {
                self.toggle_fullscreen();
                true
            }
            Some('e') => {
                self.toggle_borderless();
                true
            }
            Some('t') => {
                self.toggle_topmost();
                true
            }
            Some('s') => {
                self.toggle_fit();
                true
            }
            Some('a') => {
                self.rotate(-90);
                true
            }
            Some('d') => {
                self.rotate(90);
                true
            }
            Some('i') => {
                self.toggle_info();
                true
            }
            Some('x') => {
                self.run(|core| core.toggle_mark());
                true
            }
            Some('z') => {
                self.undo();
                true
            }
            Some('?') => {
                self.open_shortcuts();
                true
            }
            _ => false,
        }
    }

    /// Z: undo the current tool's last step (sort move, correction corner)
    /// or the last operation.
    pub fn undo(&mut self) {
        self.run(|core| core.undo_step());
    }

    pub fn key_up(&mut self, key: u32) {
        if key == 0x20 {
            self.space = false;
        }
    }

    pub fn toggle_topmost(&mut self) {
        self.topmost = !self.topmost;
        platform::set_topmost(self.window, self.topmost);
        self.status(
            format!("窗口置顶：{}", if self.topmost { "开" } else { "关" }),
            false,
        );
    }

    pub fn toggle_fullscreen(&mut self) {
        if self.borderless {
            self.toggle_borderless();
        }
        self.fullscreen = platform::toggle_fullscreen(self.window);
        self.invalidate();
    }

    pub fn toggle_borderless(&mut self) {
        if !self.layout().borderless && !self.borderless {
            return;
        }
        if self.fullscreen {
            self.status("请先退出全屏幕", true);
            return;
        }
        if self.borderless {
            platform::borderless(self.window, false);
            if let Some(frame) = self.borderless_saved.take() {
                platform::set_window_frame(self.window, frame);
            }
            self.borderless = false;
        } else {
            let Some(rect) = self.image_rect() else {
                self.status("请先打开图片", true);
                return;
            };
            self.borderless_saved = Some(platform::window_frame(self.window));
            let next = platform::image_frame(self.window, rect);
            platform::borderless(self.window, true);
            platform::set_window_frame(self.window, next);
            self.borderless = true;
            self.view.fit = true;
            self.view.actual_size = false;
            self.core.set_actual_size(false);
            self.view.pan_x = 0.0;
            self.view.pan_y = 0.0;
        }
        self.invalidate();
    }
}

pub(crate) fn wheel_scroll_lines() -> i32 {
    3
}
