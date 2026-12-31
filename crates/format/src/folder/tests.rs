use glyphcraft_model::plist::Dict;
use glyphcraft_model::{KernContext, Layer, Snippet, UserData};

use super::*;

/// A font with something in every file of the folder.
fn full() -> Font {
    let mut font = Font::new("Full");
    let master = font.masters[0].id.clone();
    for name in ["n", "n.alt", "a_", "con", "f_i", "Fi"] {
        let mut glyph = Glyph::new(name);
        glyph.layers.push(Layer::new(master.clone(), 500.0));
        font.glyphs.push(glyph);
    }
    {
        let mut n = font.glyph_mut("n").unwrap();
        n.info.last_change = Some("2026-12-31 12:00:00 +0000".into());
        n.info.note = "two\nlines".into();
        n.layers[0].info.visible = true;
        let mut data = Dict::new();
        data.insert("program", Plist::String("PUSHB[ ]\n1 2\n\"x\"".into()));
        n.layers[0].info.user_data = UserData(data);
    }
    Arc::make_mut(&mut font.masters)[0].visible = true;
    let kerning = Arc::make_mut(&mut font.kerning);
    kerning.ltr.set(&master, "T", "n", -24.5);
    kerning.ltr.set("gone", "T", "a_", 3.0);
    kerning.vertical.set(&master, "n", "n", 1.0);
    kerning.context.push(KernContext { context: "A V | T".into(), values: vec![(master, -12.5)] });
    let features = Arc::make_mut(&mut font.features);
    let code = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Default::default() };
    features.features = vec![code("liga", "sub f i by f_i;\n\n"), code("liga", "one"), code("Liga", ""), code("ss01", "a\r\nb")];
    features.classes = vec![code("Uppercase", "A\nB")];
    font.note = "Note\n".into();
    font.display_strings = Arc::new(vec!["nn\nAA".into()]);
    Arc::make_mut(&mut font.info).user_data.0.insert(TABS_KEY, Plist::String("{}".into()));
    for path in ["images/a.png", "Images/A.png", "../out", "/root", "C:\\x", "nul.txt", "a/b", "a"] {
        Arc::make_mut(&mut font.files).0.insert(path.into(), Arc::from(path.as_bytes()));
    }
    font
}

/// Red when a part of the font is written to no file, or read from none.
#[test]
fn a_font_comes_back_from_its_folder() {
    let font = full();
    let files = write(&font, &Texts::default()).unwrap();
    let (back, warnings, newer) = read(&files, false).unwrap();
    assert_eq!((warnings, newer), (Vec::new(), None));
    assert_eq!(back, font);
    assert_eq!(write(&back, &Texts::default()).unwrap(), files, "a second save changes no file");
    for path in files.keys() {
        assert!(reads(path) && !path.contains(".."), "{path}");
    }
    // Without what Git does not have, nothing of the font is missing.
    let mut cloned = files.clone();
    cloned.remove(VIEW);
    let (clone, warnings, _) = read(&cloned, false).unwrap();
    assert_eq!((warnings, clone.glyphs.len(), &clone.kerning), (Vec::new(), font.glyphs.len(), &font.kerning));
}

/// Red when one glyph would take the file of another, on a disk that takes capitals and small letters for the same.
#[test]
fn every_glyph_has_a_file_of_its_own() {
    let names =
        ["A", "a_", "a", "Fi", "f_i", ".notdef", "_notdef", "CON", "con", "aux.alt", "com1", "a/b", "a:b", "e\u{301}", "\u{e9}", "../../x", "σ", "ς"];
    let files = glyph_files(&names);
    let folded: HashSet<String> = files.iter().map(|file| file.to_uppercase()).collect();
    assert_eq!(folded.len(), names.len(), "{files:?}");
    assert_eq!((files[0].as_str(), files[2].as_str(), files[8].as_str(), files[9].as_str()), ("A_", "a", "con_", "aux_.alt"));
    assert!(files.iter().all(|file| !file.contains(['/', '\\', ':']) && !file.starts_with('.')), "{files:?}");
    // The other glyphs of the font do not count.
    assert_eq!(glyph_files(&["a"]), ["a"]);
}

/// Red when a damaged folder opens as if it were whole, or stops the app.
#[test]
fn a_damaged_folder_says_what_is_wrong() {
    let files = write(&full(), &Texts::default()).unwrap();
    let with = |path: &str, bytes: Option<&[u8]>| {
        let mut files = files.clone();
        match bytes {
            Some(bytes) => files.insert(path.into(), bytes.to_vec()),
            None => files.remove(path),
        };
        read(&files, false)
    };
    for path in ["glyphs/n.json", "kerning/gone.json", "features/liga.fea", ORDER, NOTES, "files/Images/A.png"] {
        assert!(files.contains_key(path), "{path}");
        let (_, warnings, _) = with(path, None).unwrap();
        assert!(warnings.iter().any(|w| w.contains("not complete")), "{path}: {warnings:?}");
    }
    // What a save leaves that was stopped before it removed the files the font no longer has.
    let copy = files["glyphs/n.json"].clone();
    let (font, warnings, _) = with("glyphs/copy.json", Some(&copy)).unwrap();
    assert_eq!(font, full());
    assert!(warnings.iter().any(|w| w.contains("glyphs/copy.json")), "{warnings:?}");
    let old = String::from_utf8(copy).unwrap().replacen("\"n\"", "\"old\"", 1);
    let (font, warnings, _) = with("glyphs/old.json", Some(old.as_bytes())).unwrap();
    assert_eq!(font.glyphs.iter().last().map(|glyph| glyph.name.as_str()), Some("old"));
    assert!(warnings.iter().any(|w| w.contains("`old`")), "{warnings:?}");
    let conflict = b"{\n<<<<<<< ours\n\"name\": 1\n=======\n>>>>>>> theirs\n}";
    assert!(with("glyphs/n.json", Some(conflict)).unwrap_err().to_string().contains("merge conflict"));
    assert!(with(VIEW, Some(b"<<<<<<< ")).is_ok(), "the view is no part of the font");
    assert!(crate::load(&files[MAIN]).is_err(), "the main file alone is no font");
    for path in files.keys() {
        let _ = with(path, Some(b"\xff\x00{["));
        let _ = with(path, Some(b"{}"));
    }
}

