//! Save As leaves every file of the original as it is: a designspace saved under another name gets UFOs of its own.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

type Tree = BTreeMap<PathBuf, Vec<u8>>;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-save-as-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every file under `dir`, but not through links.
fn tree(dir: &Path) -> Tree {
    let mut out = Tree::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            out.extend(tree(&entry.path()));
        } else if kind.is_file() {
            out.insert(entry.path(), std::fs::read(entry.path()).unwrap());
        }
    }
    out
}

/// The files of `before` are all there with the same bytes.
fn unchanged(before: &Tree, dir: &Path, what: &str) {
    let now = tree(dir);
    let changed: Vec<_> = before.iter().filter(|(path, bytes)| now.get(*path) != Some(*bytes)).map(|(path, _)| path).collect();
    assert!(changed.is_empty(), "{what}: {changed:?}");
}

/// `Duo.designspace` in `dir` with the UFOs `TestSans-Regular.ufo`, which holds another program's file, and
/// `TestSans-Bold.ufo`.
fn duo(dir: &Path) -> PathBuf {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Test Sans"}));
    run(&mut s, "font.axes.add", json!({"name": "Weight", "value": 0}));
    run(&mut s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 700}}));
    let path = dir.join("Duo.designspace");
    run(&mut s, "file.saveAs", json!({"path": path}));
    std::fs::create_dir_all(dir.join("TestSans-Regular.ufo/data")).unwrap();
    std::fs::write(dir.join("TestSans-Regular.ufo/data/com.example.note.txt"), "kept").unwrap();
    path
}

fn open(path: &Path) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    s
}

/// The width of `A` in the first master.
fn width(s: &Session) -> f64 {
    s.font().unwrap().glyph("A").unwrap().layers[0].width
}

fn set_width(s: &mut Session, value: u32) {
    run(s, "spacing.setWidth", json!({"glyphs": ["A"], "value": value}));
}

/// The UFOs the designspace at `path` names.
fn ufos(path: &Path) -> Vec<String> {
    let mut names = glyphcraft_io_ufo::designspace::ufo_paths(&std::fs::read_to_string(path).unwrap()).unwrap();
    names.sort();
    names
}

fn edit_text(path: &Path, edit: impl Fn(String) -> String) {
    std::fs::write(path, edit(std::fs::read_to_string(path).unwrap())).unwrap();
}

