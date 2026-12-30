pub use crate::framework::RectD;
use crate::framework::{Modifiers, WheelState, Window, WindowFrame};
use crate::platform;
use crate::platform::draw::{Theme, UiImage};
pub use chromink_core::layout::{Command, Overlay};
use chromink_core::{
    codec,
    controller::{Controller, Quit},
    layout::{Fit, Layout, Wheel},
    params::{Field, FieldKind},
};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
};

mod browse;
mod keys;
mod panels;
mod params;

pub use chromink_core::params::trim_number;
use keys::wheel_scroll_lines;

pub use chromink_core::mode::Mode;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    None,
    Info,
    Settings,
    About,
    Shortcuts,
    Notifications,
    Menu,
    DeleteClose,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Maximize,
    Open,
    Info,
    Notifications,
    GalleryHidden,
    GalleryUp,
    Field(Field),
    /// A toolbar command from the layout.
    Command(Command),
    SaveImageAs,
    SaveSvgAs,
    GalleryFolder(usize),
    GalleryImage(usize),
    EditorApply,
    EditorClose,
    PanelClose,
    #[cfg(target_os = "macos")]
    Association(platform::associations::Edit),
    SettingsDefaultApps,
    DeleteAllAndExit,
    KeepAndExit,
    CancelExit,
    OpenSettings,
    OpenAbout,
    NotificationClear,
    CopyInfo,
    ScrollPanel(i32),
}

#[derive(Clone)]
pub struct Hit {
    pub rect: (i32, i32, i32, i32),
    pub action: Action,
}

pub struct View {
    pub fit: bool,
    pub actual_size: bool,
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            fit: true,
            actual_size: false,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

pub struct Editor {
    pub field: Field,
    pub text: String,
    pub error: Option<String>,
    pub replace: bool,
}

#[derive(Clone, Copy)]
pub enum CropHandle {
    New,
    Move,
    Resize(u8),
}

pub enum Drag {
    None,
    Window {
        start: (f64, f64),
        window: WindowFrame,
        moved: bool,
    },
    Pan {
        last: (i32, i32),
    },
    Crop {
        kind: CropHandle,
        start: (f64, f64),
        origin: RectD,
    },
    Correction {
        corner: usize,
    },
}

/// Gallery presentation: scroll offset and native thumbnail images. The
/// listing and thumbnail loading belong to core's gallery tool.
#[derive(Default)]
pub struct GalleryView {
    pub scroll: f64,
    pub thumbs: HashMap<PathBuf, UiImage>,
}

pub struct Message {
    pub text: String,
    pub error: bool,
    pub time: String,
}

pub struct App {
    pub window: Window,
    wake: platform::Wake,
    pub dpi: u32,
    pub theme: Theme,
    /// Everything that is not drawing: mode, files, tools, settings.
    pub core: Controller,
    pub panel: Panel,
    pub panel_rect: Option<(i32, i32, i32, i32)>,
    pub borderless: bool,
    pub fullscreen: bool,
    pub topmost: bool,
    pub borderless_saved: Option<WindowFrame>,

    /// Native images of core's latest frame.
    pub display: Option<UiImage>,
    pub original: Option<UiImage>,
    frame_version: u64,
    display_key: Option<chromink_core::file_state::Key>,
    pub view: View,
    pub split: f64,
    pub drag: Drag,
    pub space: bool,
    pub modifiers: Modifiers,

    pub hits: Vec<Hit>,
    pub hover: Option<Action>,
    pub cursor_pos: (i32, i32),
    pub editor: Option<Editor>,

    pub gallery: GalleryView,
    pub info_scroll: f64,
    pub shortcut_scroll: f64,
    #[cfg(target_os = "macos")]
    pub association: platform::associations::Selection,
    pub settings_message: String,

    pub messages: VecDeque<Message>,
    pub status: String,
    pub status_error: bool,
    pub status_until: Option<std::time::Instant>,

