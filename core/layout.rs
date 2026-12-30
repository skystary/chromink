//! What the window shows in each mode: the toolbar sections, how the image
//! is fitted and what the wheel does, which overlay is drawn and which chrome
//! fades. Decided here so the front end only draws and lays out elements.
use crate::{
    mode::Mode,
    params::{Field, EDIT_FIELDS, FILTER_FIELDS, FLAT_FIELDS},
    tools::{sort::SLOTS, Tool},
};

/// A toolbar button that runs a command (parameter buttons are [`Field`]s).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    SaveImage,
    Print,
    SaveSvg,
    FilterSave,
    CorrectionSave,
    SortSlot(usize),
    /// Play the movie of a Live Photo (Apple platforms).
    PlayLive,
}

impl Command {
    pub fn label(self) -> &'static str {
        match self {
            Self::SaveImage | Self::SaveSvg | Self::FilterSave | Self::CorrectionSave => "保存",
            Self::Print => "打印",
            Self::PlayLive => "实况",
            Self::SortSlot(_) => "选择文件夹",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Field(Field),
    Command(Command),
}

/// A named group of toolbar items, shown on one row.
pub struct Section {
    pub name: &'static str,
    pub items: Vec<Item>,
}

/// How the image fills the window when fitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Fill the window (may crop the edges).
    Cover,
    /// Show the whole image.
    Contain,
}

/// What the scroll wheel does over the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wheel {
    /// Previous / next image (zoom with ⌘).
    Page,
    Zoom,
    /// Scroll the gallery grid.
    Scroll,
}

/// What is drawn over (or instead of) the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    None,
    /// Original | result split with a draggable divider.
    Split,
    /// Crop rubber band and its hint.
    CropBox,
    /// Draggable correction corners and their hint.
    Quad,
    /// The gallery grid replaces the image.
    Gallery,
}

/// Pointer drag over the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    /// Move the window (pan while Space or in full screen).
    Window,
    Pan,
    CropBox,
    Corners,
}

pub struct Layout {
    pub sections: Vec<Section>,
    /// Toolbar height in points; 0 when there is no toolbar.
    pub toolbar_height: f64,
    pub fit: Fit,
    pub wheel: Wheel,
    pub overlay: Overlay,
    pub drag: Drag,
    /// Title bar, window buttons and toolbar may hide; crop keeps the canvas clear.
    pub chrome: bool,
    /// Chrome fades after a second of pointer inactivity.
    pub idle_fade: bool,
    /// Double click toggles fit / 1:1.
    pub double_click_fit: bool,
    /// Borderless window mode is allowed.
    pub borderless: bool,
    /// The notification button is shown (when there are messages).
    pub notifications: bool,
    /// The title bar strip drags the window.
    pub title_drag: bool,
    /// Right click opens the application menu.
    pub context_menu: bool,
    /// Toolbar buttons are the large sort targets.
    pub large_buttons: bool,
}

fn section(name: &'static str, fields: &[Field], commands: &[Command]) -> Section {
    Section {
        name,
        items: fields
            .iter()
            .map(|field| Item::Field(*field))
            .chain(commands.iter().map(|command| Item::Command(*command)))
            .collect(),
    }
}

/// The toolbar bound to each mode. One arm per mode, so a mode's toolbar is
/// changed here and nowhere else.
pub fn toolbar(mode: Mode) -> Vec<Section> {
    match mode {
        Mode::Normal => vec![section(
            "导出",
            FLAT_FIELDS,
            &[Command::SaveImage, Command::Print, Command::PlayLive],
        )],
        Mode::Gallery => Vec::new(),
        Mode::Quick => vec![Section {
            name: "分类",
            items: (0..SLOTS)
                .map(|slot| Item::Command(Command::SortSlot(slot)))
                .collect(),
        }],
        Mode::Trace => vec![
            section("减色", &EDIT_FIELDS[..10], &[Command::SaveSvg]),
            section("描摹", &EDIT_FIELDS[10..], &[]),
        ],
        Mode::Crop => Vec::new(),
        Mode::Correction => vec![section(
            "校正",
            &[Field::CorrectionPerspective, Field::CorrectionDewarp],
            &[Command::CorrectionSave],
        )],
        Mode::Filter => vec![section("滤镜", FILTER_FIELDS, &[Command::FilterSave])],
    }
}

/// The layout of `mode`.
pub fn layout(mode: Mode, has_image: bool) -> Layout {
    let sections = if has_image || !(mode.needs_image() || mode.is_normal()) {
        toolbar(mode)
    } else {
        Vec::new()
    };
    let toolbar_height = match sections.len() {
        0 => 0.0,
        _ if mode.has(Tool::Sort) => 74.0,
        1 => 46.0,
        _ => 90.0,
    };
    let overlay = if mode.has(Tool::Gallery) {
        Overlay::Gallery
    } else if mode.has(Tool::Crop) {
        Overlay::CropBox
    } else if mode.has(Tool::Correction) {
        Overlay::Quad
    } else if mode.has(Tool::Trace) {
        Overlay::Split
    } else {
        Overlay::None
    };
    let editing = mode.uses_image_tools();
    Layout {
        sections,
        toolbar_height,
        fit: if matches!(overlay, Overlay::CropBox | Overlay::Quad) {
            Fit::Contain
        } else {
            Fit::Cover
        },
        wheel: if mode.has(Tool::Gallery) {
            Wheel::Scroll
        } else if editing {
            Wheel::Zoom
        } else {
            Wheel::Page
        },
        overlay,
        drag: match overlay {
            Overlay::CropBox => Drag::CropBox,
            Overlay::Quad => Drag::Corners,
            _ if mode.is_normal() => Drag::Window,
            _ => Drag::Pan,
        },
        chrome: !mode.has(Tool::Crop),
        idle_fade: mode.is_normal(),
        double_click_fit: !matches!(overlay, Overlay::CropBox | Overlay::Quad),
        borderless: mode.is_normal() || mode.has(Tool::Filter),
        notifications: mode.has(Tool::Trace),
        title_drag: !matches!(overlay, Overlay::CropBox | Overlay::Quad),
        context_menu: matches!(overlay, Overlay::None | Overlay::Split),
        large_buttons: mode.has(Tool::Sort),
    }
}
