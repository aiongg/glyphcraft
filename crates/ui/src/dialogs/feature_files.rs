//! Feature files in and out.
//!
//! - File › Export › Export Features… (`dialog.exportFeatures`, `file.exportFeatures`): the font's feature code, or a
//!   master's kerning as feature code, into a `.fea` file. When the code includes files, the dialog asks
//!   whether their code goes in.
//! - File › Import › Kerning from Feature File… (`dialog.importKerning`, `metrics.importKerning`): the kerning of a
//!   feature file into one master, as one undo step.
//!
//! Export with no file asks the chooser for one.

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::features_io::includes_files;

use super::export::master_field;
use super::fields::Field;
use super::spec::{DialogSpec, Fields};

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new("dialog.exportFeatures", "Export Features", "file.exportFeatures", Fields::Fixed(export_fields))
        .run_on_ok()
        .buttons("Export", ""),
    DialogSpec::new("dialog.importKerning", "Import Kerning", "metrics.importKerning", Fields::Fixed(import_fields))
        .run_on_ok()
        .buttons("Import", "")
        .message("The kerning of the file replaces the kerning of the master."),
];

fn export_fields(session: &Session) -> Vec<Field> {
    let mut fields = vec![
        Field::choice(
            "format",
            "Contents",
            &[("fea", "Features, Classes and Prefixes"), ("fea-kern", "Kerning")],
            "fea",
            "The font's feature code as export compiles it, or the master's kerning written as feature code",
        ),
        master_field(session, "master", "Master", "The master whose values and kerning are written"),
        Field::save_file("path", "File", &["fea"], "The feature file (.fea) to write"),
    ];
    if includes_files(session) {
        let included = Field::choice(
            "includes",
            "Included files",
            &[("inline", "Put Their Code In"), ("keep", "Keep the Include Lines")],
            "inline",
            "With Keep the Include Lines the written file needs the included files beside it",
        );
        fields.insert(1, included);
    }
    fields
}

fn import_fields(session: &Session) -> Vec<Field> {
    vec![
        Field::open_file("path", "File", &["fea"], "The feature file (.fea) to read the kerning from"),
        master_field(session, "master", "Into Master", "The master the kerning goes into"),
        Field::bool("importKerningGroups", "Import Kerning Groups", true, "Make the file's glyph classes the kerning groups of their glyphs"),
    ]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp};
    use crate::dialogs::form;

    /// The export asks about included files only when there are any.
    #[test]
    fn the_export_asks_about_included_files() {
        let mut session = Session::with_document();
        let asks = |session: &Session| super::export_fields(session).iter().any(|field| field.key == "includes");
        assert!(!asks(&session));
        session.execute("font.features.addFeature", &json!({"tag": "liga", "code": "include(liga.fea);"})).unwrap();
        assert!(asks(&session));
    }

    /// Kerning written by the export dialog comes back through the import dialog as the same pairs.
    #[test]
    fn exported_kerning_is_imported_again() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-feature-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("kern.fea");
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.session.execute("kerning.setPair", &json!({"left": "A", "right": "V", "value": -40})).unwrap();
        let kerned = app.session.font().unwrap().kerning.clone();

        app.fire(CommandRef::new("file.exportFeatures"));
        form::set(&mut app, "format", &json!("fea-kern")).unwrap();
        form::set(&mut app, "path", &json!(file.to_string_lossy())).unwrap();
        form::confirm(&mut app).unwrap();

        app.session.execute("edit.undo", &json!({})).unwrap();
        assert!(app.session.font().unwrap().kerning != kerned, "the pair is gone");
        app.fire(CommandRef::new("metrics.importKerning"));
        form::set(&mut app, "path", &json!(file.to_string_lossy())).unwrap();
        form::confirm(&mut app).unwrap();
        assert!(app.session.font().unwrap().kerning == kerned, "the same pair");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
