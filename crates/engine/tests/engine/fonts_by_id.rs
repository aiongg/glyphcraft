//! Every command and dialog that works on another open font works on the one that is meant, also when two fonts have one
//! title and when an earlier font closes in between (`glyphcraft_engine::doc_ref`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::dialog::spec::Fields;
use glyphcraft_engine::doc_ref::{self, PARAMS};
use glyphcraft_engine::io::{SaveFormat, save};
use glyphcraft_engine::{Session, dialog};
use glyphcraft_model::plist::{Number, Value as Plist};
use glyphcraft_model::{Font, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

// ── Four open fonts ─────────────────────────────────────────────────────────────────────────────

/// The fonts in the order they are opened: file, family name, weight class. The two in the middle have one title, and no
/// two have the same width, outline, kerning, group or class. The last one is active.
const FONTS: [(&str, &str, i64); 4] =
    [("Decoy.glyphcraft", "Decoy", 200), ("a/Brand.glyphcraft", "First", 300), ("b/Brand.glyphcraft", "Second", 700), ("Own.glyphcraft", "Own", 500)];
const DECOY: usize = 0;
const FIRST: usize = 1;
const SECOND: usize = 2;
const OWN: usize = 3;

/// Four glyphs, one of them drawn: the fonts can be interpolated and merged with each other.
fn font(family: &str, class: i64) -> Font {
    let by_class = class as f64 / 10.0;
    let mut f = Font::new(family);
    f.glyphs.retain(|g| [".notdef", "space", "A", "V"].contains(&g.name.as_str()));
    {
        let mut a = f.glyph_mut("A").unwrap();
        a.kern_groups.left = Some(family.into());
        let layer = a.layer_mut("m01").unwrap();
        layer.width = 600.0 + by_class;
        layer.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 400.0 + by_class, 700.0)));
    }
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "V", "V", -by_class);
    Arc::make_mut(&mut f.info).params.set("weightClass", Plist::Number(Number::int(class)));
    f
}

/// The fonts' files, and a folder `out` for what a command writes; removed when the test ends.
struct World {
    dir: PathBuf,
    fonts: Vec<Font>,
    /// The reference of each font. Every session counts its ids from the same start.
    refs: Vec<String>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

type Prepare = fn(&mut Session, &World);

fn as_it_is(_: &mut Session, _: &World) {}

impl World {
    fn new(name: &str) -> World {
        let dir = std::env::temp_dir().join(format!("glyphcraft-fonts-by-id-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["a", "b"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let mut world = World { dir, fonts: FONTS.iter().map(|(_, family, class)| font(family, *class)).collect(), refs: Vec::new() };
        world.refs = world.open(as_it_is).documents().iter().map(|d| doc_ref::of(d.id)).collect();
        world
    }

    fn path(&self, at: usize) -> String {
        self.dir.join(FONTS[at].0).display().to_string()
    }

    fn out(&self) -> String {
        self.dir.join("out").display().to_string()
    }

    /// A new session with the four fonts open as their files first were, and nothing written yet.
    fn open(&self, prepare: Prepare) -> Session {
        self.open_in([DECOY, FIRST, SECOND, OWN], prepare)
    }

    fn open_in(&self, order: [usize; 4], prepare: Prepare) -> Session {
        let _ = std::fs::remove_dir_all(self.out());
        let mut s = Session::new();
        for at in order {
            let path = self.path(at);
            save(&self.fonts[at], FsPath::new(&path), SaveFormat::Native).unwrap();
            run(&mut s, "file.open", json!({ "path": path }));
        }
        prepare(&mut s, self);
        s
    }

    /// Closes the font `at` and makes Own active again.
    fn close(&self, s: &mut Session, at: usize) {
        self.activate(s, at);
        run(s, "file.close", json!({"discard": true}));
        self.activate(s, OWN);
    }

    fn activate(&self, s: &mut Session, at: usize) {
        let index = s.position_of(doc_ref::id_in(&self.refs[at]).unwrap()).unwrap();
        run(s, "document.activate", json!({ "index": index }));
    }

    fn written(&self) -> BTreeMap<String, Vec<u8>> {
        fn walk(dir: &FsPath, into: &mut BTreeMap<String, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, into);
                } else {
                    into.insert(path.display().to_string(), std::fs::read(&path).unwrap());
                }
            }
        }
        let mut files = BTreeMap::new();
        walk(FsPath::new(&self.out()), &mut files);
        files
    }