    pub client_w: i32,
    pub client_h: i32,
    pub menu_pos: (i32, i32),
    #[cfg(windows)]
    pub chrome_shown: bool,
    pub last_pointer_move: std::time::Instant,
    wheel: WheelState,
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(target_os = "macos")]
pub const HOMEPAGE: &str = "https://github.com/skystary/chromink";

impl App {
    pub fn new(window: Window, startup: Option<PathBuf>) -> Result<Self, String> {
        let dpi = 96;
        let (client_w, client_h) = platform::view_size(window);
        let (wake, waker) = platform::Wake::for_window(window);
        let core = Controller::new(waker, Box::new(window));
        let mut app = Self {
            window,
            wake,
            dpi,
            theme: Theme::detect(platform::is_dark),
            core,
            panel: Panel::None,
            panel_rect: None,
            borderless: false,
            fullscreen: false,
            topmost: false,
            borderless_saved: None,
            display: None,
            original: None,
            frame_version: 0,
            display_key: None,
            view: View::default(),
            split: 0.5,
            drag: Drag::None,
            space: false,
            modifiers: Modifiers::default(),
            hits: Vec::new(),
            hover: None,
            cursor_pos: (-1, -1),
            editor: None,
            gallery: GalleryView::default(),
            info_scroll: 0.0,
            shortcut_scroll: 0.0,
            #[cfg(target_os = "macos")]
            association: Default::default(),
            settings_message: String::new(),
            messages: VecDeque::new(),
            status: String::new(),
            status_error: false,
            status_until: None,
            client_w,
            client_h,
            menu_pos: (0, 0),
            #[cfg(windows)]
            chrome_shown: true,
            last_pointer_move: std::time::Instant::now(),
            wheel: WheelState::default(),
        };
        app.core.start(startup);
        app.sync();
        Ok(app)
    }

    pub fn mode(&self) -> Mode {
        self.core.mode()
    }

    /// What the window shows; decided by core.
    pub fn layout(&self) -> Layout {
        self.core.layout()
    }

    /// Run a core command, then show what changed.
    pub fn run(&mut self, command: impl FnOnce(&mut Controller)) {
        let mode = self.core.mode();
        command(&mut self.core);
        if self.core.mode() != mode {
            self.last_pointer_move = std::time::Instant::now();
        }
        self.sync();
    }

    /// Bring the window up to date with core: status messages, the latest
    /// frame and gallery thumbnails.
    pub fn sync(&mut self) {
        if self.panel != Panel::Info && (self.core.info.is_some() || self.core.loading_info()) {
            self.core.clear_info();
        }
        if self.panel == Panel::Info
            && ((self.core.info.is_none() && !self.core.loading_info())
                || self.core.entry.is_none()
                || self.mode() == Mode::Gallery)
        {
            self.panel = Panel::None;
        }
        for note in self.core.take_notes() {
            self.status(note.text, note.error);
        }
        // A Live Photo plays only while its photo is shown.
        if let Some(movie) = platform::live::playing() {
            if self.core.live_video() != Some(movie.as_path()) || self.core.mode() != Mode::Normal {
                platform::live::stop();
            }
        }
        let (frame, version) = self.core.frame();
        if version != self.frame_version {
            self.frame_version = version;
            match frame {
                Some(frame) => {
                    // A zoomed view keeps its size on screen when the same
                    // picture arrives at another resolution (full content
                    // in place of a stored preview).
                    let key = self.core.entry.as_ref().map(|entry| entry.key());
                    if key != self.display_key {
                        self.display_key = key;
                        self.view.pan_x = 0.0;
                        self.view.pan_y = 0.0;
                    } else if let Some(old) = self.display.as_ref() {
                        if !self.view.fit
                            && !self.view.actual_size
                            && old.width != frame.image.width()
                            && frame.image.width() > 0
                        {
                            self.view.zoom *= old.width as f64 / frame.image.width() as f64;
                        }
                    }
                    self.display = UiImage::from_rgba(&frame.image);
                    self.original = frame.original.as_ref().and_then(UiImage::from_rgba);
                    platform::set_hdr(self.window, frame.hdr.as_ref());
                }
                None => {
                    self.display_key = None;
                    self.display = None;
                    self.original = None;
                    platform::set_hdr(self.window, None);
                }
            }
        }
        if self.layout().overlay == Overlay::Gallery {
            if let Some(listing) = self.core.gallery.listing.as_ref() {
                for item in &listing.images {
                    if self.gallery.thumbs.contains_key(&item.path) {
                        continue;
                    }
                    if let Some(image) = self.core.gallery.thumbnail(&item.path) {
                        if let Some(native) = UiImage::from_rgba(image) {
                            self.gallery.thumbs.insert(item.path.clone(), native);
                        }
                    }
                }
            }
        } else if !self.gallery.thumbs.is_empty() {
            self.gallery.thumbs.clear();
            self.gallery.scroll = 0.0;
        }
        self.invalidate();
    }

