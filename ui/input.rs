//! Pointer and text input for the native window. All hit testing comes from
//! the rects recorded during the last paint pass.
use crate::app::*;
use crate::framework::{Event, Modifiers};
use crate::platform::{self, WindowFrame};
use chromink_core::layout;
use chromink_core::params::*;

impl App {
    /// Native callbacks only translate data. Event ordering and actions are shared.
    pub fn dispatch(&mut self, event: Event, modifiers: Modifiers) {
        self.modifiers = modifiers;
        match event {
            Event::Move(x, y) => self.mouse_move(x, y),
            Event::Leave => {
                self.cursor_pos = (-1, -1);
                self.hover = None;
                self.invalidate();
            }
            Event::Down {
                button,
                x,
                y,
                twice,
            } => self.mouse_down(button, x, y, twice),
            Event::Up(x, y) => self.mouse_up(0, x, y),
            Event::Scroll(x, y, scroll) => {
                self.mouse_move(x, y);
                self.scroll(scroll, x, y);
            }
            Event::Key(key, true) => {
                self.key_down(key, modifiers.shortcut(), modifiers.alt, modifiers.shift);
            }
            Event::Key(key, false) if key != 0 => self.key_up(key),
            _ => {}
        }
    }

    fn screen_image_unclamped(&self, x: i32, y: i32) -> Option<(f64, f64)> {
        let rect = self.image_rect()?;
        let image = self.display.as_ref()?;
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return None;
        }
        Some((
            (x as f64 - rect.x) / rect.w * image.width as f64,
            (y as f64 - rect.y) / rect.h * image.height as f64,
        ))
    }

    fn display_scale(&self) -> f64 {
        self.image_rect()
            .map(|rect| {
                self.display
                    .as_ref()
                    .map(|image| rect.w / image.width as f64)
                    .unwrap_or(1.0)
            })
            .unwrap_or(1.0)
    }

    pub fn display_size(&self) -> (f64, f64) {
        self.display
            .as_ref()
            .map(|image| (image.width as f64, image.height as f64))
            .unwrap_or((1.0, 1.0))
    }

    #[cfg(windows)]
    pub fn char_input(&mut self, character: char) {
        if let Some(editor) = &mut self.editor {
            if !character.is_control() && editor.text.chars().count() < 80 {
                if editor.replace {
                    editor.text.clear();
                    editor.replace = false;
                }
                editor.text.push(character);
                editor.error = None;
                self.invalidate();
            }
        }
    }

    pub fn mouse_move(&mut self, x: i32, y: i32) {
        self.cursor_pos = (x, y);
        self.last_pointer_move = std::time::Instant::now();
        let previous = self.hover;
        self.hover = self.hit_at(x, y).map(|hit| hit.action);
        let mut paint = previous != self.hover;
        #[cfg(windows)]
        {
            paint |= !self.chrome_shown;
        }

        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Window {
                start,
                window,
                moved,
            } => {
                let (screen_x, screen_y) = platform::screen_point(self.window, x, y);
                let dx = screen_x - start.0;
                let dy = screen_y - start.1;
                let moved = moved || dx.abs() + dy.abs() >= 4.0;
                if moved {
                    let next = WindowFrame {
                        x: window.x + dx,
                        y: window.y + dy,
                        width: window.width,
                        height: window.height,
                    };
                    platform::set_window_frame(self.window, next);
                }
                self.drag = Drag::Window {
                    start,
                    window,
                    moved,
                };
                paint = true;
            }
            Drag::Pan { last } => {
                if self.view.fit {
                    if let (Some(rect), Some(image)) = (self.image_rect(), self.display.as_ref()) {
                        self.view.zoom = rect.w / image.width as f64;
                    }
                    self.view.fit = false;
                    if self.view.zoom <= 0.0 {
                        self.view.zoom = 1.0;
                    }
                }
                self.view.pan_x += (x - last.0) as f64;
                self.view.pan_y += (y - last.1) as f64;
                self.clamp_pan();
                self.drag = Drag::Pan { last: (x, y) };
                paint = true;
            }
            Drag::Crop {
                kind,
                start,
                origin,
            } => {
                let shift = self.modifiers.shift;
                let alt = self.modifiers.alt;
                let scale = self.display_scale().max(0.001);
                let (image_w, image_h) = self.display_size();
                let current = self.screen_image_unclamped(x, y).unwrap_or((0.0, 0.0));
                let mut rect = match kind {
                    CropHandle::New => {
                        let mut dx = current.0 - start.0;
                        let mut dy = current.1 - start.1;
                        if shift {
                            let size = dx.abs().max(dy.abs());
                            dx = size * if dx < 0.0 { -1.0 } else { 1.0 };
                            dy = size * if dy < 0.0 { -1.0 } else { 1.0 };
                        }
                        if alt {
                            let step = (10.0 / scale).max(1.0);
                            dx = (dx / step).round() * step;
                            dy = (dy / step).round() * step;
                        }
                        RectD {
                            x: (start.0 + dx).min(start.0),
                            y: (start.1 + dy).min(start.1),
                            w: dx.abs(),
                            h: dy.abs(),
                        }
                    }
                    CropHandle::Move => {
                        let dx = current.0 - start.0;
                        let dy = current.1 - start.1;
                        RectD {
                            x: (origin.x + dx).clamp(0.0, (image_w - origin.w).max(0.0)),
                            y: (origin.y + dy).clamp(0.0, (image_h - origin.h).max(0.0)),
                            w: origin.w,
                            h: origin.h,
                        }
                    }
                    CropHandle::Resize(flags) => {
                        let dx = current.0 - start.0;
                        let dy = current.1 - start.1;
                        let mut left = origin.x;
                        let mut top = origin.y;
                        let mut right = origin.x + origin.w;
                        let mut bottom = origin.y + origin.h;
                        if flags & 8 != 0 {
                            left = (origin.x + dx).min(right - 1.0);
                        }
                        if flags & 2 != 0 {
                            right = (origin.x + origin.w + dx).max(left + 1.0);
                        }
                        if flags & 1 != 0 {
                            top = (origin.y + dy).min(bottom - 1.0);
                        }
                        if flags & 4 != 0 {
                            bottom = (origin.y + origin.h + dy).max(top + 1.0);
                        }
                        RectD {
                            x: left,
                            y: top,
                            w: right - left,
                            h: bottom - top,
                        }
                    }
                };
                rect.x = rect.x.clamp(0.0, image_w);
                rect.y = rect.y.clamp(0.0, image_h);
                rect.w = rect.w.clamp(0.0, image_w - rect.x);
                rect.h = rect.h.clamp(0.0, image_h - rect.y);
                self.set_crop_rect(Some(rect));
                self.drag = Drag::Crop {
                    kind,
                    start,
                    origin,
                };
                paint = true;
            }
            Drag::Correction { corner } => {
                if !self.perspective() {
                    if let Some((ix, iy)) = self.screen_image_unclamped(x, y) {
                        let (image_w, image_h) = self.display_size();
                        let (source_w, source_h) = self.source_size();
                        let sx = source_w / image_w.max(1.0);
                        let sy = source_h / image_h.max(1.0);
                        let point = [
                            (ix * sx).clamp(0.0, source_w),
                            (iy * sy).clamp(0.0, source_h),
                        ];
                        self.run(|core| core.move_corner(corner, point, false));
                    }
                }
                self.drag = Drag::Correction { corner };
                paint = true;
            }
            Drag::None => {}
        }

        if self.layout().overlay == Overlay::Split && matches!(self.drag, Drag::None) {
            let split = (x as f64 / self.client_w.max(1) as f64).clamp(0.0, 1.0);
            if (split - self.split).abs() > 0.001 {
                self.split = split;
                paint = true;
            }
        }
        if paint {
            self.invalidate();
        }
    }

    pub fn mouse_down(&mut self, button: u32, x: i32, y: i32, double: bool) {
        self.cursor_pos = (x, y);
        self.last_pointer_move = std::time::Instant::now();
        if button == 2 {
            self.right_mouse_down(x, y);
            return;
        }
        if self.editor.is_some() {
            let hit = self.hit_at(x, y).map(|hit| hit.action);
            match hit {
                Some(Action::EditorApply) => self.apply_editor(),
                Some(Action::EditorClose) => {
                    self.editor = None;
                    self.invalidate();
                }
                Some(Action::Field(field)) => {
                    // Commit the current text before moving to another field.
                    self.apply_editor();
                    if self.editor.is_none() {
                        self.focus_field(field, double);
                    }
                }
                _ => {
                    self.editor = None;
                    self.invalidate();
                }
            }
            return;
        }
        if let Some(action) = self.hit_at(x, y).map(|hit| hit.action) {
            match action {
                Action::Field(field) => self.focus_field(field, double),
                _ => self.handle_action(action),
            }
            self.hover = None;
            self.invalidate();
            return;
        }
        if self.panel != Panel::None {
            let inside = self
                .panel_rect
                .is_some_and(|(px, py, pw, ph)| x >= px && y >= py && x < px + pw && y < py + ph);
            if inside {
                return;
            }
            self.handle_action(Action::PanelClose);
            return;
        }
        let titlebar =
            !self.borderless && !self.fullscreen && self.layout().title_drag && y < self.scale(54);
        if titlebar {
            if double {
                self.handle_action(Action::Maximize);
                return;
            }
            self.begin_window_drag(x, y);
            self.invalidate();
            return;
        }
        let layout = self.layout();
        let over_image = layout.overlay != Overlay::Gallery
            && self
                .image_rect()
                .is_some_and(|rect| rect.contains(x as f64, y as f64));
        if over_image && double && layout.double_click_fit {
            self.toggle_fit();
            return;
        }
        if over_image {
            match layout.drag {
                layout::Drag::Window if !(self.space || self.fullscreen) => {
                    self.begin_window_drag(x, y)
                }
                layout::Drag::CropBox => self.crop_mouse_down(x, y),
                layout::Drag::Corners => self.correction_mouse_down(x, y),
                _ => self.drag = Drag::Pan { last: (x, y) },
            }
            self.invalidate();
            return;
        }
        self.begin_window_drag(x, y);
    }

    fn begin_window_drag(&mut self, x: i32, y: i32) {
        self.drag = Drag::Window {
            start: platform::screen_point(self.window, x, y),
            window: platform::window_frame(self.window),
            moved: false,
        };
    }

    pub(crate) fn focus_field(&mut self, field: Field, double: bool) {
        if double {
            self.reset_field(field);
            return;
        }
        if FILTER_FIELDS.contains(&field) && !self.field_active(field) {
            let index = filter_index(field);
            self.set_filter(index, chromink_core::params::filter_on_value(index));
            self.after_field_change(field);
            return;
        }
        match field.kind() {
            FieldKind::Number | FieldKind::Text => {
                self.editor = self.open_editor(field);
                self.invalidate();
            }
            _ => self.click_field(field),
        }
    }

    fn crop_mouse_down(&mut self, x: i32, y: i32) {
        let (image_w, image_h) = self.display_size();
        let scale = self.display_scale().max(0.001);
        let tolerance = (8.0 / scale).max(2.0);
        let (cx, cy) = self.screen_image_unclamped(x, y).unwrap_or((0.0, 0.0));
        if let Some(rect) = self.crop_rect() {
            let corner_handles = [
                (rect.x, rect.y, 8u8),
                (rect.x + rect.w, rect.y, 2),
                (rect.x + rect.w, rect.y + rect.h, 4),
                (rect.x, rect.y + rect.h, 1),
            ];
            for (hx, hy, flags) in corner_handles {
                if (cx - hx).abs() <= tolerance && (cy - hy).abs() <= tolerance {
                    self.drag = Drag::Crop {
                        kind: CropHandle::Resize(flags),
                        start: (cx, cy),
                        origin: rect,
                    };
                    return;
                }
            }
            for (hx, hy, flags) in [
                (rect.x + rect.w / 2.0, rect.y, 1u8),
                (rect.x + rect.w, rect.y + rect.h / 2.0, 2),
                (rect.x + rect.w / 2.0, rect.y + rect.h, 4),
                (rect.x, rect.y + rect.h / 2.0, 8),
            ] {
                if (cx - hx).abs() <= tolerance && (cy - hy).abs() <= tolerance {
                    self.drag = Drag::Crop {
                        kind: CropHandle::Resize(flags),
                        start: (cx, cy),
                        origin: rect,
                    };
                    return;
                }
            }
            if rect.contains(cx, cy) {
                self.drag = Drag::Crop {
                    kind: CropHandle::Move,
                    start: (cx, cy),
                    origin: rect,
                };
                return;
            }
        }
        let start = (cx.clamp(0.0, image_w), cy.clamp(0.0, image_h));
        self.set_crop_rect(Some(RectD {
            x: start.0,
            y: start.1,
            w: 0.0,
            h: 0.0,
        }));
        self.drag = Drag::Crop {
            kind: CropHandle::New,
            start,
            origin: RectD::default(),
        };
    }

    fn correction_mouse_down(&mut self, x: i32, y: i32) {
        if self.perspective() {
            self.status("关闭透视开关后可在原图上拖动四角", false);
            return;
        }
        let (ix, iy) = match self.screen_image_unclamped(x, y) {
            Some(point) => point,
            None => return,
        };
        let (image_w, image_h) = self.display_size();
        let (source_w, source_h) = self.source_size();
        let sx = source_w / image_w.max(1.0);
        let sy = source_h / image_h.max(1.0);
        let Some(corners) = self.core.correction().map(|draft| draft.corners) else {
            return;
        };
        let mut best = None;
        for (index, corner) in corners.iter().enumerate() {
            let dx = corner[0] / sx - ix;
            let dy = corner[1] / sy - iy;
            let distance = dx * dx + dy * dy;
            if best.map(|(_, value)| distance < value).unwrap_or(true) {
                best = Some((index, distance));
            }
        }
        if let Some((index, distance)) = best {
            let tolerance = 28.0 * 28.0;
            if distance <= tolerance {
                // Record an undo step for this drag before the first move.
                let point = corners[index];
                self.run(|core| core.move_corner(index, point, true));
                self.drag = Drag::Correction { corner: index };
            }
        }
    }

    pub fn mouse_up(&mut self, _button: u32, x: i32, y: i32) {
        self.cursor_pos = (x, y);
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Window { moved: false, .. }
                if self.core.entry.is_none() && self.panel == Panel::None =>
            {
                self.handle_action(Action::Open);
            }
            Drag::Crop { kind, .. } => {
                if self
                    .crop_rect()
                    .is_some_and(|rect| rect.w < 2.0 || rect.h < 2.0)
                {
                    self.set_crop_rect(None);
                }
                let _ = kind;
                self.invalidate();
            }
            _ => {}
        }
    }

    pub fn right_mouse_down(&mut self, x: i32, y: i32) {
        self.cursor_pos = (x, y);
        if self.panel != Panel::None {
            return;
        }
        if self.editor.is_some() {
            self.editor = None;
            self.invalidate();
        }
        self.right_click(x, y);
    }

    fn right_click(&mut self, x: i32, y: i32) {
        if let Some(action) = self.hit_at(x, y).map(|hit| hit.action) {
            match action {
                Action::Command(Command::SaveImage) => {
                    self.handle_action(Action::SaveImageAs);
                    return;
                }
                Action::Command(Command::SaveSvg) => {
                    self.handle_action(Action::SaveSvgAs);
                    return;
                }
                Action::Command(Command::SortSlot(slot)) => {
                    self.run(|core| core.choose_sort_folder(slot));
                    return;
                }
                _ => return,
            }
        }
        if self.borderless || !self.layout().context_menu {
            return;
        }
        self.menu_pos = (x, y);
        self.panel = Panel::Menu;
        self.invalidate();
    }
}