    fn outcome(&self, s: &Session, reply: Value) -> Outcome {
        Outcome { reply, fonts: fonts_of(s), files: self.written() }
    }

    /// Runs the case on the font `name` names, after the fonts `closed` were closed.
    fn run(&self, case: &Case, name: &str, closed: &[usize]) -> Outcome {
        let mut s = self.open(case.prepare);
        for at in closed {
            self.close(&mut s, *at);
        }
        let reply = run(&mut s, case.command, (case.params)(name, &self.out()));
        self.outcome(&s, reply)
    }

    /// The case refuses `name` with a message that has each of `parts`, and changes and writes nothing.
    fn refuses(&self, case: &Case, name: &str, closed: &[usize], parts: &[&str]) {
        let mut s = self.open(case.prepare);
        for at in closed {
            self.close(&mut s, *at);
        }
        let params = (case.params)(name, &self.out());
        let before = self.outcome(&s, Value::Null);
        let error = match s.execute(case.command, &params) {
            Ok(reply) => panic!("{} {params} ran: {reply}", case.command),
            Err(e) => e.to_string(),
        };
        for part in parts {
            assert!(error.contains(part), "{} {params}: {error}", case.command);
        }
        before.is_same_as(&self.outcome(&s, Value::Null), case.command);
    }
}

fn fonts_of(s: &Session) -> BTreeMap<u64, Arc<Font>> {
    s.documents().iter().map(|d| (d.id, Arc::clone(&d.font))).collect()
}

/// What a run leaves: its reply, every open font by its id, and the files it wrote.
#[derive(PartialEq)]
struct Outcome {
    reply: Value,
    fonts: BTreeMap<u64, Arc<Font>>,
    files: BTreeMap<String, Vec<u8>>,
}

impl Outcome {
    fn is_same_as(&self, other: &Outcome, what: &str) {
        assert_eq!(self.reply, other.reply, "{what}");
        assert_eq!(self.fonts.keys().collect::<Vec<_>>(), other.fonts.keys().collect::<Vec<_>>(), "{what}: the open fonts");
        for (id, font) in &self.fonts {
            assert!(*font == other.fonts[id], "{what}: the font with the id {id} differs");
        }
        assert_eq!(self.files.keys().collect::<Vec<_>>(), other.files.keys().collect::<Vec<_>>(), "{what}: the files");
        for (path, bytes) in &self.files {
            assert!(*bytes == other.files[path], "{what}: {path} differs");
        }
    }

    /// Without the font `at` and without positions, which move when it closes.
    fn without(mut self, world: &World, at: usize) -> Outcome {
        self.fonts.remove(&doc_ref::id_in(&world.refs[at]).unwrap());
        drop_positions(&mut self.reply);
        self
    }

    /// With the names of its files only: a dialog's export writes the present time into them.
    fn names_only(mut self) -> Outcome {
        self.files.values_mut().for_each(Vec::clear);
        self
    }
}

fn drop_positions(reply: &mut Value) {
    match reply {
        Value::Object(map) => {
            // The review of a file gives its document's place beside its title.
            let of_document = map.contains_key("title") && map.contains_key("path");
            map.retain(|key, v| !v.is_number() || !(key == "document" || (key == "index" && of_document)));
            map.values_mut().for_each(drop_positions);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_positions),
        _ => {}
    }
}

// ── What a case needs beside the four fonts ─────────────────────────────────────────────────────

/// Own is CID-keyed.
fn keyed(s: &mut Session, _: &World) {
    run(s, "cid.convertToCid", json!({"registry": "Test", "ordering": "Identity", "supplement": 0}));
}

/// Each font has a glyph of its own, with a name no font file can hold.
fn with_own_glyphs(s: &mut Session, world: &World) {
    for (at, (_, family, _)) in FONTS.iter().enumerate() {
        world.activate(s, at);
        s.edit("Add", |font| {
            font.add_glyph(&format!("{family} x"), vec![0xE000], 500.0)?;
            Ok(())
        })
        .unwrap();
    }
    world.activate(s, OWN);
}

