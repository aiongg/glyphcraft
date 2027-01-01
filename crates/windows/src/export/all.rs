//! File › Export All: every open font again, each as the window Export wrote it last.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_kit::aside::Watch;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Value, json, plain};

use super::after::files;
use super::carry::{Done, Fonts, fonts_into};
use super::choices::Choices;
use super::problems::Checked;
use super::split::is_large;
use super::styles::{styles, variables};
use super::{Export, STOPPED};

/// What stops the export, said of a font.
fn of_font(title: &str, why: &str) -> EngineError {
    EngineError::BadParams { command: "file.exportAll".to_owned(), message: format!("“{title}”: {why}") }
}

/// The export of the font in front.
struct Again {
    title: String,
    folder: String,
    fonts: Fonts,
    made: usize,
}

/// What the window Export wrote of the font in front the last time.
fn again(session: &mut Session) -> Result<Again, EngineError> {
    let kept = session.query("file.exportSettings", &json!({}))?;
    let title = session.doc()?.title.clone();
    if session.is_away(session.doc()?.id) {
        return Err(of_font(&title, "a command is running on this font. Try again when it is done"));
    }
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
    let styles = styles(font);
    let Some(fonts) = window.written_fonts(font, &styles, &variable) else {
        return Err(of_font(&title, "nothing is ticked in File › Export"));
    };
    let made = window.count(&Checked::default(), &styles, &variable).map_or(0, |count| count.made);
    Ok(Again { title, folder, fonts, made })
}

/// Exports every open font, as work that writes all of its files or none. `count` is told how many files there will be. Gives what
/// to say.
pub(crate) fn export_all(session: &mut Session, count: impl FnOnce(usize)) -> Result<String, EngineError> {
    let mut all = Vec::new();
    for at in 0..session.documents().len() {
        session.set_active(at)?;
        all.push(again(session)?);
    }
    count(all.iter().map(|one| one.made).sum());
    let (mut from, mut left_out) = (HashMap::new(), None);
    for (at, Again { title, folder, fonts, .. }) in all.into_iter().enumerate() {
        session.set_active(at)?;
        let mut done = Done::default();
        fonts_into(session, &fonts, &folder, &mut done).map_err(|e| of_font(&title, &plain(&e)))?;
        for path in &done.paths {
            // Some file systems ignore case.
            if from.insert(path.to_string_lossy().to_lowercase(), at).is_some_and(|other| other != at) {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                return Err(of_font(&title, &format!("another open font also writes {name} into this folder")));
            }
        }
        left_out = left_out.or_else(|| done.said.into_iter().find(|one| one.left_out).map(|one| (one.about, one.words)));
    }
    let left_out = left_out.map(|(name, why)| format!(". Left out: {name}, {why}")).unwrap_or_default();
    Ok(format!("Exported {}{left_out}", files(from.len())))
}

/// The row Export All. The foot of the window says how far it is.
pub(crate) fn all(cx: &Cx<'_>) {
    let watch = Watch::new("Exporting", 0);
    let own = Arc::clone(&watch);
    cx.aside(
        &watch,
        move |session| export_all(session, |count| own.set_of(count)),
        |cx, said| {
            cx.say(match said {
                Ok(words) => words,
                Err(EngineError::Cancelled) => STOPPED.to_owned(),
                Err(e) => plain(&e),
            });
        },
    );
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::path::Path;

    use glyphcraft_kit::aside::Aside;
    use glyphcraft_kit::engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Path as Outline, PerAxis, Shape};

    use super::*;

    /// As the shell runs it: on a copy, and all files or none. `stop`: it is stopped in the last moment, when its files are in place.
    fn run(session: &mut Session, stop: bool) -> Result<String, EngineError> {
        let watch = Watch::new("Exporting", 0);
        let own = Arc::clone(&watch);
        let work = move |session: &mut Session| {
            let said = export_all(session, |count| own.set_of(count))?;
            assert!(!stop || own.stop());
            Ok(said)
        };
        let (run, _) = Aside::new(watch, work, |_, _| {}).split();
        let mut copy = session.for_export().unwrap();
        let ended = run.run(&mut copy);
        assert!(session.end_export(copy, ended.is_done()).is_none());
        ended.take()
    }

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
        // What is kept of it comes from the copy.
        let mut copy = session.for_export().unwrap();
        copy.execute("file.exportFonts", &fonts).unwrap();
        copy.execute("file.keepExportChoices", &json!({ "choices": choices })).unwrap();
        session.end_export(copy, true);
    }

    fn names(folder: &Path) -> Vec<String> {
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
        let written = names(&folder);
        assert_eq!(written.len(), 3, "{written:?}");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(run(&mut session, false).unwrap(), "Exported 3 files");
        assert_eq!(names(&folder), written);
        assert_eq!(session.active().unwrap().title, session.documents()[1].title);

        // A stop puts a file that was there back and leaves no other.
        for kept in [Some("before"), None] {
            std::fs::remove_dir_all(&folder).unwrap();
            let first = folder.join(&written[0]);
            if let Some(kept) = kept {
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(&first, kept).unwrap();
            }
            assert!(matches!(run(&mut session, true), Err(EngineError::Cancelled)));
            assert_eq!(std::fs::read_to_string(&first).ok().as_deref(), kept);
            assert_eq!(names(&folder).len(), usize::from(kept.is_some()));
        }
        std::fs::create_dir_all(&folder).unwrap();

        // One that was never exported, and one that would replace the files of another.
        std::fs::remove_dir_all(&folder).unwrap();
        open(&mut session, "Only");
        let said = plain(&run(&mut session, false).unwrap_err());
        assert!(said.contains("never exported") && names(&folder).is_empty(), "{said}");
        export(&mut session, &folder, false);
        std::fs::remove_dir_all(&folder).unwrap();
        let said = plain(&run(&mut session, false).unwrap_err());
        assert!(said.contains("another open font") && names(&folder).is_empty(), "{said}");
    }
}
