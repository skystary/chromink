//! Per-file state kept in memory for the whole run: what the user changed
//! (operations, undo history, view rotation, tool settings) and whether that
//! is unsaved. Deletion marks live in their own table (`marks`), so clearing
//! a file's changes never touches them.
use crate::{
    ops::{EditDocument, History},
    tools::ToolSettings,
};
use chromink_codec::Position;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Identity of one image: file path plus position inside the file.
pub type Key = (PathBuf, Position);

/// What the user changed about one image.
#[derive(Clone, Default)]
pub struct FileState {
    pub recipe: EditDocument,
    pub(crate) history: History,
    /// View rotation in degrees (0, 90, 180, 270).
    pub rotation: u32,
    /// Tool settings; present only while a tool mode is active.
    pub tools: Option<ToolSettings>,
    /// Changes made in a tracking mode and not yet saved.
    pub(crate) dirty: bool,
}

impl FileState {
    /// Nothing worth keeping once the image is closed.
    fn is_empty(&self) -> bool {
        self.recipe == EditDocument::default()
            && self.rotation == 0
            && !self.dirty
            && !self.history.state().can_undo
            && self.tools.as_ref().is_none_or(ToolSettings::is_empty)
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// Record a change; `tracked` when made in a tracking mode.
    pub(crate) fn changed(&mut self, tracked: bool) {
        if tracked {
            self.dirty = true;
        }
    }
}

/// States of every image touched in this run.
#[derive(Default)]
pub struct FileStates {
    states: HashMap<Key, FileState>,
}

impl FileStates {
    /// Whether the kept state for `key` has edit steps.
    pub fn has_steps(&self, key: &Key) -> bool {
        self.states
            .get(key)
            .is_some_and(|state| !state.recipe.steps.is_empty())
    }

    /// Take the state for `key` (fresh when none was kept).
    pub fn take(&mut self, key: &Key) -> FileState {
        self.states.remove(key).unwrap_or_default()
    }

    /// Keep `state` for `key`. Trace results are dropped (rebuilt on demand)
    /// and empty states are not stored.
    pub fn put(&mut self, key: Key, mut state: FileState) {
        if let Some(tools) = state.tools.as_mut() {
            tools.trace = None;
        }
        if !state.is_empty() {
            self.states.insert(key, state);
        }
    }

    /// Images with unsaved changes, sorted by path.
    pub fn dirty(&self) -> Vec<Key> {
        let mut keys: Vec<Key> = self
            .states
            .iter()
            .filter(|(_, state)| state.is_dirty())
            .map(|(key, _)| key.clone())
            .collect();
        keys.sort_by(|a, b| a.0.cmp(&b.0));
        keys
    }

    /// Forget every change of every image with unsaved changes.
    pub fn clear_dirty(&mut self) {
        self.states.retain(|_, state| !state.is_dirty());
    }

    /// Release tool settings of every image (leaving tool modes).
    pub fn release_tools(&mut self) {
        for state in self.states.values_mut() {
            state.tools = None;
        }
        self.states.retain(|_, state| !state.is_empty());
    }

    /// Forget the state of every image in `path` (deleted or moved).
    pub fn forget(&mut self, path: &Path) {
        self.states.retain(|(file, _), _| file != path);
    }
}
