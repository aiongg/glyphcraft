use glyphcraft_model::page_work::{At, ChangeKind, Chosen, LetterChange, LineWork, OutlineNumbers, OwnOutline, Pieces, Writing};
use glyphcraft_model::plist::Dict;
use glyphcraft_model::{KernContext, Layer, Path, ScanPage, Shape, Snippet, UserData};

use super::*;

/// A font with something in every file of the folder.
fn full() -> Font {
    let mut font = Font::new("Full");
    let master = font.masters[0].id.clone();
    for name in ["n.alt", "a_", "con", "f_i", "Fi"] {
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
    let page = |id: &str, file: &str, work: Option<PageWork>| ScanPage {
        id: id.into(),
        file: Some(file.into()),
        set: work.is_some().then(|| "2027-01-01".into()),
        resting: id == "page 1",
        work: work.map(Arc::new),
        ..ScanPage::default()
    };
    let plain = PageWork { angle: Some(2.0), ..PageWork::default() };
    font.scans = Arc::new(vec![page("Page 1", "a.png", Some(work())), page("page 1", "b.png", Some(plain)), page("plain", "c.png", None)]);
    font
}

/// A page with something in every part of its work.
fn work() -> PageWork {
    let line = |y: f64, typed: Option<&str>, read: Option<&str>| LineWork {
        x: 0.25,
        y,
        typed: typed.map(Into::into),
        read: read.map(Into::into),
        joined: typed.map(|_| vec![[1, 2], [4, 6]]),
    };
    let change = |change, to: Option<(f64, f64)>, name: Option<&str>| LetterChange {
        x: 0.5,
        y: 0.123456,
        change,
        to_x: to.map(|to| to.0),
        to_y: to.map(|to| to.1),
        name: name.map(Into::into),
        ink: None,
    };
    let ink = |own: &[[f64; 4]], beside: &[[f64; 4]]| Some(Pieces { own: own.to_vec(), beside: beside.to_vec() });
    let (one, other) = ([0.5, 0.123456, 0.01, 0.000001], [0.52, 0.12, 0.02, 0.03]);
    let mut work = PageWork {
        kind: Writing::Handwriting,
        script: Some("latin".into()),
        angle: Some(-1.5),
        invert: Some(true),
        threshold: Some(0.4),
        smallest_dot: Some(0.001),
        lines: vec![line(0.1, Some("ein \"Wort\""), None), line(0.2, None, Some("noch ſo"))],
        changes: vec![
            change(ChangeKind::Split, Some((0.51, 0.13)), None),
            LetterChange { ink: ink(&[], &[]), ..change(ChangeKind::LeaveOut, None, None) },
            LetterChange { ink: ink(&[one, other], &[]), ..change(ChangeKind::Name, None, Some("germandbls")) },
            LetterChange { ink: ink(&[one], &[other, one]), ..change(ChangeKind::JoinNext, None, None) },
        ],
        letters: vec![Chosen { name: "a".into(), average: false, examples: vec![At { x: 0.1, y: 0.1 }, At { x: 0.3, y: 0.1 }], nth: vec![4, 2] }],
        ..PageWork::default()
    };
    work.outlines.all = OutlineNumbers { tolerance: Some(8.0), ..OutlineNumbers::default() };
    work.outlines.not_in_turn = true;
    let nodes = [(0.0, 0.0), (100.0, 0.0), (50.0, 80.0)].map(|(x, y)| glyphcraft_model::Node::new(x, y, glyphcraft_model::NodeKind::Line));
    let shapes = vec![Shape::Path(Path::new(true, nodes.to_vec()))];
    work.outlines.own =
        vec![OwnOutline { name: "a".into(), example: Some(At { x: 0.1, y: 0.1 }), shapes, x_height: Some(500.0), ..OwnOutline::default() }];
    work
}

/// Red when damaged work on a page keeps a font from opening, is lost without a word, or takes other work with it.
#[test]
fn damaged_work_on_a_page_is_left_out_and_told() {
    let font = full();
    let files = write(&font, &Texts::default()).unwrap();
    let mut single = Vec::new();
    crate::write_to(&font, &mut single).unwrap();
    assert_eq!(crate::load_reporting(&single).unwrap(), (font.clone(), Vec::new()));
    let single: Value = serde_json::from_slice(&single).unwrap();
    let path = files.keys().find(|path| path.starts_with(SCANS) && String::from_utf8_lossy(&files[*path]).contains("latin")).unwrap();
    let good: Value = serde_json::from_slice(&files[path]).unwrap();

    let mut without = font;
    Arc::make_mut(&mut without.scans)[0].work = None;
    let far = json!([{"x": 1e9, "y": 0.5, "typed": "a"}]);
    let many = Value::Array(vec![json!({"x": 0.5, "y": 0.5}); glyphcraft_model::page_work::MAX_PAGE_ITEMS + 1]);
    let parts = [("lines", json!("a")), ("lines", far), ("lines", many), ("kind", json!("film")), ("threshold", json!(-3)), ("outlines", json!([1]))];
    // Ink of a repair: no numbers, too few of them, none, beside the page, without a size, too many boxes.
    let many = vec!["0.5 0.5 0.1 0.1"; glyphcraft_model::page_work::MAX_PIECES + 1].join(", ");
    let inks = ["a b c d", "0.5 0.5 0.1", "NaN 0.5 0.1 0.1", "9 0.5 0.1 0.1", "0.5 0.5 0 0.1", "0.5 0.5 0.1 0.1 |,", &many];
    let inks = inks.map(|ink| ("changes", json!([{"x": 0.5, "y": 0.5, "change": "split", "ink": ink}])));
    for (key, value) in parts.into_iter().chain(inks) {
        let mut work = good.clone();
        work[key] = value;
        let mut files = files.clone();
        files.insert(path.clone(), serde_json::to_vec(&work).unwrap());
        let (back, warnings, _) = read(&files, false).unwrap();
        assert!(back == without, "{key} in a folder");
        assert!(warnings.iter().any(|warning| warning.contains("Trace Pages")), "{key}: {warnings:?}");

        let mut file = single.clone();
        file["font"]["scans"][0]["work"] = work;
        let (back, warnings) = crate::load_reporting(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(back == without, "{key} in a single file");
        assert!(warnings.iter().any(|warning| warning.contains("Trace Pages")), "{key}: {warnings:?}");
    }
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
    let dir = std::env::temp_dir();
    let roots = crate::access::AutomationRoots::new(Some(&dir), Some(&dir)).unwrap();
    let why = crate::access::confine(roots.as_ref(), || crate::includes::check(&dir.join("no such font").join(MAIN), &files[MAIN])).unwrap_err();
    assert!(why.to_string().contains("include(/outside/x.fea)"), "{why}");
}

/// Red when earlier work on a page takes the place of later work, or a save deletes one of two files of a page.
#[test]
fn of_two_files_of_one_page_the_later_one_counts_and_both_stay() {
    let files = write(&full(), &Texts::default()).unwrap();
    let path = files.keys().find(|path| path.starts_with(SCANS)).unwrap().clone();
    let later = path.replace(".json", ".2.json");
    let mut both = files.clone();
    let mut work: Value = serde_json::from_slice(&files[&path]).unwrap();
    work["threshold"] = json!(0.25);
    both.insert(later.clone(), json_text(&work).into_bytes());
    let (font, warnings, _) = read(&both, false).unwrap();
    let id = work[PAGE_KEY].as_str().unwrap();
    let page = font.scans.iter().find(|page| page.id == id).unwrap();
    assert_eq!(page.work.as_ref().unwrap().threshold, Some(0.25));
    assert!(warnings.iter().any(|warning| warning.contains(&path)), "{warnings:?}");

    let scans = both.iter().filter(|(path, _)| path.starts_with(SCANS)).map(|(path, bytes)| (path.clone(), bytes.clone())).collect();
    let texts = Texts::default().with_work(&both[MAIN], &scans);
    let saved = write(&font, &texts).unwrap();
    assert!(!is_stale(&path, &texts) && !saved.contains_key(&path), "the earlier file stays as it is");
    assert_eq!(saved.get(&later), both.get(&later));
}

/// Red when new work on a page goes to a file before one that stays: that one would take its place once somebody repaired it.
#[test]
fn new_work_goes_after_every_file_of_its_page_that_stays() {
    let font = full();
    let files = write(&font, &Texts::default()).unwrap();
    let path = files.keys().find(|path| path.starts_with(SCANS)).unwrap().clone();
    let good = files[&path].clone();
    let other = String::from_utf8(good.clone()).unwrap().replace("\"lines\"", "\"lines\": 7, \"was\"").into_bytes();
    // One with the marks of a merge has no page to be read, and the other has one with lines that are none.
    for bad in [b"<<<<<<< ours\n{}".to_vec(), other] {
        let (second, fifth) = (path.replace(".json", ".2.json"), path.replace(".json", ".5.json"));
        let there: Files = [(path.clone(), good.clone()), (second.clone(), bad.clone()), (fifth.clone(), bad)].into();
        let texts = Texts::default().with_work(&files[MAIN], &there);
        let saved = write(&font, &texts).unwrap();
        assert_eq!(saved.get(&path.replace(".json", ".6.json")), Some(&good));
        assert!(!is_stale(&second, &texts) && !is_stale(&fifth, &texts) && is_stale(&path, &texts));
        let mut after = saved.clone();
        after.extend([(second, good.clone()), (fifth, good.clone())]);
        assert!(read(&after, false).unwrap().0 == font, "a repaired file is the earlier work");
    }
}
