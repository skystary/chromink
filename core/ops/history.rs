use super::EditDocument;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditState {
    pub document: EditDocument,
    pub revision: u64,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, Debug)]
pub struct History {
    steps: Vec<EditDocument>,
    index: usize,
    revision: u64,
}

impl Default for History {
    fn default() -> Self {
        Self {
            steps: vec![EditDocument::default()],
            index: 0,
            revision: 0,
        }
    }
}

impl History {
    pub fn state(&self) -> EditState {
        EditState {
            document: self.steps[self.index].clone(),
            revision: self.revision,
            can_undo: self.index > 0,
            can_redo: self.index + 1 < self.steps.len(),
        }
    }

    pub fn apply(&mut self, document: EditDocument) -> EditState {
        if document == self.steps[self.index] {
            return self.state();
        }
        self.steps.truncate(self.index + 1);
        self.steps.push(document);
        if self.steps.len() > 100 {
            self.steps.remove(0);
        }
        self.index = self.steps.len() - 1;
        self.revision += 1;
        self.state()
    }

    pub fn undo(&mut self) -> EditState {
        if self.index > 0 {
            self.index -= 1;
            self.revision += 1;
        }
        self.state()
    }

    pub fn redo(&mut self) -> EditState {
        if self.index + 1 < self.steps.len() {
            self.index += 1;
            self.revision += 1;
        }
        self.state()
    }

    pub fn reset(&mut self) -> EditState {
        self.steps.clear();
        self.steps.push(EditDocument::default());
        self.index = 0;
        self.revision += 1;
        self.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{EditOp, FilterSpec};

    #[test]
    fn history_undoes_and_redoes_multiple_steps() {
        let mut history = History::default();
        let cropped = EditDocument {
            steps: vec![EditOp::Crop {
                x: 1.0,
                y: 2.0,
                width: 30.0,
                height: 40.0,
            }],
            ..Default::default()
        };
        history.apply(cropped.clone());
        let filtered = EditDocument {
            filters: vec![FilterSpec {
                name: "oil".into(),
                parameter: 40.0,
            }],
            ..cropped.clone()
        };
        history.apply(filtered.clone());
        assert!(history.state().can_undo);
        assert_eq!(history.undo().document, cropped);
        assert_eq!(history.undo().document, EditDocument::default());
        assert!(history.state().can_redo);
        assert_eq!(history.redo().document, cropped);
        assert_eq!(history.redo().document, filtered);
    }
}
