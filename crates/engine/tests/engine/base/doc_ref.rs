//! `doc_ref` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine::Session;
use glyphcraft_engine_base::doc_ref::*;
use glyphcraft_engine_base::macros::text::parse_line;
use serde_json::Value;

use glyphcraft_model::Font;
use serde_json::json;

/// Two fonts of one title from two files, and one never saved.
fn session() -> Session {
    let mut s = Session::new();
    s.add_document(Font::new("One"), Some("/fonts/a/Brand.glyphcraft".into())).unwrap();
    s.add_document(Font::new("Two"), Some("/fonts/b/Brand.glyphcraft".into())).unwrap();
    s.add_document(Font::new("Three"), None).unwrap();
    s
}

#[test]
fn a_name_finds_the_one_font_that_has_it() {
    let s = session();
    let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
    for (value, wanted) in [
        (json!(of(ids[1])), ids[1]),
        (json!(1), ids[1]),
        (json!(1.0), ids[1]),
        (json!("/fonts/b/Brand.glyphcraft"), ids[1]),
        (json!("/fonts/./b/Brand.glyphcraft"), ids[1]),
        (json!("Untitled"), ids[2]),
    ] {
        assert_eq!(find(&s, &value), Ok(wanted), "{value}");
    }
    let two = find(&s, &json!("Brand")).unwrap_err();
    for part in [of(ids[0]), of(ids[1]), "/fonts/a/".into(), "/fonts/b/".into()] {
        assert!(two.contains(&part), "{two}");
    }
    for nothing in [json!("Other"), json!(3), json!(-1), json!(0.5), json!(null), json!("document:"), json!("document:+1")] {
        assert!(find(&s, &nothing).is_err(), "{nothing}");
    }
    assert_eq!(find_text(&s, "/fonts/c.ttf"), Ok(None), "it may be a file");
}

#[test]
fn a_reference_means_its_font_or_none() {
    let mut s = session();
    let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
    s.set_active(0).unwrap();
    s.execute("file.close", &json!({"discard": true})).unwrap();
    assert_eq!(find(&s, &json!(of(ids[1]))), Ok(ids[1]));
    assert_eq!(find(&s, &json!("Brand")), Ok(ids[1]), "one font has the title now");
    assert!(find(&s, &json!(of(ids[0]))).unwrap_err().contains("closed"));
    assert!(find_text(&s, &of(ids[0])).is_err(), "it is no file name");
}

#[test]
fn no_two_choices_look_the_same() {
    let mut s = session();
    s.add_document(Font::new("Four"), Some("/fonts/b/Brand.glyphcraft".into())).unwrap();
    s.add_document(Font::new("Five"), Some("/fonts/Untitled.glyphcraft".into())).unwrap();
    let labels: Vec<String> = choices(&s, |_| true).into_iter().map(|(_, label)| label).collect();
    assert_eq!(
        labels,
        ["/fonts/a/Brand.glyphcraft", "/fonts/b/Brand.glyphcraft", "Untitled", "/fonts/b/Brand.glyphcraft (2)", "/fonts/Untitled.glyphcraft"]
    );
    assert_eq!(choices(&s, |d| d.path.is_none()), [(of(s.documents()[2].id), "Untitled".to_string())]);
}

#[test]
fn what_outlives_the_session_names_the_font() {
    let s = session();
    let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
    let (b, untitled) = (of(ids[1]), of(ids[2]));
    let kept = |command: &str, params: Value| lasting(s.documents(), command, &params).into_owned();
    assert_eq!(
        kept("font.mergeFontsToMasters", json!({"fonts": [b, untitled, "document:99"], "family": b})),
        json!({"fonts": ["/fonts/b/Brand.glyphcraft", "Untitled", "document:closed"], "family": b}),
        "a family name is no font"
    );
    let nested = json!({"steps": [
        {"command": "compareFonts.useLeft", "params": {"left": {"document": b}, "right": {"document": 0}}},
        {"command": "font.overlayFonts", "params": {"layers": [{"font": untitled}, {"font": 1}]}},
    ]});
    assert_eq!(
        kept("command.batch", nested),
        json!({"steps": [
            {"command": "compareFonts.useLeft", "params": {"left": {"document": "/fonts/b/Brand.glyphcraft"}, "right": {"document": 0}}},
            {"command": "font.overlayFonts", "params": {"layers": [{"font": "Untitled"}, {"font": 1}]}},
        ]})
    );
}

#[test]
fn scripts_name_the_font_wherever_it_stands() {
    let s = session();
    let (b, untitled) = (of(s.documents()[1].id), of(s.documents()[2].id));
    let path = "/fonts/b/Brand.glyphcraft";
    let kept = |command: &str, params: Value| lasting(s.documents(), command, &params).into_owned();
    let step = |font: &str| json!({"command": "path.assignBackground", "params": {"font": font, "note": b}});
    for (command, key) in [("script.runActionSet", "set"), ("script.saveActionSet", "steps")] {
        assert_eq!(kept(command, json!({key: [step(&b)]})), json!({key: [step(path)]}), "{command}: a note is no font");
    }
    assert_eq!(
        kept("script.run", json!({"macro": {"steps": [step(&untitled)]}, "args": {"fonts": [b, "document:99"], "n": 1}})),
        json!({"macro": {"steps": [step("Untitled")]}, "args": {"fonts": [path, "document:closed"], "n": 1}})
    );
    let text = format!("path.assignBackground {{\"font\": \"{b}\"}}\npath.assignBackground font={b} glyph=a\n# {PREFIX} {b}x");
    let named = format!(
        "path.assignBackground {{\"font\":\"{path}\"}}\npath.assignBackground {{\"font\":\"{path}\",\"glyph\":\"a\"}}\n# {PREFIX} document:closedx"
    );
    assert_eq!(kept("script.runText", json!({ "text": text })), json!({ "text": named }));
}

