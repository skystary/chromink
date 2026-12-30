//! Application modes. A mode is a named set of tools plus a shortcut; every
//! behaviour (whether changes are tracked, how the image is shown, whether an
//! image is needed) follows from its tools, so a future multi-tool editing
//! mode only lists more tools.
use crate::tools::Tool;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The default mode at start-up and the one every other mode exits to.
    #[default]
    Normal,
    Gallery,
    Quick,
    Trace,
    Crop,
    Correction,
    Filter,
}

/// Static description of a mode.
pub struct ModeInfo {
    pub mode: Mode,
    pub name: &'static str,
    /// Key that enters the mode and, pressed again, leaves it.
    pub shortcut: Option<char>,
    pub tools: &'static [Tool],
}

/// Every mode, in menu order.
pub const MODES: [ModeInfo; 7] = [
    ModeInfo {
        mode: Mode::Normal,
        name: "普通",
        shortcut: None,
        tools: &[],
    },
    ModeInfo {
        mode: Mode::Gallery,
        name: "图库",
        shortcut: Some('b'),
        tools: &[Tool::Gallery],
    },
    ModeInfo {
        mode: Mode::Quick,
        name: "快速分类",
        shortcut: Some('v'),
        tools: &[Tool::Sort],
    },
    ModeInfo {
        mode: Mode::Trace,
        name: "描摹",
        shortcut: Some('\t'),
        tools: &[Tool::Trace],
    },
    ModeInfo {
        mode: Mode::Crop,
        name: "裁剪",
        shortcut: Some('y'),
        tools: &[Tool::Crop],
    },
    ModeInfo {
        mode: Mode::Correction,
        name: "透视校正",
        shortcut: Some('r'),
        tools: &[Tool::Correction],
    },
    ModeInfo {
        mode: Mode::Filter,
        name: "滤镜",
        shortcut: Some('q'),
        tools: &[Tool::Filter],
    },
];

impl Mode {
    pub fn info(self) -> &'static ModeInfo {
        MODES
            .iter()
            .find(|info| info.mode == self)
            .expect("every mode is registered")
    }

    /// Tools this mode works with.
    pub fn tools(self) -> &'static [Tool] {
        self.info().tools
    }

    pub fn has(self, tool: Tool) -> bool {
        self.tools().contains(&tool)
    }

    /// The mode a shortcut key enters.
    pub fn for_shortcut(key: char) -> Option<Self> {
        MODES
            .iter()
            .find(|info| info.shortcut == Some(key))
            .map(|info| info.mode)
    }

    pub fn is_normal(self) -> bool {
        self == Self::Normal
    }

    /// Changes are unsaved until saved; leaving the mode or the application
    /// asks about them.
    pub fn tracks_changes(self) -> bool {
        self.tools().iter().any(|tool| tool.info().tracks_changes)
    }

    /// The image is shown upright (EXIF/TIFF orientation applied); modes with
    /// tools on stored pixels show them as stored.
    pub fn shows_upright(self) -> bool {
        !self.uses_image_tools()
    }

    /// Has tools with per-file settings.
    pub fn uses_image_tools(self) -> bool {
        self.tools().iter().any(|tool| tool.is_image_tool())
    }

    pub fn needs_image(self) -> bool {
        self.tools().iter().any(|tool| tool.info().needs_image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_is_registered_once_with_unique_shortcuts() {
        for info in &MODES {
            assert_eq!(info.mode.info().name, info.name);
            if let Some(key) = info.shortcut {
                assert_eq!(Mode::for_shortcut(key), Some(info.mode));
            }
        }
        assert!(!Mode::Normal.tracks_changes());
        assert!(Mode::Crop.tracks_changes() && !Mode::Crop.shows_upright());
        assert!(!Mode::Gallery.needs_image() && Mode::Quick.needs_image());
    }
}
