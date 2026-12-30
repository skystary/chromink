//! The application menu and its actions.
#[cfg(target_os = "macos")]
pub(crate) use macos::*;

#[cfg(target_os = "macos")]
#[allow(deprecated)]
mod macos {
    use crate::app::{self, Action, App, Mode};
    use crate::system::open_url;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    pub(crate) const MENU_OPEN: isize = 1;
    pub(crate) const MENU_CLOSE: isize = 2;
    pub(crate) const MENU_SAVE: isize = 3;
    pub(crate) const MENU_SAVE_AS: isize = 4;
    pub(crate) const MENU_PRINT: isize = 5;
    pub(crate) const MENU_SETTINGS: isize = 6;
    pub(crate) const MENU_ABOUT: isize = 7;
    pub(crate) const MENU_SHORTCUTS: isize = 8;
    pub(crate) const MENU_QUIT: isize = 9;
    pub(crate) const MENU_UNDO: isize = 10;
    pub(crate) const MENU_REDO: isize = 11;
    pub(crate) const MENU_FIT: isize = 12;
    pub(crate) const MENU_FULLSCREEN: isize = 13;
    pub(crate) const MENU_BORDERLESS: isize = 14;
    pub(crate) const MENU_TOPMOST: isize = 15;
    pub(crate) const MENU_GALLERY: isize = 16;
    pub(crate) const MENU_CROP: isize = 17;
    pub(crate) const MENU_CORRECTION: isize = 18;
    pub(crate) const MENU_FILTER: isize = 19;
    pub(crate) const MENU_QUICK: isize = 20;
    pub(crate) const MENU_MINIMIZE: isize = 21;
    pub(crate) const MENU_ZOOM: isize = 22;
    pub(crate) const MENU_COPY_INFO: isize = 23;
    pub(crate) const MENU_HOMEPAGE: isize = 24;
    pub(crate) const MENU_HIDE: isize = 25;

    pub(crate) fn handle_menu(app: &mut App, tag: isize) {
        match tag {
            MENU_OPEN => app.handle_action(Action::Open),
            MENU_CLOSE => app.close_or_prompt(),
            MENU_SAVE => app.save_current(false),
            MENU_SAVE_AS => app.save_current(true),
            MENU_PRINT => app.print(),
            MENU_SETTINGS => app.open_settings(),
            MENU_ABOUT => app.open_about(),
            MENU_SHORTCUTS => app.open_shortcuts(),
            MENU_QUIT => app.close_or_prompt(),
            MENU_UNDO => app.undo(),
            MENU_REDO => {
                app.key_down('z' as u32, true, false, true);
            }
            MENU_FIT => app.toggle_fit(),
            MENU_FULLSCREEN => app.toggle_fullscreen(),
            MENU_BORDERLESS => app.toggle_borderless(),
            MENU_TOPMOST => app.toggle_topmost(),
            MENU_GALLERY => app.toggle(Mode::Gallery),
            MENU_CROP => app.crop_key(),
            MENU_CORRECTION => app.toggle(Mode::Correction),
            MENU_FILTER => app.toggle(Mode::Filter),
            MENU_QUICK => app.toggle(Mode::Quick),
            MENU_MINIMIZE => crate::platform::minimize(app.window),
            MENU_ZOOM => crate::platform::maximize(app.window),
            MENU_COPY_INFO => app.copy_info(),
            MENU_HOMEPAGE => {
                open_url(app::HOMEPAGE);
            }
            MENU_HIDE => {
                if let Some(mtm) = MainThreadMarker::new() {
                    NSApplication::sharedApplication(mtm).hide(None);
                }
            }
            _ => {}
        }
    }
}