/// Moves the font into `src` and its UFOs into `masters`, beside it.
fn above(dir: &Path) {
    for folder in ["src", "masters", "other"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    for ufo in ["TestSans-Regular.ufo", "TestSans-Bold.ufo"] {
        std::fs::rename(dir.join(ufo), dir.join("masters").join(ufo)).unwrap();
    }
    std::fs::rename(dir.join("Duo.designspace"), dir.join("src/Duo.designspace")).unwrap();
    edit_text(&dir.join("src/Duo.designspace"), |text| text.replace("filename=\"TestSans-", "filename=\"../masters/TestSans-"));
}

/// Where the files lie, what the copy is called, and the UFOs it gets.
struct Case {
    what: &'static str,
    lay_out: fn(&Path),
    original: &'static str,
    copy: &'static str,
    ufos: [&'static str; 2],
}

#[test]
fn a_copy_shares_no_ufo_with_the_original() {
    let cases = [
        Case {
            what: "in the same folder",
            lay_out: |_| {},
            original: "Duo.designspace",
            copy: "My Copy.designspace",
            ufos: ["MyCopy-Bold.ufo", "MyCopy-Regular.ufo"],
        },
        Case {
            what: "UFOs in a folder of their own",
            lay_out: |dir| {
                std::fs::create_dir_all(dir.join("masters")).unwrap();
                for ufo in ["TestSans-Regular.ufo", "TestSans-Bold.ufo"] {
                    std::fs::rename(dir.join(ufo), dir.join("masters").join(ufo)).unwrap();
                }
                edit_text(&dir.join("Duo.designspace"), |text| text.replace("filename=\"TestSans-", "filename=\"masters/TestSans-"));
            },
            original: "Duo.designspace",
            copy: "Copy.designspace",
            ufos: ["masters/Copy-Bold.ufo", "masters/Copy-Regular.ufo"],
        },
        Case {
            what: "UFOs outside the folder",
            lay_out: above,
            original: "src/Duo.designspace",
            copy: "src/Copy.designspace",
            ufos: ["../masters/Copy-Bold.ufo", "../masters/Copy-Regular.ufo"],
        },
        Case {
            what: "UFOs outside the folder, and the copy in another folder that reaches the same",
            lay_out: above,
            original: "src/Duo.designspace",
            copy: "other/Copy.designspace",
            ufos: ["../masters/Copy-Bold.ufo", "../masters/Copy-Regular.ufo"],
        },
        Case {
            what: "another font's UFO has the new name",
            lay_out: |dir| {
                std::fs::create_dir_all(dir.join("Copy-Bold.ufo")).unwrap();
                std::fs::write(dir.join("Copy-Bold.ufo/metainfo.plist"), "someone else's").unwrap();
            },
            original: "Duo.designspace",
            copy: "Copy.designspace",
            ufos: ["Copy-Bold-2.ufo", "Copy-Regular.ufo"],
        },
        Case {
            what: "a third source is a layer of the second one's UFO",
            lay_out: |dir| {
                let ufo = dir.join("TestSans-Bold.ufo");
                std::fs::create_dir_all(ufo.join("glyphs.middle")).unwrap();
                for entry in std::fs::read_dir(ufo.join("glyphs")).unwrap().flatten() {
                    std::fs::copy(entry.path(), ufo.join("glyphs.middle").join(entry.file_name())).unwrap();
                }
                edit_text(&ufo.join("layercontents.plist"), |mut text| {
                    let end = text.rfind("</array>").unwrap();
                    text.insert_str(end, "<array><string>middle</string><string>glyphs.middle</string></array>");
                    text
                });
                let source = "<source filename=\"./TestSans-Bold.ufo\" name=\"middle\" layer=\"middle\"><location><dimension name=\"Weight\" xvalue=\"550\"/></location></source>";
                edit_text(&dir.join("Duo.designspace"), |text| text.replace("</sources>", &format!("{source}</sources>")));
            },
            original: "Duo.designspace",
            copy: "Copy.designspace",
            ufos: ["Copy-Bold.ufo", "Copy-Regular.ufo"],
        },
        #[cfg(unix)]
        Case {
            what: "the same folder through a link",
            lay_out: |dir| std::os::unix::fs::symlink(dir, dir.join("link")).unwrap(),
            original: "Duo.designspace",
            copy: "link/Copy.designspace",
            ufos: ["Copy-Bold.ufo", "Copy-Regular.ufo"],
        },
        Case {
            what: "a folder without UFOs keeps their names",
            lay_out: |dir| std::fs::create_dir_all(dir.join("new")).unwrap(),
            original: "Duo.designspace",
            copy: "new/Copy.designspace",
            ufos: ["TestSans-Bold.ufo", "TestSans-Regular.ufo"],
        },
    ];
    for Case { what, lay_out, original, copy, ufos: expected } in cases {
        let dir = temp("own-ufos");
        duo(&dir);
        lay_out(&dir);
        let (original, copy) = (dir.join(original), dir.join(copy));
        let mut s = open(&original);
        let was = width(&s);
        let before = tree(&dir);

        set_width(&mut s, 777);
        let saved = run(&mut s, "file.saveAs", json!({"path": copy, "force": "path"}));
        unchanged(&before, &dir, what);
        assert_eq!(ufos(&copy), expected, "{what}");
        assert_eq!(saved["ufosMade"], json!(expected), "{what}");
        let regular = copy.parent().unwrap().join(expected[1]);
        assert_eq!(std::fs::read_to_string(regular.join("data/com.example.note.txt")).unwrap(), "kept", "{what}");
        let opened = open(&copy);
        assert_eq!((width(&opened), opened.font().unwrap().masters.len()), (777.0, s.font().unwrap().masters.len()), "{what}");

        // The document goes on in the copy, also from a state before it.
        assert_eq!(run(&mut s, "file.save", json!({}))["filesWritten"], 0, "{what}");
        set_width(&mut s, 778);
        run(&mut s, "file.save", json!({}));
        assert_eq!(width(&open(&copy)), 778.0, "{what}");
        run(&mut s, "edit.undo", json!({"steps": 2}));
        run(&mut s, "file.save", json!({}));
        assert_eq!(width(&open(&copy)), was, "{what}");
        unchanged(&before, &dir, what);
        assert_eq!(ufos(&copy), expected, "{what}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// A master that was taken out before the copy was made comes back by undo under a name of the copy's.
#[test]
fn a_master_that_undo_brings_back_is_not_saved_into_the_original() {
    let dir = temp("undo");
    let mut s = open(&duo(&dir));
    let before = tree(&dir);
    let bold = s.font().unwrap().masters.iter().find(|m| m.name == "Bold").unwrap().id.clone();
    run(&mut s, "font.master.remove", json!({"masters": [bold]}));
    let copy = dir.join("Copy.designspace");
    run(&mut s, "file.saveAs", json!({"path": copy}));
    assert_eq!(ufos(&copy), ["Copy-Regular.ufo"]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "file.save", json!({}));
    assert_eq!(ufos(&copy), ["Copy-Bold.ufo", "Copy-Regular.ufo"]);
    unchanged(&before, &dir, "after undo");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Gives `A` a width in the master `id`.
fn set_in(s: &mut Session, id: &str, value: u32) {
    run(s, "spacing.setWidth", json!({"glyphs": ["A"], "value": value, "layer": id}));
}

/// The id of the last master called `name`.
fn master(s: &Session, name: &str) -> String {
    s.font().unwrap().masters.iter().rfind(|m| m.name == name).unwrap().id.clone()
}

/// The width of `A` in each master.
fn widths(s: &Session) -> Vec<f64> {
    let font = s.font().unwrap();
    let a = font.glyph("A").unwrap();
    font.masters.iter().map(|m| a.layers.iter().find(|l| l.id == m.id).unwrap().width).collect()
}

/// Copies the master called `name` and changes the copy, which shares the UFO of `name` until it is saved.
fn split(s: &mut Session, name: &str) {
    let id = master(s, name);
    let made = run(s, "font.master.duplicate", json!({"masters": [id], "axes": {"wght": 800}}));
    set_in(s, made["masters"][0]["id"].as_str().unwrap(), 555);
}

/// The writer names the UFO of a master that has none yet after the family and the master, as those of the original are.
#[test]
fn a_later_save_of_a_copy_does_not_go_into_the_original() {
    type Edit = fn(&mut Session);
    // What is done before the copy is made and after it, and whether the copy is closed and opened between.
    let cases: [(&str, Edit, bool, Edit); 5] = [
        ("a copied master", |_| {}, false, |s| split(s, "Bold")),
        ("a copied master in a later session", |_| {}, true, |s| split(s, "Bold")),
        (
            "undo to a state with masters that shared a UFO and differ",
            |s| {
                split(s, "Bold");
                let id = master(s, "Bold");
                set_in(s, &id, 556);
            },
            false,
            |s| drop(run(s, "edit.undo", json!({}))),
        ),
        (
            "redo to one",
            |s| {
                split(s, "Bold");
                run(s, "edit.undo", json!({}));
            },
            false,
            |s| drop(run(s, "edit.redo", json!({}))),
        ),
        (
            "a new master under the name of one taken out",
            |_| {},
            false,
            |s| {
                let id = master(s, "Bold");
                run(s, "font.master.remove", json!({"masters": [id]}));
                run(s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 700}}));
                let id = master(s, "Bold");
                set_in(s, &id, 557);
            },
        ),
    ];
    for (what, first, reopened, then) in cases {
        for force in [json!({}), json!({"force": true})] {
            let what = format!("{what}, {force}");
            let dir = temp("later");
            let mut s = open(&duo(&dir));
            let before = tree(&dir);
            first(&mut s);
            let copy = dir.join("Copy.designspace");
            run(&mut s, "file.saveAs", json!({"path": copy}));
            if reopened {
                s = open(&copy);
            }
            then(&mut s);
            run(&mut s, "file.save", force);
            unchanged(&before, &dir, &what);
            let names = ufos(&copy);
            assert!(names.len() == s.font().unwrap().masters.len() && names.iter().all(|name| name.starts_with("Copy-")), "{what}: {names:?}");
            assert_eq!(widths(&open(&copy)), widths(&s), "{what}");
            assert_eq!(run(&mut s, "file.save", json!({}))["filesWritten"], 0, "{what}");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}

/// Two sources that spell one UFO differently and came to differ get two.
#[test]
fn a_ufo_named_in_two_ways_is_split_in_the_copy() {
    let dir = temp("two-names");
    let original = duo(&dir);
    edit_text(&original, |text| text.replace("filename=\"TestSans-Regular.ufo\"", "filename=\"./TestSans-Bold.ufo\""));
    let mut s = open(&original);
    let before = tree(&dir);
    let id = s.font().unwrap().masters[0].id.clone();
    set_in(&mut s, &id, 777);
    let copy = dir.join("Copy.designspace");
    run(&mut s, "file.saveAs", json!({"path": copy}));
    unchanged(&before, &dir, "two names");
    let names = ufos(&copy);
    assert!(names.len() == 2 && names.iter().all(|name| name.contains("Copy-")), "{names:?}");
    assert_eq!(widths(&open(&copy)), widths(&s));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A copy of a copy is not saved onto a UFO of the first font either; back onto its .designspace is allowed.
#[test]
fn a_ufo_of_an_earlier_font_is_no_target() {
    let dir = temp("earlier");
    let ufo = dir.join("TestSans-Regular.ufo");
    let (first, second) = (dir.join("First.designspace"), dir.join("Second.designspace"));
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Test Sans"}));
    run(&mut s, "file.saveAs", json!({"path": first}));
    let before = tree(&dir);
    run(&mut s, "file.saveAs", json!({"path": second}));
    let e = s.execute("file.saveAs", &json!({"path": ufo, "force": true})).unwrap_err().to_string();
    assert!(e.contains("part of the font"), "{e}");
    unchanged(&before, &dir, "an earlier font");
    run(&mut s, "file.saveAs", json!({"path": first, "force": "path"}));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A designspace that is replaced takes its UFOs with it, but none that another designspace names too.
#[test]
fn replacing_a_designspace_keeps_the_ufos_it_shares() {
    let dir = temp("replace");
    let original = duo(&dir);
    // A copy made without UFOs of its own.
    let copy = dir.join("Copy.designspace");
    std::fs::copy(&original, &copy).unwrap();
    let mut before = tree(&dir);
    before.remove(&copy);
    for (n, mut s) in [open(&original), open(&original), Session::new()].into_iter().enumerate() {
        if n == 2 {
            run(&mut s, "file.new", json!({"familyName": "Test Sans"}));
        }
        set_width(&mut s, 777);
        assert!(s.execute("file.saveAs", &json!({"path": copy})).is_err(), "{n}: replaced without being asked");
        run(&mut s, "file.saveAs", json!({"path": copy, "force": if n == 1 { json!(true) } else { json!("path") }}));
        unchanged(&before, &dir, &n.to_string());
        assert_eq!(width(&open(&copy)), 777.0, "{n}");
        let expected: &[&str] = if n == 2 { &["Copy-Regular.ufo"] } else { &["Copy-Bold.ufo", "Copy-Regular.ufo"] };
        assert_eq!(ufos(&copy), expected, "{n}: the copy's own UFOs are replaced");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_single_ufo_and_a_designspace_copy_into_each_other() {
    let dir = temp("single");
    let ufo = dir.join("TestSans-Regular.ufo");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Test Sans"}));
    run(&mut s, "file.saveAs", json!({"path": ufo}));
    let before = tree(&dir);

    // To a designspace whose UFO would have the original's name.
    let mut s = open(&ufo);
    set_width(&mut s, 777);
    let copy = dir.join("TestSans.designspace");
    run(&mut s, "file.saveAs", json!({"path": copy}));
    assert_eq!(ufos(&copy), ["TestSans-Regular-2.ufo"]);
    unchanged(&before, &dir, "to a designspace");

    // Nor does a master that needs a UFO later get the original, which no designspace names.
    let mut later = open(&copy);
    run(&mut later, "font.axes.add", json!({"name": "Weight", "value": 0}));
    split(&mut later, "Regular");
    run(&mut later, "file.save", json!({"force": true}));
    assert_eq!(ufos(&copy), ["TestSans-Regular-2.ufo", "TestSans-Regular-3.ufo"]);
    unchanged(&before, &dir, "a later save");

    // And from it to a UFO, but not to the one it consists of.
    let whole = tree(&dir);
    for force in [json!("path"), json!(true)] {
        let e = s.execute("file.saveAs", &json!({"path": dir.join("TestSans-Regular-2.ufo"), "force": force})).unwrap_err().to_string();
        assert!(e.contains("part of the font"), "{e}");
    }
    run(&mut s, "file.saveAs", json!({"path": dir.join("Single.ufo")}));
    set_width(&mut s, 778);
    run(&mut s, "file.save", json!({}));
    unchanged(&whole, &dir, "to a UFO");
    assert_eq!(width(&open(&dir.join("Single.ufo"))), 778.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The .designspace is written last, and no file system here takes a name this long.
#[test]
fn a_copy_that_cannot_be_written_leaves_nothing_behind() {
    let dir = temp("failed");
    let original = duo(&dir);
    let mut s = open(&original);
    let before = tree(&dir);
    set_width(&mut s, 777);
    let long = dir.join(format!("{}.designspace", "x".repeat(300)));
    assert!(s.execute("file.saveAs", &json!({"path": long})).is_err());
    assert_eq!(tree(&dir), before);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3, "the original and its two UFOs");
    // The document still is the original's.
    run(&mut s, "file.save", json!({}));
    assert_eq!(width(&open(&original)), 777.0);
    std::fs::remove_dir_all(&dir).unwrap();
}