/// Red when a file of the user is taken for one the font no longer has.
#[test]
fn a_save_removes_only_files_of_the_font() {
    let files = write(&full(), &Texts::default()).unwrap();
    let there = files.keys().filter(|path| path.starts_with(KERNING) || path.starts_with(FEATURES)).cloned();
    let texts = Texts::new(&files[MAIN], there.chain(["features/common.fea".into()]).collect());
    let named = &texts.own;
    assert!(named.contains("features/liga.fea") && named.contains("features/liga.2.fea") && named.contains("kerning/gone.json"), "{named:?}");
    for path in ["features/liga.fea", "glyphs/old.json", NOTES, "files/images/a.png"] {
        assert!(is_stale(path, &texts), "{path}");
    }
    for path in ["features/common.fea", "README.md", ".gitignore", ".git/config", "images/scan.png", "glyphs/.x.json", MAIN] {
        assert!(!is_stale(path, &texts), "{path}");
    }
}

/// Red when a save writes over a file the user put into the folder.
#[test]
fn a_file_of_the_user_keeps_its_name() {
    let font = full();
    let first = write(&font, &Texts::default()).unwrap();
    let there = ["features/Liga.fea", "features/@Uppercase.fea", "kerning/GONE.json"].map(String::from);
    let files = write(&font, &Texts::new(b"", there.into())).unwrap();
    for path in ["features/liga.fea", "features/@Uppercase.fea", "kerning/gone.json"] {
        assert!(first.contains_key(path) && !files.contains_key(path), "{path}");
    }
    assert_eq!(read(&files, false).unwrap().0, font);
}

/// Red when the kerning or the code of a font is gone because a disk or Git spells the name of its file otherwise.
#[test]
fn a_file_is_found_by_another_spelling() {
    let font = full();
    let mut files = write(&font, &Texts::default()).unwrap();
    for (path, there) in [("features/liga.fea", "features/LIGA.fea"), ("kerning/gone.json", "kerning/Gone.json")] {
        let bytes = files.remove(path).unwrap();
        files.insert(there.into(), bytes);
    }
    let (back, warnings, _) = read(&files, false).unwrap();
    assert_eq!((back, warnings), (font.clone(), Vec::new()));
    // They are the font's, so that a save removes them on a disk where they are other files than those it writes.
    let texts = Texts::new(&files[MAIN], files.keys().filter(|path| path.starts_with(KERNING) || path.starts_with(FEATURES)).cloned().collect());
    assert!(is_stale("features/LIGA.fea", &texts) && is_stale("kerning/Gone.json", &texts));
    // They keep the name they have.
    let again = write(&font, &texts).unwrap();
    assert!(again.contains_key("features/LIGA.fea") && !again.contains_key("features/liga.fea"));
    // An editor's mark or a key of a newer version changes nothing in whose they are.
    let main = String::from_utf8(files[MAIN].clone()).unwrap().replacen("\"features\": {", "\"features\": {\"new\": 1, ", 1);
    let there = [String::from("features/LIGA.fea")];
    assert!(is_stale("features/LIGA.fea", &Texts::new(format!("\u{feff}{main}").as_bytes(), there.into())));
    // What the reader does not take holds none of the font's code.
    let there = [String::from("features/liga.FEA")];
    let files = write(&font, &Texts::new(&files[MAIN], there.into())).unwrap();
    assert!(files.keys().all(|path| reads(path)) && !files.contains_key("features/liga.fea"));
    // One file does not stand for two.
    let two = Spelled::new(["features/mark.fea"].into_iter());
    let meant = two.meant(&["features/Mark.fea".into(), "features/mark.fea".into()]);
    assert_eq!(meant.into_iter().collect::<Vec<_>>(), [("features/mark.fea".to_string(), "features/mark.fea")]);
}

/// Red when an agent gets a file from outside its folders into the font because the main file has the statement in lines.
#[test]
fn the_texts_of_the_main_file_are_read_whole() {
    let mut font = full();
    Arc::make_mut(&mut font.features).features[3].code = "a\r\ninclude(\n/outside/x.fea)".into();
    let files = write(&font, &Texts::default()).unwrap();
    assert!(strings(&files[MAIN]).unwrap().unwrap().contains(&font.features.features[3].code));
    assert!(strings(&files["glyphs/n.json"]).is_none());
}