/// The fonts of one title were exported, each in its own way.
fn exported(s: &mut Session, world: &World) {
    for (at, outlines) in [(FIRST, "truetype"), (SECOND, "cff")] {
        world.activate(s, at);
        let folder = FsPath::new(&world.out()).join(outlines);
        run(s, "file.exportStatic", json!({"outlines": outlines, "destination": folder, "timestamp": 0}));
    }
    world.activate(s, OWN);
}

/// Another program changed the files of the fonts of one title.
fn changed_on_disk(_: &mut Session, world: &World) {
    for (at, width) in [(FIRST, 910), (SECOND, 920)] {
        let mut other = Session::new();
        run(&mut other, "file.open", json!({"path": world.path(at)}));
        run(&mut other, "spacing.setWidth", json!({"glyphs": ["A"], "value": width}));
        run(&mut other, "file.save", json!({}));
    }
}

// ── Commands ────────────────────────────────────────────────────────────────────────────────────

struct Case {
    command: &'static str,
    /// The place in [`PARAMS`] the case is for.
    place: &'static str,
    /// The parameters with a font's name at `place`, and the folder to write into.
    params: fn(&str, &str) -> Value,
    prepare: Prepare,
}

fn case(command: &'static str, place: &'static str, params: fn(&str, &str) -> Value, prepare: Prepare) -> Case {
    Case { command, place, params, prepare }
}

fn cases() -> Vec<Case> {
    vec![
        case("cid.editSubfonts", "insert", |f, _| json!({ "insert": f }), keyed),
        case("compareFamily.report", "documents[]", |f, _| json!({"documents": [f, "Own"], "attribute": "leftKerningGroup"}), as_it_is),
        case("compareFonts.diff", "left.document", |f, _| json!({"left": {"document": f}, "right": {"document": "Own"}}), as_it_is),
        case("compareFonts.diff", "right.document", |f, _| json!({"left": {"document": "Own"}, "right": {"document": f}}), as_it_is),
        case("compareFonts.useLeft", "left.document", |f, _| use_side(f, "Own"), as_it_is),
        case("compareFonts.useLeft", "right.document", |f, _| use_side("Own", f), as_it_is),
        case("compareFonts.useRight", "left.document", |f, _| use_side(f, "Own"), as_it_is),
        case("compareFonts.useRight", "right.document", |f, _| use_side("Own", f), as_it_is),
        case("file.exportAll", "documents[]", |f, out| json!({"documents": [f], "destination": out, "timestamp": 0}), as_it_is),
        case("document.takeFrom", "sourceDocument", |f, _| json!({"sourceDocument": f, "glyphs": ["A"]}), as_it_is),
        case("file.exportCheck", "document", |f, _| json!({ "document": f }), with_own_glyphs),
        case("file.exportSettings", "document", |f, _| json!({ "document": f }), exported),
        case(
            "file.exportWithProfiles",
            "fonts[]",
            |f, out| json!({"fonts": [f], "profiles": ["OpenType TT"], "destination": out, "timestamp": 0}),
            as_it_is,
        ),
        case("file.importMetrics", "sourceDocument", |f, _| json!({"sourceDocument": f, "importKerning": true}), as_it_is),
        case("file.reviewExternalChanges", "font", |f, _| json!({"font": f, "accept": "all"}), changed_on_disk),
        case("font.compareGlyphs", "a", |f, _| json!({"a": f, "b": "Own"}), with_own_glyphs),
        case("font.compareGlyphs", "b", |f, _| json!({"a": "Own", "b": f}), with_own_glyphs),
        case("font.compareTable", "fonts[]", |f, _| json!({"fonts": [f, "Own"], "property": "width"}), as_it_is),
        case("font.interpolateFonts", "a", |f, _| json!({"a": f, "b": "Own", "amount": 25}), as_it_is),
        case("font.interpolateFonts", "b", |f, _| json!({"a": "Own", "b": f, "amount": 25}), as_it_is),
        case("font.master.addFromOtherFont", "sources[].font", |f, _| json!({"sources": [{"font": f, "master": 0}]}), as_it_is),
        case("font.mergeFontsToMasters", "fonts[]", |f, _| json!({"fonts": [f, "Own"]}), as_it_is),
        case("font.overlayFonts", "layers[].font", |f, _| json!({"layers": [{"font": f}, {"font": "Own"}], "output": "masters"}), as_it_is),
        case("font.overlayPreview", "layers[].font", |f, _| json!({"layers": [{"font": f}, {"font": "Own"}], "glyphs": ["A"]}), as_it_is),
        case(
            "font.proof",
            "runs[].font",
            |f, out| json!({"document": true, "layout": "text", "format": "svg", "outputDir": out, "runs": [{"text": "A", "font": f}]}),
            as_it_is,
        ),
        case("path.assignBackground", "font", |f, _| json!({"font": f, "glyphs": ["A"]}), as_it_is),
    ]
}

