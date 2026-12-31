//! What is kept for a document follows the files beside it (`glyphcraft_engine::kept_files`): at one revision of the
//! font, a file another program changed counts after the next look at the disk, and only then.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::any::Any;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_color::{AssetStore as _, MAX_ASSET_BYTES};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk, lines};
use glyphcraft_engine::color_drawing::{ColorArt, ColorFiles, Content};
use glyphcraft_engine::feature_state::SessionFeaturesExt as _;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_engine::imagery::{Rgba8, to_png};
use glyphcraft_engine::live_lines::builds;
use glyphcraft_engine::model::plist::Value as PlistValue;
use glyphcraft_engine::model::{Family, Layer, ShapeAttrs};
use glyphcraft_engine::preview_font::drawn_font;
use glyphcraft_engine::preview_shapers::{PreviewPlace, full_shaper, shaper};
use glyphcraft_geom::Affine;
use glyphcraft_render::color::artwork::Item;
use glyphcraft_textlayout::strings::Shown;
use serde_json::{Value, json};

const RULES: &str = "rules.fea";
const IMAGE: &str = "A 64.png";
const TILE: &str = "tile.png";
const MARK: &str = "mark.svg";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A new, empty folder.
fn folder(tag: &str) -> PathBuf {
    let dir = glyphcraft_testkit::temp_dir(&format!("kept-files-{tag}"));
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A saved document in `dir` with an instance `Bold`, whose `liga` includes [`RULES`] and whose `A` has an iColor layer with
/// [`IMAGE`]. Neither file is written.
fn session(dir: &Path) -> Session {
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
    run(&mut s, "font.instance.add", json!({"styleName": "Bold"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": format!("include({RULES});")}));
    s.edit("icolor layer", |font| {
        let mut l = Layer::new("m01", 600.0);
        l.id = "x1".into();
        font.glyph_mut("A")?.layers.push(l);
        Ok(())
    })
    .unwrap();
    run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x1", "size": 64}));
    run(&mut s, "layer.setIColorImage", json!({"glyph": "A", "layer": "x1", "path": IMAGE}));
    s
}

/// One of three images of 64 × 64 pixels, whose files differ in length.
fn image(which: usize) -> Vec<u8> {
    let pixel = |i: usize| match which {
        0 => [255, 0, 0, 255],
        1 => [(i % 251) as u8, (i % 13) as u8, 0, 255],
        _ => [(i * i % 251) as u8, (i * 7 % 241) as u8, (i * i % 239) as u8, 255],
    };
    to_png(&Rgba8 { width: 64, height: 64, pixels: (0..64 * 64).flat_map(pixel).collect() }).unwrap()
}

/// One of three substitutions of `a`, by `b`, `c` or `d`, whose files differ in length.
fn rules(which: usize) -> Vec<u8> {
    ["sub a by b;\n", "sub a by c;\nsub b by d;\n", "sub a by d;\nsub b by d;\nsub c by d;\n"][which].into()
}

fn svg(which: usize) -> Vec<u8> {
    let side = ["9", "90", "900"][which];
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000"><path d="M0 0H{side}V{side}H0Z"/></svg>"#).into()
}

/// A kept result, held so that no other can take its place in memory, or why there is none.
type Kept = Result<Arc<dyn Any>, String>;

fn same(a: &Kept, b: &Kept) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => std::ptr::eq(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>()),
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

fn kept<T: Any>(made: Result<Arc<T>, String>) -> Kept {
    made.map(|m| m as Arc<dyn Any>)
}

fn master() -> PreviewPlace {
    PreviewPlace::Master("m01".into())
}

fn pattern_attrs() -> ShapeAttrs {
    let mut attrs = ShapeAttrs::default();
    attrs.extra.insert(Family::Native, "patternImage", PlistValue::String(TILE.into()));
    attrs
}

/// Something kept, the file it reads, what that file holds one time after the other, whether asking for it looks at the
/// disk by itself, and how it is asked for.
struct Row {
    what: &'static str,
    file: &'static str,
    holds: fn(usize) -> Vec<u8>,
    looks: bool,
    ask: fn(&mut Session, &mut ColorFiles) -> Kept,
}

const ROWS: &[Row] = &[
    Row { what: "a master's shaper", file: RULES, holds: rules, looks: false, ask: |s, _| kept(shaper(s, &master()).unwrap()) },
    Row { what: "a master's full shaper", file: RULES, holds: rules, looks: false, ask: |s, _| kept(full_shaper(s, &master()).unwrap()) },
    Row { what: "an instance's shaper", file: RULES, holds: rules, looks: false, ask: |s, _| kept(shaper(s, &PreviewPlace::Instance(0)).unwrap()) },
    Row {
        what: "an instance's full shaper",
        file: RULES,
        holds: rules,
        looks: false,
        ask: |s, _| kept(full_shaper(s, &PreviewPlace::Instance(0)).unwrap()),
    },
    Row { what: "a drawn font", file: IMAGE, holds: image, looks: true, ask: |s, _| kept(drawn_font(s, &master()).unwrap()) },
    Row {
        what: "an iColor image",
        file: IMAGE,
        holds: image,
        looks: false,
        ask: |s, files| kept(files.bitmap(&*s.files_seen(), IMAGE).map(|b| b.image).ok_or_else(String::new)),
    },
    Row {
        what: "a pattern image",
        file: TILE,
        holds: image,
        looks: false,
        ask: |s, files| kept(files.pattern(&*s.files_seen(), &pattern_attrs()).map(|p| p.image).ok_or_else(String::new)),
    },
    Row {
        what: "an svg file's outlines",
        file: MARK,
        holds: svg,
        looks: false,
        ask: |s, files| kept(Some(files.svg(&*s.files_seen(), MARK, Affine::IDENTITY)).filter(|v| !v.is_empty()).ok_or_else(String::new)),
    },
];

/// Each kept result stays while its file does, however often the disk is looked at, and is made again after a look that
/// finds the file changed, gone or there again.
#[test]
fn a_kept_result_follows_its_file_after_a_look() {
    for (at, Row { what, file, holds, looks, ask }) in ROWS.iter().enumerate() {
        let dir = folder(&format!("table-{at}"));
        let path = dir.join(file);
        std::fs::write(&path, holds(0)).unwrap();
        let mut s = session(&dir);
        let mut files = ColorFiles::default();
        let revision = s.doc().unwrap().revision;
        let mut before = ask(&mut s, &mut files);
        assert!(before.is_ok(), "{what}: {:?}", before.as_ref().err());
        let steps: [(&str, &dyn Fn()); 3] = [
            ("changed", &|| std::fs::write(&path, holds(1)).unwrap()),
            ("gone", &|| std::fs::remove_file(&path).unwrap()),
            ("there again", &|| std::fs::write(&path, holds(2)).unwrap()),
        ];
        for (how, step) in steps {
            assert!(same(&before, &ask(&mut s, &mut files)), "{what}, before the file is {how}: asked twice");
            s.look_again();
            assert!(same(&before, &ask(&mut s, &mut files)), "{what}, before the file is {how}: a look that finds nothing");
            step();
            if !looks {
                assert!(same(&before, &ask(&mut s, &mut files)), "{what}, the file is {how}: no look yet");
            }
            s.look_again();
            let after = ask(&mut s, &mut files);
            assert!(!same(&before, &after), "{what}, the file is {how}: the old one is served");
            before = after;
        }
        assert!(before.is_ok(), "{what}: {:?}", before.as_ref().err());
        assert_eq!(s.doc().unwrap().revision, revision, "{what}: the font did not change");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// The glyph the line `a` shows, or `None` when it is not shaped.
fn shown_for_a(s: &mut Session) -> Option<String> {
    let live = lines(s, &LinesAsk::new(vec![LineText::Text("a".into())], Place::Master("m01".into()))).unwrap();
    live.shaped.then(|| match &live.lines[0].glyphs[0].shown {
        Shown::Glyph(name) => name.to_string(),
        Shown::Missing(c) => panic!("{c:?} is missing"),
    })
}

/// A line of text shows what the included rules say after the last look, and a look that finds nothing takes no build.
#[test]
fn a_line_follows_an_included_file_after_a_look() {
    let dir = folder("line");
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    let mut s = session(&dir);
    assert_eq!(shown_for_a(&mut s).as_deref(), Some("b"));
    let built = builds(&s);
    s.look_again();
    assert_eq!(shown_for_a(&mut s).as_deref(), Some("b"));
    assert_eq!(builds(&s), built, "nothing changed");
    std::fs::write(dir.join(RULES), rules(1)).unwrap();
    assert_eq!(shown_for_a(&mut s).as_deref(), Some("b"), "no look yet");
    s.look_again();
    assert_eq!(shown_for_a(&mut s).as_deref(), Some("c"));
    std::fs::remove_file(dir.join(RULES)).unwrap();
    s.look_again();
    assert_eq!(shown_for_a(&mut s).as_deref(), Some("a"), "the rules of the missing file are gone, the line is shaped with the rest");
    std::fs::write(dir.join(RULES), rules(2)).unwrap();
    s.look_again();
    assert_eq!(shown_for_a(&mut s).as_deref(), Some("d"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A compile and the check of every target describe the document until a look finds an included file changed, and again
/// once the file holds what they read.
#[test]
fn a_compile_is_current_while_the_included_files_hold_what_it_read() {
    let dir = folder("current");
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    let mut s = session(&dir);
    run(&mut s, "font.features.compile", json!({"targets": "all"}));
    let current = |s: &Session| (s.feature_state().unwrap().is_current(s, s.doc().unwrap()), s.target_check().is_some());
    assert_eq!(current(&s), (true, true));
    std::fs::write(dir.join(RULES), rules(1)).unwrap();
    assert_eq!(current(&s), (true, true), "no look yet");
    s.look_again();
    assert_eq!(current(&s), (false, false));
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    s.look_again();
    assert_eq!(current(&s), (true, true), "the file is as it was");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The number of the image and SVG files, and that of the included files.
fn numbers(s: &Session) -> (u64, u64) {
    (s.files_seen().number(), s.includes_seen(s.doc().unwrap()).key)
}

/// An image says nothing of the feature code, and an included file nothing of the drawings. A new revision reads neither;
/// feature code that changed reads the included files. A file nobody asked for changes nothing.
#[test]
fn images_and_included_files_have_numbers_of_their_own() {
    let dir = folder("numbers");
    std::fs::write(dir.join(IMAGE), image(0)).unwrap();
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    let mut s = session(&dir);
    assert!(s.files_seen().exists(IMAGE) && !s.files_seen().exists(MARK));
    let first = numbers(&s);

    std::fs::write(dir.join(IMAGE), image(1)).unwrap();
    assert_eq!(numbers(&s), first, "no look yet");
    s.look_again();
    let second = numbers(&s);
    assert!(second.0 != first.0 && second.1 == first.1, "{first:?} {second:?}");

    assert!(s.files_seen().exists(IMAGE) && !s.files_seen().exists(MARK));
    std::fs::write(dir.join(MARK), svg(0)).unwrap();
    s.look_again();
    let third = numbers(&s);
    assert!(third.0 != second.0 && third.1 == second.1, "a missing file is there: {second:?} {third:?}");

    assert!(s.files_seen().exists(IMAGE));
    std::fs::write(dir.join(TILE), image(0)).unwrap();
    s.look_again();
    assert_eq!(numbers(&s), third, "nobody asked for the file");

    std::fs::write(dir.join(IMAGE), image(2)).unwrap();
    std::fs::write(dir.join(RULES), rules(1)).unwrap();
    assert_eq!(numbers(&s), third, "no look yet");
    s.edit("width", |font| {
        font.glyph_mut("A")?.layers[0].width += 10.0;
        Ok(())
    })
    .unwrap();
    assert_eq!(numbers(&s), third, "a width reads nothing");
    run(&mut s, "font.features.addFeature", json!({"tag": "salt", "code": "sub b by c;"}));
    let fourth = numbers(&s);
    assert!(fourth.0 == third.0 && fourth.1 != third.1, "other code: {third:?} {fourth:?}");
    s.look_again();
    let fifth = numbers(&s);
    assert!(fifth.0 != fourth.0 && fifth.1 == fourth.1, "{fourth:?} {fifth:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A file that only an instance's own feature code includes counts as well.
#[test]
fn a_file_an_instances_parameter_includes_is_followed() {
    let dir = folder("instance");
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    std::fs::write(dir.join("more.fea"), "sub e by f;\n").unwrap();
    let mut s = session(&dir);
    let value = "calt; include(more.fea);";
    run(&mut s, "font.customParameters.add", json!({"scope": "instance", "targets": ["Bold"], "name": "Add Feature", "value": value}));
    let ask = |s: &mut Session| kept(shaper(s, &PreviewPlace::Instance(0)).unwrap());
    let (key, before) = (numbers(&s).1, ask(&mut s));
    assert!(before.is_ok(), "{:?}", before.as_ref().err());
    std::fs::write(dir.join("more.fea"), "sub e by f;\nsub g by h;\n").unwrap();
    s.look_again();
    assert_ne!(numbers(&s).1, key);
    assert!(!same(&before, &ask(&mut s)));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What is made of code that includes more than is followed stands while the code does, however often the disk is looked at.
/// The command that compiles reads the files as they are.
#[test]
fn included_files_too_large_to_follow_count_as_changed_when_a_compile_is_asked_for() {
    let dir = folder("large");
    let large = |rule: &str| std::fs::write(dir.join(RULES), format!("{}{rule}\n", "# filler\n".repeat(600_000))).unwrap();
    large("sub a by b;");
    let mut s = session(&dir);
    assert!(s.includes_seen(s.doc().unwrap()).included.is_none());
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true);
    let (first, before) = (numbers(&s).1, kept(full_shaper(&mut s, &master()).unwrap()));
    large("sub a by qq;");
    s.look_again();
    assert_eq!(numbers(&s).1, first);
    assert!(s.feature_state().unwrap().is_current(&s, s.doc().unwrap()));
    assert!(before.is_ok() && same(&before, &kept(full_shaper(&mut s, &master()).unwrap())));

    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], false, "the font has no glyph qq");
    let second = numbers(&s).1;
    assert_ne!(second, first);
    assert!(s.feature_state().unwrap().is_current(&s, s.doc().unwrap()));
    assert!(kept(full_shaper(&mut s, &master()).unwrap()).is_err());
    run(&mut s, "font.features.addFeature", json!({"tag": "salt", "code": "sub b by c;"}));
    assert_ne!(numbers(&s).1, second, "other code");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A compile that is asked for in one document says nothing of another one, nor does one that a confined request asks for of
/// what the person's window has.
#[test]
fn included_files_too_large_to_follow_count_as_changed_only_for_whom_asked() {
    let dir = folder("large-two");
    std::fs::write(dir.join(RULES), "# filler\n".repeat(600_000)).unwrap();
    let mut s = session(&dir);
    let font = s.font().unwrap().clone();
    s.add_document(font, Some(dir.join("Other.glyphcraft"))).unwrap();
    let keys = |s: &Session| -> Vec<u64> { s.documents().iter().map(|doc| s.includes_seen(doc).key).collect() };
    let first = keys(&s);
    s.look_at_all(s.doc().unwrap());
    let second = keys(&s);
    assert!(second[0] == first[0] && second[1] != first[1], "{first:?} {second:?}");
    let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap();
    confine(roots.as_ref(), || {
        let confined = keys(&s);
        s.look_at_all(s.doc().unwrap());
        assert_ne!(keys(&s)[1], confined[1]);
    });
    assert_eq!(keys(&s), second);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What a command writes counts at once for every open document that reads it, whichever document it was written for and
/// also when a job wrote it: nobody looks at the disk in between.
#[test]
fn a_file_one_document_writes_counts_for_another_that_includes_it() {
    const SET: &str = "font.features.setIncluded";
    const WRITE: &str = "font.features.writeIncluded";
    type Write = fn(&mut Session, Value);
    let writes: [(&str, Write); 4] = [
        ("Write", |s, change| {
            run(s, SET, change);
            run(s, WRITE, json!({}));
        }),
        ("a step of a batch", |s, change| {
            run(s, "command.batch", json!({"steps": [{"command": SET, "params": change}, {"command": WRITE}]}));
        }),
        ("a save", |s, change| {
            run(s, SET, change);
            let path = s.doc().unwrap().path.clone().unwrap();
            run(s, "file.saveAs", json!({"path": path, "includedFiles": "write"}));
        }),
        ("a job", |s, change| {
            let away = s.detached().unwrap();
            let job = move || {
                let mut own = glyphcraft_engine::Session::from(away.session());
                run(&mut own, SET, change);
                run(&mut own, WRITE, json!({}));
            };
            std::thread::spawn(job).join().unwrap();
        }),
    ];
    let dir = folder("two-documents");
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    let mut s = session(&dir);
    let font = s.font().unwrap().clone();
    s.add_document(font, Some(dir.join("Other.glyphcraft"))).unwrap();
    let show = |s: &mut Session, index: usize| run(s, "document.activate", json!({"index": index}));
    let ask = |s: &mut Session| kept(shaper(s, &master()).unwrap());
    for (at, (what, write)) in writes.into_iter().enumerate() {
        show(&mut s, 0);
        let before = ask(&mut s);
        assert!(before.is_ok(), "{what}: {:?}", before.as_ref().err());
        show(&mut s, 1);
        show(&mut s, 0);
        assert!(same(&before, &ask(&mut s)), "{what}: showing the other document alone changes nothing");
        show(&mut s, 1);
        let text = String::from_utf8(rules((at + 1) % 3)).unwrap();
        write(&mut s, json!({"include": RULES, "code": text}));
        assert_eq!(std::fs::read_to_string(dir.join(RULES)).unwrap(), text, "{what}");
        show(&mut s, 0);
        let after = ask(&mut s);
        assert!(after.is_ok() && !same(&before, &after), "{what}: the old one is served");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A batch that fails puts back what its steps wrote, which makes new files of the old ones: the disk is asked after that
/// too. What was compiled from the included text still stands, for that is the same.
#[test]
fn a_file_that_a_failed_batch_wrote_and_put_back_is_looked_at() {
    let dir = folder("failed-batch");
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    let mut s = session(&dir);
    let seen = |s: &Session| {
        s.files_seen().exists(RULES);
        numbers(s)
    };
    let first = seen(&s);
    let text = String::from_utf8(rules(1)).unwrap();
    let steps = json!([
        {"command": "font.features.setIncluded", "params": {"include": RULES, "code": text}},
        {"command": "font.features.writeIncluded"},
        {"command": "font.features.setIncluded", "params": {"include": "no such.fea", "code": ""}},
    ]);
    assert!(s.execute("command.batch", &json!({"steps": steps})).is_err());
    assert_eq!(std::fs::read(dir.join(RULES)).unwrap(), rules(0));
    let after = seen(&s);
    assert!(after.0 != first.0 && after.1 == first.1, "{first:?} {after:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A save that takes the included files along into another folder replaces one there that an open document reads.
#[test]
fn a_file_that_goes_along_with_a_save_counts_for_the_document_that_reads_the_one_it_replaced() {
    let dir = folder("along");
    let away = dir.join("away");
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    std::fs::write(away.join(RULES), rules(1)).unwrap();
    let mut s = session(&dir);
    let font = s.font().unwrap().clone();
    s.add_document(font, Some(away.join("Other.glyphcraft"))).unwrap();
    let key = |s: &Session| s.includes_seen(&s.documents()[0]).key;
    let first = key(&s);
    run(&mut s, "file.saveAs", json!({"path": dir.join("Moved.glyphcraft"), "replaceIncluded": [RULES]}));
    assert_eq!(std::fs::read(dir.join(RULES)).unwrap(), rules(1));
    assert_ne!(key(&s), first);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A picture that an export writes in the place of an image of the font counts at once, also when a job exports it.
#[test]
fn an_image_that_an_export_replaces_counts_as_changed() {
    let dir = folder("exported");
    std::fs::write(dir.join(RULES), rules(0)).unwrap();
    let mut s = session(&dir);
    // An export of artwork needs something drawn.
    run(&mut s, "path.addRectangle", json!({"glyph": "B", "x": 50, "y": 0, "width": 400, "height": 700}));
    let number = |s: &Session| {
        s.files_seen().exists("B.png");
        numbers(s)
    };
    let export = |s: &mut Session, size: u32| {
        run(s, "glyph.exportArtwork", json!({"glyphs": ["B"], "format": "png", "directory": dir, "pixelsPerEm": size}));
    };
    let first = number(&s);
    export(&mut s, 64);
    assert!(dir.join("B.png").is_file());
    let second = number(&s);
    assert!(second.0 != first.0 && second.1 == first.1, "{first:?} {second:?}");
    let mut away = glyphcraft_engine::Session::from(s.detached().unwrap().session());
    export(&mut away, 512);
    assert_ne!(number(&s).0, second.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A file that is refused for its size is the same file at each look, until it is another one.
#[test]
fn an_image_too_large_to_read_counts_as_changed_only_when_it_is_another_one() {
    let dir = folder("too-large");
    let s = session(&dir);
    std::fs::File::create(dir.join(IMAGE)).unwrap().set_len(MAX_ASSET_BYTES as u64 + 1).unwrap();
    assert!(s.files_seen().read(IMAGE).is_err());
    let first = numbers(&s).0;
    s.look_again();
    assert_eq!(numbers(&s).0, first);
    std::fs::write(dir.join(IMAGE), image(0)).unwrap();
    s.look_again();
    assert_ne!(numbers(&s).0, first);
    assert!(s.files_seen().read(IMAGE).is_ok());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The key of a drawing, by which its textures are kept, is another one for each image decoded, also when the next image has
/// the size of the last one and could take its place in memory.
#[test]
fn drawings_of_images_decoded_one_after_the_other_have_different_keys() {
    let dir = folder("keys");
    let s = session(&dir);
    let mut files = ColorFiles::default();
    let mut keys = HashSet::new();
    for which in 0..3 {
        for file in [IMAGE, TILE] {
            std::fs::write(dir.join(file), image(which)).unwrap();
        }
        s.look_again();
        let mut drawn = || {
            let seen = s.files_seen();
            let bitmap = files.bitmap(&*seen, IMAGE).unwrap();
            let pattern = files.pattern(&*seen, &pattern_attrs()).unwrap();
            let bitmap = ColorArt::new(Content::Bitmap { bitmap, place: Affine::IDENTITY }).key;
            [bitmap, ColorArt::new(Content::Items(vec![Item::Pattern { outline: Default::default(), pattern }])).key]
        };
        let now = drawn();
        assert_eq!(drawn(), now, "the same images");
        keys.extend(now);
    }
    assert_eq!(keys.len(), 6);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A request confined to a folder finds no file outside it, is not served what the person's window made with one, and
/// leaves the window's results as they are.
#[test]
fn a_confined_request_has_numbers_of_its_own() {
    let dir = folder("confined");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(dir.join("outside.fea"), rules(0)).unwrap();
    std::fs::write(dir.join("outside.png"), image(0)).unwrap();
    let mut s = session(&root);
    run(&mut s, "font.features.setCode", json!({"kind": "feature", "name": "liga", "code": "include(../outside.fea);"}));
    let ask = |s: &mut Session| kept(shaper(s, &master()).unwrap());
    assert!(s.files_seen().exists("../outside.png"));
    let (person, made) = (numbers(&s), ask(&mut s));
    assert!(made.is_ok(), "{:?}", made.as_ref().err());

    let roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    confine(roots.as_ref(), || {
        s.look_again();
        assert!(!s.files_seen().exists("../outside.png"));
        let confined = numbers(&s);
        assert!(confined.0 != person.0 && confined.1 != person.1, "{person:?} {confined:?}");
        assert!(ask(&mut s).is_err(), "the file outside was read");
        assert_eq!(numbers(&s), confined);
    });
    assert_eq!(numbers(&s), person);
    assert!(same(&made, &ask(&mut s)));
    std::fs::remove_dir_all(&dir).unwrap();
}
