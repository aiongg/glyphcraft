//! File › Export All: every open font again, each as the window Export wrote it last.

use std::collections::HashMap;

use glyphcraft_kit::engine::cmd::file_io::write_together;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Value, json, plain};

use super::Export;
use super::carry::{Done, fonts_into};
use super::choices::Choices;
use super::split::is_large;
use super::styles::{styles, variables};

/// What stops the export, said of a font.
fn of_font(title: &str, why: &str) -> EngineError {
    EngineError::BadParams { command: "file.exportAll".to_owned(), message: format!("“{title}”: {why}") }
}

/// Exports the font in front.
fn again(session: &mut Session) -> Result<Done, EngineError> {
    let kept = session.query("file.exportSettings", &json!({}))?;
    let title = session.doc()?.title.clone();
    let choices = Choices::read(&kept, Some(session.font()?));
    let exported = ["otf", "variable"].iter().any(|key| kept.get(key).is_some_and(Value::is_object));
    if !exported || choices.folder.trim().is_empty() {
        return Err(of_font(&title, "never exported. Use File › Export once, then Export All"));
    }
    let variable =
        if session.font()?.masters.len() < 2 { Vec::new() } else { variables(&session.query("font.instance.variableFontSettings", &json!({}))?) };
    let folder = choices.folder.clone();
    let font = session.font()?;
    let mut window = Export { without: choices.still_without(font), choices, ..Export::default() };
    if is_large(font) {
        let split = session.query("file.exportSplit", &window.split_params())?;
        window.files.count = split.get("files").and_then(Value::as_array).map_or(0, Vec::len);
    }
    let font = session.font()?;
    let Some(fonts) = window.written_fonts(font, &styles(font), &variable) else {
        return Err(of_font(&title, "nothing is ticked in File › Export"));
    };
    let mut done = Done::default();
    fonts_into(session, &fonts, &folder, &mut done).map_err(|e| of_font(&title, &plain(&e)))?;
    Ok(done)
}

/// Exports every open font, or none when one of them can't be. Gives what to say.
pub(crate) fn export_all(session: &mut Session) -> String {
    let Some(front) = session.active().and_then(|doc| session.position_of(doc.id)) else { return "No font is open".to_owned() };
    let count = session.documents().len();
    let result = write_together(|| {
        let (mut from, mut left_out) = (HashMap::new(), None);
        for at in 0..count {
            session.set_active(at)?;
            let title = session.doc()?.title.clone();
            let done = again(session)?;
            for path in &done.paths {
                // Some file systems ignore case.
                if from.insert(path.to_string_lossy().to_lowercase(), at).is_some_and(|other| other != at) {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    return Err(of_font(&title, &format!("another open font also writes {name} into this folder")));
                }
            }
            left_out = left_out.or_else(|| done.said.into_iter().find(|one| one.left_out).map(|one| (one.about, one.words)));
        }
        Ok((from.len(), left_out))
    });
    // The fonts are all still there: an export opens and closes none.
    let _ = session.set_active(front);
    match result {
        Ok((files, left_out)) => {
            let files = if files == 1 { "1 file".to_owned() } else { format!("{files} files") };
            let left_out = left_out.map(|(name, why)| format!(". Left out: {name}, {why}")).unwrap_or_default();
            format!("Exported {files}{left_out}")
        }
        Err(e) => plain(&e),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::path::Path;
    use std::sync::Arc;

    use glyphcraft_kit::engine::Session;
    use glyphcraft_kit::engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Path as Outline, PerAxis, Shape};
    use glyphcraft_kit::json;

    use super::export_all;

    fn open(session: &mut Session, family: &str) {
        let mut font = Font::new(family);
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        let masters = [("Light", 300.0), ("Bold", 700.0)];
        let master =
            |(name, at): (&str, f64)| Master { id: name.into(), name: name.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
        font.masters = Arc::new(masters.map(master).to_vec());
        let mut glyph = Glyph::new("n");
        glyph.unicodes = vec![0x6E];
        for (name, at) in masters {
            let mut layer = Layer::new(name, 500.0);
            layer.shapes = vec![Shape::Path(Outline::rect(50.0, 0.0, at / 2.0, 500.0))];
            glyph.layers.push(layer);
        }
        font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph)]);
        session.add_document(font, None).unwrap();
    }

    /// Exports the font in front, as the window does.
    fn export(session: &mut Session, folder: &Path, fixed: bool) {
        let choices = json!({ "static": fixed, "variable": true, "formats": ["ttf"], "variableFormats": ["ttf"], "folder": folder });
        let mut fonts = json!({ "variable": { "outlines": "truetype" }, "destination": folder });
        if fixed {
            fonts["static"] = json!([{ "outlines": "truetype" }]);
        }
        session.execute("file.exportFonts", &fonts).unwrap();
        session.execute("file.keepExportChoices", &json!({ "choices": choices })).unwrap();
    }

    fn files(folder: &Path) -> Vec<String> {
        let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<String> = all.map(|one| one.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn every_open_font_is_written_as_the_last_time_or_none() {
        let folder = std::env::temp_dir().join(format!("glyphcraft-export-all-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::new();
        for (family, fixed) in [("Both", true), ("Only", false)] {
            open(&mut session, family);
            export(&mut session, &folder, fixed);
        }
        let written = files(&folder);
        assert_eq!(written.len(), 3, "{written:?}");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(export_all(&mut session), "Exported 3 files");
        assert_eq!(files(&folder), written);
        assert_eq!(session.active().unwrap().title, session.documents()[1].title);

        // One that was never exported, and one that would replace the files of another.
        std::fs::remove_dir_all(&folder).unwrap();
        open(&mut session, "Only");
        let said = export_all(&mut session);
        assert!(said.contains("never exported") && files(&folder).is_empty(), "{said}");
        export(&mut session, &folder, false);
        std::fs::remove_dir_all(&folder).unwrap();
        let said = export_all(&mut session);
        assert!(said.contains("another open font") && files(&folder).is_empty(), "{said}");
    }
}
