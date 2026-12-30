//! The shared value editor and parameter-button input. Values and their
//! effects live in core (`Controller` field methods).
use super::*;

impl App {
    pub fn apply_editor(&mut self) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        if let Err(error) = self.commit_field_text(editor.field, &editor.text) {
            self.editor = Some(Editor {
                field: editor.field,
                text: editor.text,
                error: Some(error.clone()),
                replace: false,
            });
            self.status(error, true);
        }
    }

    /// Commit a value entered in a native editor and refresh dependent state.
    pub fn commit_field_text(&mut self, field: Field, text: &str) -> Result<(), String> {
        self.set_field_text(field, text)?;
        self.after_field_change(field);
        self.invalidate();
        Ok(())
    }

    /// Step a field from a native control's scroll wheel event.
    pub fn scroll_field(&mut self, field: Field, delta: i32) {
        if self.editor.is_some() || !self.field_enabled(field) {
            return;
        }
        let notches = self.wheel.steps(
            crate::framework::Scroll {
                units: delta.into(),
                ..Default::default()
            },
            false,
        );
        if notches == 0 {
            return;
        }
        let direction = if matches!(field.kind(), FieldKind::Select(_)) {
            -notches.signum()
        } else {
            notches.signum()
        };
        self.adjust_field(field, direction);
        self.invalidate();
    }

    pub fn set_field_text(&mut self, field: Field, text: &str) -> Result<(), String> {
        self.core.set_field_text(field, text)
    }

    pub fn after_field_change(&mut self, field: Field) {
        self.run(|core| core.after_field_change(field));
    }

    pub fn field_number(&self, field: Field) -> f64 {
        self.core.field_number(field)
    }

    pub fn field_text(&self, field: Field) -> String {
        self.core.field_text(field)
    }

    pub fn field_active(&self, field: Field) -> bool {
        self.core.field_bool(field)
            || (chromink_core::params::FILTER_FIELDS.contains(&field)
                && self.core.filter_field_value(field) > 0.0)
    }

    pub fn field_enabled(&self, field: Field) -> bool {
        self.core.field_enabled(field)
    }

    pub fn reset_field(&mut self, field: Field) {
        self.run(|core| core.reset_field(field));
    }

    pub fn adjust_field(&mut self, field: Field, direction: i32) {
        self.run(|core| core.adjust_field(field, direction));
    }

    pub fn set_filter(&mut self, index: usize, value: f64) {
        self.core.set_filter(index, value);
    }

    pub fn click_field(&mut self, field: Field) {
        match field.kind() {
            FieldKind::Select(_) | FieldKind::Toggle => self.adjust_field(field, 1),
            FieldKind::Number | FieldKind::Text => {
                if let Some(editor) = self.open_editor(field) {
                    self.editor = Some(editor);
                    self.invalidate();
                }
            }
        }
    }

    pub fn open_editor(&mut self, field: Field) -> Option<Editor> {
        let text = match field {
            Field::ExportSuffix => self.core.export.suffix.clone(),
            Field::ExportScale => trim_number(self.core.export.scale),
            _ => trim_number(self.field_number(field)),
        };
        Some(Editor {
            field,
            text,
            error: None,
            replace: true,
        })
    }
}