fn use_side(left: &str, right: &str) -> Value {
    json!({"left": {"document": left}, "right": {"document": right}, "row": {"category": "glyph", "key": "A"}})
}

fn is_for(pattern: &str, command: &str) -> bool {
    pattern.strip_suffix('*').map_or(pattern == command, |start| command.starts_with(start))
}

/// Of two fonts with one title a command works on the one its reference or path means, also after an earlier font was
/// closed; the title alone is refused with both of them named, and so is the reference of a closed font.
#[test]
fn a_command_works_on_the_font_its_parameter_means() {
    let world = World::new("commands");
    let cases = cases();
    for (pattern, places) in PARAMS {
        for place in *places {
            assert!(cases.iter().any(|c| is_for(pattern, c.command) && c.place == *place), "no case for {pattern} {place}");
        }
    }
    let plain = world.open(as_it_is);
    let (second, both) = (world.refs[SECOND].as_str(), [world.refs[FIRST].as_str(), world.refs[SECOND].as_str()]);
    for case in &cases {
        let what = format!("{} {}", case.command, case.place);
        let mut marked = (case.params)("no such font", &world.out()).as_object().unwrap().clone();
        let place = doc_ref::settle(&plain, case.command, &mut marked).expect_err(&what);
        assert!(place.starts_with(&format!("`{}`: ", case.place.replace("[]", ""))) && place.contains("no such font"), "{what}: {place}");

        let by_path = world.run(case, &world.path(SECOND), &[]);
        assert!(by_path != world.run(case, &world.path(FIRST), &[]), "{what}: the case does not tell the two fonts apart");
        by_path.is_same_as(&world.run(case, second, &[]), &what);
        let moved = world.run(case, second, &[DECOY]);
        by_path.without(&world, DECOY).is_same_as(&moved.without(&world, DECOY), &format!("{what}, an earlier font closed"));

        world.refuses(case, "Brand", &[], &both);
        world.refuses(case, second, &[SECOND], &["closed"]);
    }
}

// ── Dialogs ─────────────────────────────────────────────────────────────────────────────────────

