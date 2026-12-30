//! Portable window and input contract. The native adapters translate events
//! once. No widget, controller, or OS-specific types are needed here.
use std::{ffi::c_void, time::Duration};

#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
pub struct Window(pub *mut c_void);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowFrame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct RectD {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl RectD {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && y >= self.y && x <= self.x + self.w && y <= self.y + self.h
    }
}

#[derive(Clone, Copy, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub command: bool,
}

impl Modifiers {
    pub fn shortcut(self) -> bool {
        self.command || self.control
    }
}

pub enum Event {
    Move(i32, i32),
    Leave,
    Down {
        button: u32,
        x: i32,
        y: i32,
        twice: bool,
    },
    Up(i32, i32),
    Scroll(i32, i32, Scroll),
    Key(u32, bool),
}

/// A physical detent is 120 units. A trackpad gesture has a start and may
/// continue through inertial scrolling after the fingers leave the pad.
#[derive(Default, Clone, Copy)]
pub struct Scroll {
    pub units: f64,
    pub gesture: bool,
    pub began: bool,
    pub momentum: bool,
}

#[derive(Default)]
pub struct WheelState {
    pending: f64,
    previous: Option<(bool, bool)>,
}

impl WheelState {
    /// Keep fractions only within the same kind of input and operation.
    pub fn steps(&mut self, scroll: Scroll, paging: bool) -> i32 {
        let Scroll {
            units,
            gesture,
            began,
            momentum,
        } = scroll;
        let mode = (paging, gesture);
        if self.previous != Some(mode) || began {
            self.pending = 0.0;
        }
        self.previous = Some(mode);
        if !units.is_finite() || units == 0.0 || (paging && momentum) {
            return 0;
        }
        if self.pending.signum() != units.signum() {
            self.pending = 0.0;
        }
        self.pending += units;
        let steps = (self.pending / 120.0).trunc() as i32;
        if steps != 0 {
            // One native event can turn at most one page.
            self.pending = if paging { 0.0 } else { self.pending % 120.0 };
        }
        if paging {
            steps.signum()
        } else {
            steps
        }
    }
}

/// One idle policy for native buttons, title, traffic lights and the toolbar.
pub fn controls_visible(allowed: bool, idle_fade: bool, interacting: bool, idle: Duration) -> bool {
    allowed && (!idle_fade || interacting || idle < Duration::from_secs(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_platforms_page_on_one_detent_and_accumulate_fractional_wheels() {
        let mut wheel = WheelState::default();
        let scroll = |units| Scroll {
            units,
            ..Default::default()
        };
        for (units, expected) in [
            (120., 1),
            (-360., -1),
            (0., 0),
            (30., 0),
            (30., 0),
            (30., 0),
            (30., 1),
            (-60., 0),
            (0., 0),
            (f64::NAN, 0),
            (-60., -1),
        ] {
            assert_eq!(wheel.steps(scroll(units), true), expected, "{units}");
        }
        assert_eq!(wheel.steps(scroll(240.), false), 2);
    }

    #[test]
    fn gesture_resets_and_momentum_cannot_trigger_another_page() {
        let mut wheel = WheelState::default();
        let mut event = Scroll {
            units: 65.,
            gesture: true,
            ..Default::default()
        };
        assert_eq!(wheel.steps(event, true), 0);
        event.began = true;
        assert_eq!(wheel.steps(event, true), 0);
        event.began = false;
        assert_eq!(wheel.steps(event, true), 1);
        event.units = -125.;
        event.momentum = true;
        assert_eq!(wheel.steps(event, true), 0);
        assert_eq!(wheel.steps(event, false), -1);
        event.momentum = false;
        event.units = 65.;
        assert_eq!(wheel.steps(event, true), 0);
        event.units = -70.;
        assert_eq!(wheel.steps(event, true), 0);
        assert_eq!(wheel.steps(event, true), -1);
    }

    #[test]
    fn idle_fade_respects_hover_and_mode() {
        assert!(controls_visible(
            true,
            true,
            false,
            Duration::from_millis(999)
        ));
        let timeout = Duration::from_secs(1);
        assert!(!controls_visible(true, true, false, timeout));
        assert!(controls_visible(true, true, true, timeout));
        assert!(controls_visible(true, false, false, timeout));
        assert!(!controls_visible(false, false, true, timeout));
    }
}