#[test]
fn macro_text_names_the_font_however_a_line_quotes_it() {
    let mut s = session();
    let path = r#"/fonts/Rosa's "new" fonts/A \ B.glyphcraft"#;
    let id = s.add_document(Font::new("Four"), Some(path.into())).map(|_| s.documents().last().unwrap().id).unwrap();
    let lines: Vec<String> = [
            r#"path.assignBackground {"font": "REF", "glyphs": ["A"]}"#,
            r#"path.assignBackground {"font": "document\u003aID"}"#,
            r#"path.assignBackground font=REF glyphs='["A"]'"#,
            r#"path.assignBackground font='REF'"#,
            r#"path.assignBackground font="REF""#,
            r#"path.assignBackground font='"REF"'"#,
            r#"path.assignBackground font=docu"ment:ID""#,
            "",
            r#"run --cmd path.assignBackground --params '{"font": "REF"}'"#,
            r#"run --cmd path.assignBackground --params "{\"font\": \"REF\"}""#,
            r#"glyphcraft-cli run --cmd path.assignBackground --params '{"font":"REF"}' --cmd glyph.newGlyph --cmd path.assignBackground --params '{"font":"REF"}'"#,
            r#"font.overlayFonts {"layers": [{"font": "REF"}, {"font": "Untitled"}]}"#,
            r#"command.batch {"steps": [{"command": "path.assignBackground", "params": {"font": "REF"}}]}"#,
        ]
        .iter()
        .map(|line| line.replace("REF", &of(id)).replace("ID", &id.to_string()))
        .collect();
    for end in ["\n", "\r\n"] {
        let kept = lasting(s.documents(), "script.runText", &json!({ "text": lines.join(end) })).into_owned();
        let kept: Vec<&str> = kept["text"].as_str().unwrap().split(end).collect();
        assert_eq!(kept.len(), lines.len());
        for (line, kept) in lines.iter().zip(kept) {
            let mut wanted = parse_line(line).unwrap();
            for step in &mut wanted {
                for at in ["/font", "/layers/0/font", "/steps/0/params/font"] {
                    if let Some(font) = step.params.pointer_mut(at) {
                        *font = json!(path);
                    }
                }
            }
            assert_eq!(parse_line(kept).unwrap(), wanted, "{line}\n{kept}");
        }
    }
    // An id given as a number is left out, as in a batch: the step was for the active font.
    let numbered = json!({"text": format!("font.features.setCode name=liga document={id}\nfile.save {{\"document\":{id}}}")});
    let kept = lasting(s.documents(), "script.runText", &numbered).into_owned();
    assert_eq!(kept, json!({"text": "font.features.setCode {\"name\":\"liga\"}\nfile.save"}));
    for unread in ["path.assignBackground font='REF", r#"path.assignBackground {"font": "REF""#] {
        let text = json!({ "text": unread.replace("REF", &of(id)) });
        let kept = lasting(s.documents(), "script.runText", &text).into_owned();
        assert_eq!(kept, json!({ "text": unread.replace("REF", "document:closed") }));
    }
}

/// Whatever way a font is named, a dialog holds its reference; words, empty values and other parameters stay.
#[test]
fn a_dialog_holds_references() {
    let s = session();
    let ids: Vec<u64> = s.documents().iter().map(|d| d.id).collect();
    let settled = |command: &str, params: Value| {
        let mut params = params.as_object().unwrap().clone();
        settle(&s, command, &mut params).map(|()| Value::Object(params))
    };
    assert_eq!(
        settled("font.mergeFontsToMasters", json!({"fonts": [0, "/fonts/b/Brand.glyphcraft", "Untitled", of(ids[1])], "family": "Untitled"})),
        Ok(json!({"fonts": [of(ids[0]), of(ids[1]), of(ids[2]), of(ids[1])], "family": "Untitled"}))
    );
    assert_eq!(
        settled("font.overlayFonts", json!({"layers": [{"font": 1, "scale": 2}, {"scale": 1}, 7]})),
        Ok(json!({"layers": [{"font": of(ids[1]), "scale": 2}, {"scale": 1}, 7]}))
    );
    for kept in [json!({"insert": "blank"}), json!({"insert": ""}), json!({"insert": null}), json!({"name": "Untitled"})] {
        assert_eq!(settled("cid.editSubfonts", kept.clone()), Ok(kept));
    }
    let two = settled("font.interpolateFonts", json!({"a": "Untitled", "b": "Brand"})).unwrap_err();
    assert!(two.starts_with("`b`: ") && two.contains(&of(ids[0])) && two.contains(&of(ids[1])), "{two}");
}

/// The table names commands and parameters that exist.
#[test]
fn every_place_is_a_documented_parameter() {
    for (command, places) in PARAMS {
        let start = command.trim_end_matches('*');
        let mut specs = glyphcraft_engine::cmd::command_specs()
            .iter()
            .filter(|c| if start == *command { c.id == start } else { c.id.starts_with(start) })
            .peekable();
        assert!(specs.peek().is_some(), "{command}");
        for spec in specs {
            for key in places.iter().flat_map(|p| p.split('.')).map(|k| k.trim_end_matches("[]")) {
                assert!(spec.params.contains(key), "{}: {key}", spec.id);
            }
        }
    }
}