struct DialogCase {
    dialog: &'static str,
    /// What it opens with: the parameters of its command, with a font's name and the folder to write into.
    params: fn(&str, &str) -> Value,
    /// A value given while it is open, with a font's reference.
    #[allow(clippy::type_complexity)]
    set: Option<fn(&str) -> (&'static str, Value)>,
    prepare: Prepare,
}

fn opened_with(dialog: &'static str, params: fn(&str, &str) -> Value, prepare: Prepare) -> DialogCase {
    DialogCase { dialog, params, set: None, prepare }
}

fn dialog_cases() -> Vec<DialogCase> {
    vec![
        opened_with("dialog.assignBackground", |f, _| json!({"font": f, "glyphs": ["A"]}), as_it_is),
        opened_with("dialog.importMetricsFont", |f, _| json!({"sourceDocument": f, "importKerning": true}), as_it_is),
        opened_with("dialog.interpolateFonts", |f, _| json!({"a": f, "b": "Own", "amount": 25}), as_it_is),
        opened_with("dialog.mergeFontsToMasters", |f, _| json!({"fonts": [f, "Own"]}), as_it_is),
        opened_with("dialog.editCidSubfonts", |f, _| json!({ "insert": f }), keyed),
        opened_with("dialog.exportFontsAs", |f, out| json!({"fonts": [f], "profiles": ["OpenType TT"], "destination": out}), as_it_is),
        opened_with("dialog.overlayFonts", |f, _| json!({"layers": [{"font": f}, {"font": "Own"}], "output": "masters"}), as_it_is),
        // Its field holds a font and a master in one word, which is no parameter of the command.
        DialogCase {
            dialog: "fontInfo.addOtherFont",
            params: |_, _| json!({}),
            set: Some(|f| ("sources", json!([format!("{f}/m01")]))),
            prepare: as_it_is,
        },
    ]
}

/// The dialogs of these commands that offer no open font.
const NO_FONT: [&str; 2] = ["dialog.importMetricsFile", "export.promptWhenNoDestination"];

/// Opens the case's dialog on the font `at`, named by its path → the dialog's number.
fn open_on(s: &mut Session, world: &World, case: &DialogCase, at: usize) -> u64 {
    let (reference, path) = (&world.refs[at], world.path(at));
    let mut shown = run(s, "dialog.open", json!({"dialog": case.dialog, "params": (case.params)(&path, &world.out())}));
    let session = shown["session"].as_u64().unwrap();
    if let Some(set) = case.set {
        let (key, value) = set(reference);
        shown = run(s, "dialog.set", json!({"session": session, "key": key, "value": value}));
    }
    assert_eq!(shown["errors"], json!([]), "{}: {shown}", case.dialog);
    let values = shown["values"].to_string();
    assert!(values.contains(reference) && !values.contains(&path), "{} holds the font's reference: {values}", case.dialog);
    session
}

/// A dialog keeps the font it was given: OK works on it although an earlier font was closed meanwhile, and says so when
/// that font itself was closed, instead of working on another.
#[test]
fn a_dialog_works_on_the_font_it_was_given() {
    let world = World::new("dialogs");
    let cases = dialog_cases();
    for spec in dialog::all() {
        let takes_font = PARAMS.iter().any(|(pattern, _)| is_for(pattern, spec.command)) && !matches!(spec.fields, Fields::Tabs(_));
        if takes_font && !spec.follow_up && !NO_FONT.contains(&spec.id) {
            assert!(cases.iter().any(|c| c.dialog == spec.id), "no case for {}", spec.id);
        }
    }
    for case in &cases {
        let what = case.dialog;
        let confirmed = |at: usize| {
            let mut s = world.open(case.prepare);
            let session = open_on(&mut s, &world, case, at);
            world.close(&mut s, DECOY);
            let done = run(&mut s, "dialog.confirm", json!({ "session": session }));
            (world.outcome(&s, done["result"].clone()).names_only(), done)
        };
        let (second, done) = confirmed(SECOND);
        assert!(second != confirmed(FIRST).0, "{what}: the case does not tell the two fonts apart");

        // The command the dialog ran, with the font named by its path.
        let params = done["params"].to_string();
        assert!(params.contains(&world.refs[SECOND]) && !params.contains(&world.refs[FIRST]), "{what}: {params}");
        let by_path = params.replace(&json!(world.refs[SECOND]).to_string(), &json!(world.path(SECOND)).to_string());
        let mut s = world.open(case.prepare);
        world.close(&mut s, DECOY);
        let reply = run(&mut s, done["command"].as_str().unwrap(), serde_json::from_str(&by_path).unwrap());
        world.outcome(&s, reply).names_only().is_same_as(&second, what);

        let mut s = world.open(case.prepare);
        let session = open_on(&mut s, &world, case, SECOND);
        world.close(&mut s, SECOND);
        let before = world.outcome(&s, Value::Null);
        let error = s.execute("dialog.confirm", &json!({ "session": session })).expect_err(what).to_string();
        assert!(error.contains("closed"), "{what}: {error}");
        before.is_same_as(&world.outcome(&s, Value::Null), what);

        // A title two fonts have opens nothing.
        if case.set.is_none() {
            let mut s = world.open(case.prepare);
            let request = json!({"dialog": what, "params": (case.params)("Brand", &world.out())});
            let error = s.execute("dialog.open", &request).expect_err(what).to_string();
            assert!(error.contains(&world.refs[FIRST]) && error.contains(&world.refs[SECOND]), "{what}: {error}");
            assert!(s.inspect()["dialog"].is_null(), "{what}");
        }
    }
}

// ── What outlives the session ───────────────────────────────────────────────────────────────────

/// Ids are counted anew in every session: a macro recorded on a reference finds the font by its file, whatever is open
/// at that id in the session that runs it.
#[test]
fn a_recorded_macro_finds_its_font_in_another_session() {
    let world = World::new("macro");
    let assign = json!({"font": world.refs[SECOND], "glyphs": ["A"]});
    let mut s = world.open(as_it_is);
    run(&mut s, "script.recordMacro", json!({"action": "start"}));
    run(&mut s, "path.assignBackground", assign);
    let recorded = run(&mut s, "script.recordMacro", json!({"action": "stop", "title": "Behind"}))["macro"].clone();
    assert!(!recorded.to_string().contains("document:"), "{recorded}");
    let own = s.font().unwrap().clone();

    let mut next = world.open_in([DECOY, SECOND, FIRST, OWN], as_it_is);
    assert_eq!(doc_ref::of(next.documents()[2].id), world.refs[SECOND], "the id belongs to the other font of that title");
    run(&mut next, "script.run", json!({ "macro": recorded }));
    assert!(*next.font().unwrap() == own, "the background is the one of the font it was recorded with");
}

/// A dialog takes a value however it names the font, as its command does, and holds the reference.
#[test]
fn a_dialog_takes_a_path_and_a_title_while_it_is_open() {
    let world = World::new("set");
    let mut s = world.open(as_it_is);
    let open = json!({"dialog": "dialog.exportFontsAs", "params": {"fonts": ["Own"], "profiles": ["OpenType TT"], "destination": world.out()}});
    let session = run(&mut s, "dialog.open", open)["session"].clone();
    for (given, held) in [(json!("Decoy"), DECOY), (json!(world.path(SECOND)), SECOND), (json!(world.refs[OWN]), OWN)] {
        let shown = run(&mut s, "dialog.set", json!({"session": session, "key": "fonts", "value": [given]}));
        assert_eq!((&shown["errors"], &shown["values"]["fonts"]), (&json!([]), &json!([world.refs[held]])), "{given}: {shown}");
    }
    let shown = run(&mut s, "dialog.set", json!({"session": session, "key": "fonts", "value": ["Brand"]}));
    assert!(shown["errors"].to_string().contains(&world.refs[FIRST]), "two fonts have the title: {shown}");
    assert_eq!(shown["values"]["fonts"], json!([world.refs[OWN]]), "{shown}");
}

/// A lone name is a list of one. A number in `document`, which other commands read as an id, is no position.
#[test]
fn a_lone_name_is_a_list_and_a_number_no_document() {
    let world = World::new("lone");
    for (id, key, more) in [
        ("file.exportAll", "documents", json!({"timestamp": 0})),
        ("file.exportWithProfiles", "fonts", json!({"profiles": ["OpenType TT"], "timestamp": 0})),
    ] {
        let written = |given: Value| {
            let mut p = more.clone();
            (p["destination"], p[key]) = (json!(world.out()), given);
            run(&mut world.open(as_it_is), id, p);
            world.written()
        };
        let one = written(json!("Decoy"));
        assert!(!one.is_empty(), "{id}");
        assert!(one == written(json!(["Decoy"])), "{id}");
        let mut p = more.clone();
        (p["destination"], p[key]) = (json!(world.out()), json!([2]));
        assert!(world.open(as_it_is).execute(id, &p).is_err(), "{id}");
    }
    let mut s = world.open(exported);
    for id in ["file.exportCheck", "file.exportSettings"] {
        assert!(s.execute(id, &json!({"document": 2})).is_err(), "{id}");
    }
}

/// The comparisons take one name for a list too, and go on taking positions.
#[test]
fn a_comparison_takes_a_lone_name() {
    let world = World::new("lone-compared");
    let mut s = world.open(as_it_is);
    for (id, key, more) in
        [("compareFamily.report", "documents", json!({"attribute": "glyphs"})), ("font.compareTable", "fonts", json!({"property": "width"}))]
    {
        let mut read = |given: Value| {
            let mut p = more.clone();
            p[key] = given;
            run(&mut s, id, p)
        };
        let one = read(json!("Decoy"));
        assert_eq!(one, read(json!(["Decoy"])), "{id}");
        assert_eq!(one, read(json!([DECOY])), "{id}");
        assert_ne!(one, read(json!("Own")), "{id}");
    }
}

/// An action set runs on the font that is active then: the number of the one active now is left out, wherever the step
/// stands, and a step for another font is refused by its place.
#[test]
fn a_saved_action_set_keeps_no_document_number() {
    let world = World::new("set-number");
    let mut s = world.open(as_it_is);
    std::fs::create_dir_all(world.out()).unwrap();
    let path = FsPath::new(&world.out()).join("numbered.fcmacro").display().to_string();
    let number = |at: usize| doc_ref::id_in(&world.refs[at]).unwrap();
    let forms: [fn(Value) -> Value; 7] = [
        |step| step,
        |step| json!({"command": "command.batch", "params": {"steps": [step]}}),
        |step| json!({"command": "script.run", "params": {"macro": {"steps": [step]}}}),
        |step| json!({"command": "script.runActionSet", "params": {"set": [step]}}),
        |step| json!({"command": "script.runActionSet", "params": {"set": {"steps": [step]}}}),
        |step| json!({"command": "script.saveActionSet", "params": {"name": "inner", "steps": [step]}}),
        |step| json!({"command": "script.runText", "params": {"text": format!("{} {}", step["command"].as_str().unwrap(), step["params"])}}),
    ];
    for form in forms {
        let step = |at: usize| form(json!({"command": "glyph.newGlyph", "params": {"name": "new", "document": number(at)}}));
        let first = json!({"command": "path.reverseContours", "params": {}});
        let set = |at: usize| json!({"name": "numbered", "path": path, "replace": true, "steps": [first, step(at)]});
        let e = s.execute("script.saveActionSet", &set(SECOND)).unwrap_err().to_string();
        assert!(e.contains("step 2 (`"), "{e}");
        assert!(!FsPath::new(&path).exists(), "a refused set is not written");
        run(&mut s, "script.saveActionSet", set(OWN));
        let kept = std::fs::read_to_string(&path).unwrap();
        assert!(kept.contains("glyph.newGlyph") && !kept.contains("document"), "{kept}");
        std::fs::remove_file(&path).unwrap();
    }
}

/// A list of documents to close is refused like one document, when any of them is not the active one.
#[test]
fn a_saved_action_set_refuses_a_list_of_other_documents() {
    let world = World::new("set-list");
    let mut s = world.open(as_it_is);
    std::fs::create_dir_all(world.out()).unwrap();
    let path = FsPath::new(&world.out()).join("closing.fcmacro").display().to_string();
    let number = |at: usize| doc_ref::id_in(&world.refs[at]).unwrap();
    for (ids, refused) in [(vec![number(OWN)], false), (vec![number(OWN), number(SECOND)], true)] {
        let step = json!({"command": "file.close", "params": {"discard": ids}});
        let r = s.execute("script.saveActionSet", &json!({"name": "closing", "path": path, "replace": true, "steps": [step]}));
        assert_eq!(r.is_err(), refused, "{ids:?}: {r:?}");
    }
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(kept.contains("file.close") && !kept.contains("discard"), "{kept}");
}

/// An action set is kept in a file, so its steps name the font, not its id in this session.
#[test]
fn a_saved_action_set_names_its_font() {
    let world = World::new("set-file");
    let mut s = world.open(as_it_is);
    std::fs::create_dir_all(world.out()).unwrap();
    let path = FsPath::new(&world.out()).join("behind.fcmacro").display().to_string();
    let step = json!({"command": "path.assignBackground", "params": {"font": world.refs[SECOND], "glyphs": ["A"]}});
    run(&mut s, "script.saveActionSet", json!({"name": "behind", "path": path, "steps": [step]}));
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(!kept.contains("document:") && kept.contains(&json!(world.path(SECOND)).to_string()), "{kept}");
}
