//! `font.record.*`: values the font carries, in every format, and their rule for undo.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, Master, PerAxis};
use serde_json::{Value, json};

const KEY: &str = "com.glyphcraft.record";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-font-record-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn steps(s: &Session) -> usize {
    s.active().unwrap().history.undo.len()
}

fn value(s: &mut Session, name: &str) -> Value {
    run(s, "font.record.get", json!({ "name": name }))["value"].clone()
}

/// Light and Bold on a weight axis, with user data of another tool.
fn two_masters() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let bold = Master {
            id: "m02".into(),
            name: "Bold".into(),
            location: PerAxis::as_read(vec![900.0]),
            metric_values: masters[0].metric_values.clone(),
            ..Master::default()
        };
        masters.push(bold);
        for i in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(i).unwrap();
            let width = glyph.layers[0].width;
            glyph.layers.push(glyphcraft_model::Layer::new("m02", width));
        }
        Arc::make_mut(&mut font.info).user_data.0.insert("org.example.tool", glyphcraft_model::plist::Value::String("theirs".into()));
        Ok(())
    })
    .unwrap();
    s
}

/// The files under `path`, or `path` itself, whose text holds `what`.
fn files_with(path: &Path, what: &str, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            files_with(&entry.unwrap().path(), what, out);
        }
    } else if String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains(what) {
        out.push(path.to_path_buf());
    }
}

#[test]
fn every_source_format_gives_back_the_same_values_in_one_place() {
    let made = json!({
        "sets": [{"name": "A \"set\" \\ of\nmine\t", "letters": ["a", "é", "𝕏", "\u{85}\u{2028}\u{fffe}\u{1}"]}],
        "numbers": [0, -1, 0.1, 1e300, 12345678901234567u64], "other": [true, false, null, {}, [], "", "007", "1"],
    });
    let dir = temp("formats");
    for name in ["Font.glyphcraft", "Font.glyphs", "Font.glyphspackage", "Font.ufo", "Font.designspace"] {
        let mut s = if name.ends_with(".ufo") { Session::with_document() } else { two_masters() };
        let home = dir.join(name.replace('.', "-"));
        std::fs::create_dir_all(&home).unwrap();
        let path = home.join(name);
        run(&mut s, "file.saveAs", json!({ "path": path }));
        let mut found = Vec::new();
        files_with(&home, KEY, &mut found);
        assert!(found.is_empty(), "{name}: a font without a record gets none by a save");

        run(&mut s, "font.record.set", json!({ "name": "glyphs.sets", "value": made }));
        run(&mut s, "font.record.note", json!({ "name": "kern.seen", "value": "1f\tA\tV\n" }));
        run(&mut s, "file.save", json!({}));
        let mut back = Session::new();
        run(&mut back, "file.open", json!({ "path": path }));
        assert_eq!(value(&mut back, "glyphs.sets"), made, "{name}");
        assert_eq!(value(&mut back, "kern.seen"), "1f\tA\tV\n", "{name}");
        let mut found = Vec::new();
        files_with(&home, KEY, &mut found);
        assert_eq!(found.len(), 1, "{name}: {found:?}");

        // Taken out again, the file has no trace of it, and what another tool wrote is still there.
        for gone in ["glyphs.sets", "kern.seen"] {
            run(&mut back, "font.record.remove", json!({ "name": gone }));
        }
        run(&mut back, "file.save", json!({}));
        let mut found = Vec::new();
        files_with(&home, KEY, &mut found);
        assert!(found.is_empty(), "{name}: {found:?}");
        if !name.ends_with(".ufo") {
            files_with(&home, "org.example.tool", &mut found);
            assert_eq!(found.len(), 1, "{name}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_a_person_made_is_an_undo_step_and_the_same_value_is_none() {
    let mut s = Session::with_document();
    assert_eq!(run(&mut s, "font.record.set", json!({"name": "texts", "value": ["a", 1]}))["changed"], true);
    assert_eq!((steps(&s), s.doc().unwrap().modified()), (1, true));
    let font = Arc::clone(&s.doc().unwrap().font);
    assert_eq!(run(&mut s, "font.record.set", json!({"name": "texts", "value": ["a", 1]}))["changed"], false);
    assert!(Arc::ptr_eq(&font, &s.doc().unwrap().font));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((value(&mut s, "texts"), s.doc().unwrap().modified()), (Value::Null, false));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(value(&mut s, "texts"), json!(["a", 1]));
    assert_eq!(run(&mut s, "font.record.remove", json!({"name": "texts"}))["removed"], true);
    assert_eq!((steps(&s), value(&mut s, "texts")), (2, Value::Null));
    assert_eq!(run(&mut s, "font.record.remove", json!({"name": "texts"}))["removed"], false);
    assert_eq!(steps(&s), 2);
}

#[test]
fn a_note_is_no_undo_step_and_no_change_and_undo_leaves_it() {
    let mut s = Session::with_document();
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 610}));
    run(&mut s, "font.record.set", json!({"name": "texts", "value": "mine"}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "font.record.note", json!({"name": "seen", "value": 1}))["changed"], true);
    assert_eq!(steps(&s), 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((value(&mut s, "seen"), s.doc().unwrap().modified()), (json!(1), false), "back at the saved font, with the note");
    run(&mut s, "font.record.note", json!({"name": "seen", "value": 2}));
    assert!(!s.doc().unwrap().modified());
    run(&mut s, "edit.redo", json!({}));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!((value(&mut s, "seen"), value(&mut s, "texts")), (json!(2), json!("mine")));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layers[0].width, 610.0);

    // In a batch, the step of the other change holds the note on both sides.
    run(
        &mut s,
        "command.batch",
        json!({"label": "Both", "steps": [
            {"command": "spacing.setWidth", "params": {"glyphs": ["A"], "value": 620}},
            {"command": "font.record.note", "params": {"name": "seen", "value": 3}},
        ]}),
    );
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(value(&mut s, "seen"), 3);
    run(&mut s, "command.batch", json!({"label": "Note", "steps": [{"command": "font.record.note", "params": {"name": "seen", "value": 4}}]}));
    assert_eq!(steps(&s), 2, "a batch of notes is no step");

    // A name is of one kind, and a preview takes no notes.
    assert!(s.execute("font.record.note", &json!({"name": "texts", "value": 1})).is_err());
    s.begin("drag").unwrap();
    assert!(s.preview("font.record.note", &json!({"name": "seen", "value": 5})).is_err());
    s.cancel().unwrap();
    assert_eq!(value(&mut s, "seen"), 4);
}