    /// Core reported finished background work (via the waker).
    pub fn on_ready(&mut self) {
        if self.wake.take() && self.core.poll() {
            self.sync();
        }
    }

    pub fn source_size(&self) -> (f64, f64) {
        self.core.source_size()
    }

    pub fn perspective(&self) -> bool {
        self.core.perspective()
    }

    /// The crop selection held by core's crop tool, in preview pixels.
    pub fn crop_rect(&self) -> Option<RectD> {
        self.core
            .crop_selection()
            .map(|[x, y, w, h]| RectD { x, y, w, h })
    }

    pub fn set_crop_rect(&mut self, rect: Option<RectD>) {
        self.core
            .set_crop_selection(rect.map(|rect| [rect.x, rect.y, rect.w, rect.h]));
    }

    pub fn print(&mut self) {
        self.run(|core| core.print());
    }

    pub fn save_session(&mut self) {
        self.core.save_session();
    }

    pub fn scale(&self, value: i32) -> i32 {
        (value as f32 * self.dpi as f32 / 96.0).round() as i32
    }
    pub fn font_scale(&self, value: f32) -> f32 {
        value * self.dpi as f32 / 96.0
    }

    pub fn status(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if text.is_empty() {
            return;
        }
        self.status = text.clone();
        self.status_error = error;
        self.status_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(4));
        self.messages.push_back(Message {
            text,
            error,
            time: chromink_core::local_time(),
        });
        if self.messages.len() > 60 {
            self.messages.pop_front();
        }
        self.invalidate();
    }

    pub fn invalidate(&self) {
        platform::invalidate(self.window);
    }

    pub fn hit_at(&self, x: i32, y: i32) -> Option<&Hit> {
        self.hits.iter().rev().find(|hit| {
            x >= hit.rect.0
                && y >= hit.rect.1
                && x < hit.rect.0 + hit.rect.2
                && y < hit.rect.1 + hit.rect.3
        })
    }

    pub fn controls_visible(&self, layout: &Layout, hovering: bool) -> bool {
        crate::framework::controls_visible(
            !self.borderless && layout.chrome,
            layout.idle_fade,
            hovering || self.panel != Panel::None || self.editor.is_some(),
            self.last_pointer_move.elapsed(),
        )
    }

    pub fn tick(&mut self) {
        self.on_ready();
        let mut changed = false;
        let theme = Theme::detect(platform::is_dark);
        if theme.dark != self.theme.dark {
            self.theme = theme;
            changed = true;
        }
        if self
            .status_until
            .is_some_and(|until| std::time::Instant::now() >= until)
        {
            self.status.clear();
            self.status_until = None;
            changed = true;
        }
        if changed {
            self.invalidate();
        }
    }

    pub fn title_info(&mut self) -> String {
        self.core.title_info()
    }
}
