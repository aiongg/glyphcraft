//! File › Export › Export Encoding File… (`dialog.exportEncodingFile`, `file.exportEncodingFile`) and Export Name List…
//! (`dialog.exportNamelist`, `font.exportNamelist`): the font's glyph names in the two text forms View › Filter by
//! Encoding File and Font › Rename Glyphs by Name List… read back. Export with no file asks the chooser for one. The
//! status line says how many glyphs were left out.

use glyphcraft_engine::Session;
use serde_json::{Map, Value};

use super::fields::Field;
use super::scope;
use super::spec::{DialogSpec, Fields, Shaped};

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new(
        "dialog.exportEncodingFile",
        "Export Encoding File",
        "file.exportEncodingFile",
        Fields::Shaped(Shaped { fields: encoding_fields, given: |_, given| Ok(given.clone()), params: encoding_params, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Export", "")
    .from_window(scope::from_window),
    DialogSpec::new("dialog.exportNamelist", "Export Name List", "font.exportNamelist", Fields::Fixed(list_fields)).run_on_ok().buttons("Export", ""),
];

/// Longest title of an encoding file, in characters.
const MAX_TITLE: usize = 256;

fn encoding_fields(_: &Session) -> Vec<Field> {
    vec![
        Field::text("name", "Title", MAX_TITLE, "The title in the file; empty: the family name"),
        scope::field(),
        Field::save_file("path", "File", &["enc", "txt"], "The encoding file to write: one glyph name and its slot per line"),
    ]
}

fn encoding_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(path) = values.get("path") {
        out.insert("path".into(), path.clone());
    }
    if let Some(name) = values.get("name").filter(|n| n.as_str().is_some_and(|n| !n.trim().is_empty())) {
        out.insert("name".into(), name.clone());
    }
    scope::apply(values, &mut out);
    out
}

fn list_fields(_: &Session) -> Vec<Field> {
    vec![
        Field::bool("unencoded", "Glyphs without a Code Point", false, "Also write the names of the glyphs that have no code point, one per line"),
        Field::save_file("path", "File", &["nam", "txt"], "The name list to write: one code point and its glyph name per line"),
    ]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use glyphcraft_window::tabs::TabAct;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp};
    use crate::dialogs::form;

    /// Each menu item's dialog writes its file; the encoding holds every glyph unless Selected Glyphs is on.
    #[test]
    fn the_dialogs_write_their_files() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-name-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("names.txt");
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.tab(TabAct::Glyph("B".into()));
        let mut written = |command: &str, field: &str, on: bool| {
            app.fire(CommandRef::new(command));
            form::set(&mut app, "path", &json!(file.to_string_lossy())).unwrap();
            form::set(&mut app, field, &json!(on)).unwrap();
            form::confirm(&mut app).unwrap();
            std::fs::read_to_string(&file).unwrap()
        };
        let all = written("file.exportEncodingFile", "selectedGlyphs", false);
        assert!(all.lines().any(|l| l.starts_with("A ")) && all.lines().any(|l| l.starts_with("B ")), "{all}");
        let one = written("file.exportEncodingFile", "selectedGlyphs", true);
        assert!(one.lines().any(|l| l == "B 0") && !one.lines().any(|l| l.starts_with("A ")), "{one}");
        assert!(written("font.exportNamelist", "unencoded", false).lines().any(|l| l == "0x0041 A"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
