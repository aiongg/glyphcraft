//! Settings › User Settings › Edit as Text… (`dialog.settingsText`): every setting on a line of its own, with a comment
//! that says what it takes, also the settings that have no control in the Settings window. Save runs
//! `settings.importText`; one wrong line refuses the whole text and keeps the dialog open with the reason.

use glyphcraft_engine::Session;
use glyphcraft_engine::settings_text::export_text;
use serde_json::json;

use super::fields::Field;
use super::spec::{DialogSpec, Fields};

/// The dialog's id.
pub const ID: &str = "dialog.settingsText";
/// Longest text the field takes, in characters.
const MAX_TEXT: usize = 2_000_000;
/// Lines the field shows at once.
const LINES: usize = 24;

pub const SPECS: &[DialogSpec] = &[DialogSpec::new(ID, "Settings as Text", "settings.importText", Fields::Fixed(fields))
    .run_on_ok()
    .buttons("Save", "")
    .message("A setting whose line you delete keeps its value.")];

fn fields(session: &Session) -> Vec<Field> {
    let area = Field::text_area("text", "Settings", MAX_TEXT, LINES, "One setting per line, with a comment above it that says what it takes");
    vec![Field { default: json!(export_text(session.settings())), ..area }]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp};
    use crate::dialogs::form;

    /// The dialog opens on the current settings, saves an edited value, and refuses a wrong line with the text kept.
    #[test]
    fn an_edited_line_changes_the_setting_and_a_wrong_one_nothing() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let power = |app: &GlyphCraftApp| app.session.settings().get_bool("editing.powerNudge").unwrap();
        let on = power(&app);
        form::open_command(&mut app, &json!({"dialog": super::ID})).unwrap();
        let line = |on: bool| format!("\"editing.powerNudge\" = {on}\n");
        let text = super::export_text(app.session.settings());
        assert!(text.contains(&line(on)), "{text}");

        form::set(&mut app, "text", &json!("[settings]\n\"no.such.setting\" = 1\n")).unwrap();
        form::confirm(&mut app).unwrap_err();
        assert!(app.dialogs.open.is_some());
        form::set(&mut app, "text", &json!(text.replace(&line(on), &line(!on)))).unwrap();
        form::confirm(&mut app).unwrap();
        assert_eq!(power(&app), !on);
    }
}