/// What a host noted reaches a font that is not the active one, and one that is being previewed, whose cancel leaves it.
#[test]
fn a_host_notes_in_any_open_font_and_during_a_preview() {
    let held = |s: &Session, id: u64| {
        let doc = s.documents().iter().find(|doc| doc.id == id).unwrap();
        (glyphcraft_engine::font_record::get(&doc.font, "seen").map(|(_, value)| value), doc.modified(), doc.history.undo.len())
    };
    let mut s = Session::with_document();
    let first = s.active().unwrap().id;
    run(&mut s, "file.new", json!({}));
    let second = s.active().unwrap().id;
    assert!(s.note_in_document(first, "seen", &json!(1)).unwrap());
    assert!(!s.note_in_document(first, "seen", &json!(1)).unwrap(), "it is there already");
    assert_eq!((held(&s, first), held(&s, second)), ((Some(json!(1)), false, 0), (None, false, 0)));

    s.begin("drag").unwrap();
    s.preview("spacing.setWidth", &json!({"glyphs": ["A"], "value": 610})).unwrap();
    s.note_in_document(second, "seen", &json!(2)).unwrap();
    s.preview("spacing.setWidth", &json!({"glyphs": ["A"], "value": 620})).unwrap();
    assert_eq!(held(&s, second).0, Some(json!(2)), "the next preview starts from a font that has it");
    s.cancel().unwrap();
    assert_eq!(held(&s, second), (Some(json!(2)), false, 0));

    assert!(s.note_in_document(second, "seen", &Value::Null).is_err());
    assert!(s.note_in_document(u64::MAX, "seen", &json!(3)).is_err(), "no such font is open");
}

#[test]
fn a_note_waiting_for_the_next_save_is_no_change_of_the_file() {
    let dir = temp("waiting");
    let path = dir.join("Font.glyphcraft");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    run(&mut s, "font.record.note", json!({"name": "seen", "value": 1}));
    let review = run(&mut s, "file.reviewExternalChanges", json!({}));
    assert_eq!((review["changed"].clone(), review["saveNeedsForce"].clone()), (json!(false), json!(false)), "{review}");
    assert!(!s.doc().unwrap().modified());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn values_over_the_limits_change_nothing() {
    let mut s = Session::with_document();
    let mut deep = json!(1);
    for _ in 0..20 {
        deep = json!([deep]);
    }
    let long = "n".repeat(65);
    for (name, value) in [
        ("texts", json!("x".repeat(256 * 1024))),
        ("texts", json!(vec![0; 50_000])),
        ("texts", deep),
        ("texts", Value::Null),
        ("", json!(1)),
        ("a b", json!(1)),
        (long.as_str(), json!(1)),
    ] {
        for id in ["font.record.set", "font.record.note"] {
            assert!(s.execute(id, &json!({"name": name, "value": value})).is_err());
        }
    }
    assert!(!s.doc().unwrap().modified());
    assert_eq!(run(&mut s, "font.record.list", json!({}))["values"], json!([]));
}
