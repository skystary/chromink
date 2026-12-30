//! Paging, viewport (fit, zoom, pan) and the wheel. Paging decisions are
//! core's; the viewport is presentation and stays here.
use super::*;

impl App {
    pub fn open_path(&mut self, path: &Path) {
        self.run(|core| core.open_path(path));
    }

    pub fn next_image(&mut self, direction: i32) {
        self.run(|core| core.next_image(direction));
    }

    pub fn rotate(&mut self, degrees: i32) {
        self.run(|core| core.rotate(degrees));
    }

    pub fn close_or_prompt(&mut self) {
        match self.core.quit() {
            Quit::Cancel => self.sync(),
            Quit::Marked => {
                self.panel = Panel::DeleteClose;
                self.sync();
            }
            Quit::Ready => platform::terminate(),
        }
    }

    pub fn toggle_fit(&mut self) {
        self.view.actual_size = self.view.fit;
        self.view.fit = !self.view.fit;
        self.view.zoom = 1.0;
        self.view.pan_x = 0.0;
        self.view.pan_y = 0.0;
        self.core.set_actual_size(self.view.actual_size);
        self.invalidate();
    }

    /// Past the fitted size a stored preview (a DWG thumbnail) is too
    /// coarse: core loads the full content.
    fn detail_if_zoomed(&mut self) {
        let Some(image) = &self.display else {
            return;
        };
        if self.view.fit || image.width == 0 || image.height == 0 {
            return;
        }
        let fit = (self.client_w.max(1) as f64 / image.width as f64)
            .min(self.client_h.max(1) as f64 / image.height as f64);
        if self.view.zoom > fit * 1.001 {
            self.core.want_detail();
        }
    }

    pub fn scroll(&mut self, scroll: crate::framework::Scroll, x: i32, y: i32) {
        if self.editor.is_some() || !scroll.units.is_finite() || scroll.units == 0.0 {
            return;
        }
        if self.panel != Panel::None {
            self.wheel = WheelState::default();
            let pixels = (scroll.units / 120.0
                * wheel_scroll_lines() as f64
                * self.scale(20) as f64)
                .round() as i32;
            if pixels != 0 {
                self.handle_action(Action::ScrollPanel(pixels.saturating_neg()));
            }
            return;
        }
        if let Some(Action::Field(field)) = self.hit_at(x, y).map(|h| h.action) {
            self.scroll_field(field, scroll.units.round() as i32);
            return;
        }
        let paging = !self.modifiers.shortcut() && self.layout().wheel == Wheel::Page;
        let notches = self.wheel.steps(scroll, paging);
        if notches == 0 {
            return;
        }
        if paging {
            self.next_image(-notches);
            return;
        }
        let delta = notches.signum();
        let wheel = self.layout().wheel;
        if wheel == Wheel::Scroll {
            self.gallery.scroll = (self.gallery.scroll - notches as f64 * 60.0).max(0.0);
            self.invalidate();
            return;
        }
        self.zoom_at(x, y, if delta > 0 { 1.2 } else { 1.0 / 1.2 });
    }

    pub fn image_rect(&self) -> Option<RectD> {
        let image = self.display.as_ref()?;
        if image.width == 0 || image.height == 0 {
            return None;
        }
        let w = self.client_w as f64;
        let h = self.client_h as f64;
        let avail_w = w.max(1.0);
        let avail_h = h.max(1.0);
        let scale = if self.view.fit {
            if self.layout().fit == Fit::Cover {
                (avail_w / image.width as f64).max(avail_h / image.height as f64)
            } else {
                (avail_w / image.width as f64).min(avail_h / image.height as f64)
            }
        } else {
            self.display_zoom()
        };
        let width = image.width as f64 * scale;
        let height = image.height as f64 * scale;
        let (pan_x, pan_y) = if self.view.fit {
            (0.0, 0.0)
        } else {
            (self.view.pan_x, self.view.pan_y)
        };
        let x = (w - width) / 2.0 + pan_x;
        let y = (h - height) / 2.0 + pan_y;
        Some(RectD {
            x,
            y,
            w: width,
            h: height,
        })
    }

    fn display_zoom(&self) -> f64 {
        if self.view.actual_size {
            1.0 / platform::pixel_scale(self.window)
        } else {
            self.view.zoom
        }
    }

    pub fn clamp_pan(&mut self) {
        let Some(image) = self.display.as_ref() else {
            return;
        };
        if self.view.fit {
            self.view.pan_x = 0.0;
            self.view.pan_y = 0.0;
            return;
        }
        let width = image.width as f64 * self.display_zoom();
        let height = image.height as f64 * self.display_zoom();
        let max_x = ((width - self.client_w as f64) / 2.0).max(0.0);
        let max_y = ((height - self.client_h as f64) / 2.0).max(0.0);
        self.view.pan_x = self.view.pan_x.clamp(-max_x, max_x);
        self.view.pan_y = self.view.pan_y.clamp(-max_y, max_y);
    }

    pub(crate) fn zoom_at(&mut self, x: i32, y: i32, factor: f64) {
        let Some(image) = &self.display else {
            return;
        };
        let rect = match self.image_rect() {
            Some(rect) => rect,
            None => return,
        };
        if !rect.contains(x as f64, y as f64) {
            return;
        }
        let ix = (x as f64 - rect.x) / rect.w * image.width as f64;
        let iy = (y as f64 - rect.y) / rect.h * image.height as f64;
        let current = if self.view.fit {
            rect.w / image.width as f64
        } else {
            self.display_zoom()
        };
        self.view.fit = false;
        self.view.actual_size = false;
        self.view.zoom = (current * factor).clamp(0.02, 16.0);
        let new_w = image.width as f64 * self.display_zoom();
        let new_h = image.height as f64 * self.display_zoom();
        let cx = self.client_w as f64 / 2.0;
        let cy = self.client_h as f64 / 2.0;
        let desired_x = x as f64 - ix / image.width as f64 * new_w;
        let desired_y = y as f64 - iy / image.height as f64 * new_h;
        self.view.pan_x = desired_x + new_w / 2.0 - cx;
        self.view.pan_y = desired_y + new_h / 2.0 - cy;
        self.clamp_pan();
        self.detail_if_zoomed();
        self.invalidate();
    }
}
