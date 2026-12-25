//! Text Preview without a window: compiled font files (`textPreview.fontFiles`, `textPreview.layout {font}`), the
//! waterfall (`textPreview.waterfall`) and pictures drawn from the compiled font (`textPreview.render`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path as FilePath, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Instance, Layer, Master, PaletteEntry, Path, Shape, metric};
use glyphcraft_engine::preview_font::target_of;
use glyphcraft_engine::preview_shapers::PreviewPlace;
use glyphcraft_model::PerAxis;
use glyphcraft_model::plist::Value as PlistValue;
use serde_json::{Value, json};

/// Space around a picture, in pixels.
const PADDING: f64 = 8.0;

/// A box `w` wide and 700 tall, advance `w + 100`.
fn layer(master: &str, w: f64) -> Layer {
    let mut l = Layer::new(master, w + 100.0);
    l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
    l
}

fn glyph(name: &str, unicode: u32, masters: [&str; 2], widths: [f64; 2]) -> Glyph {
    let mut g = Glyph::new(name);
    g.unicodes = vec![unicode];
    g.layers = masters.iter().zip(widths).map(|(m, w)| layer(m, w)).collect();
    g
}

/// Two masters `low` and `high` at `ends` of one axis, with the instances Low and High on them; A is 200 to 400 wide,
/// V 300 to 500, A V kerned −40 and −80 ([`open`]). The ascender is 800 and the descender −200.
fn font(tag: &str, ends: [f64; 2]) -> Font {
    let mut f = Font::new("Preview Files");
    f.axes = vec![Axis { name: "Axis".into(), tag: tag.into(), ..Axis::default() }].into();
    f.masters = Arc::new(
        ["low", "high"]
            .iter()
            .zip(ends)
            .map(|(id, at)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![at]), ..Master::default() })
            .collect(),
    );
    for id in ["low", "high"] {
        f.set_metric_pos(id, metric::ASCENDER, 800.0).unwrap();
        f.set_metric_pos(id, metric::DESCENDER, -200.0).unwrap();
    }
    f.instances = Arc::new(
        ["Low", "High"]
            .iter()
            .zip(ends)
            .map(|(name, at)| Instance { name: (*name).into(), location: PerAxis::as_read(vec![at]), ..Instance::default() })
            .collect(),
    );
    let ids = ["low", "high"];
    f.glyphs = GlyphTable::from_glyphs(vec![
        Arc::new(glyph("space", 0x20, ids, [100.0, 100.0])),
        Arc::new(glyph("A", 0x41, ids, [200.0, 400.0])),
        Arc::new(glyph("V", 0x56, ids, [300.0, 500.0])),
    ]);
    f
}

fn open(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    for (master, value) in [("low", -40), ("high", -80)] {
        run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": value, "master": master}));
    }
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} {p} ran: {v}"),
        Err(e) => e.to_string(),
    }
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-text-preview-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// Exports `instance` to `path`.
fn export(s: &mut Session, instance: &str, path: &FilePath) {
    run(s, "font.compile", json!({"formats": ["ttf"], "instances": [instance], "destination": path, "timestamp": 0}));
}

/// The distance from the origin of A to the origin of V in the first line of a layout.
fn step(out: &Value) -> f64 {
    let list = out["lines"][0]["glyphs"].as_array().unwrap_or_else(|| panic!("no glyphs in {out}"));
    let x = |name: &str| list.iter().find(|g| g["name"] == name).unwrap_or_else(|| panic!("no {name} in {out}"))["x"].as_f64().unwrap();
    x("V") - x("A")
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.51
}

/// An exported file is laid out from its own tables: the open document's later edits don't reach it, no document needs
/// to be open, and an export over it shows at the next call.
#[test]
fn a_font_file_is_laid_out_from_its_own_tables() {
    let dir = dir("file");
    let ttf = dir.join("Low.ttf");
    let mut s = open(font("wght", [100.0, 900.0]));
    assert_eq!(run(&mut s, "textPreview.fontFiles", json!({}))["files"], json!([]), "nothing exported yet");
    export(&mut s, "Low", &ttf);

    let last = run(&mut s, "textPreview.fontFiles", json!({"source": "lastExport"}));
    assert_eq!(last["files"].as_array().unwrap().len(), 1, "{last}");
    assert_eq!((&last["files"][0]["path"], &last["files"][0]["file"]), (&json!(ttf), &json!("Low.ttf")));
    assert_eq!(last["files"][0]["family"], "Preview Files", "{last}");
    assert_eq!(last["files"][0]["faces"], 1);
    assert!(last["files"][0]["modified"].as_f64().is_some_and(|t| t > 1.0e9), "{last}");

    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 900}));
    let ask = json!({"text": "AV", "font": ttf});
    let file = run(&mut s, "textPreview.layout", ask.clone());
    assert_eq!(file["shaped"], true, "{}", file["message"]);
    assert_eq!((&file["file"]["path"], &file["file"]["face"], &file["master"]), (&json!(ttf), &json!(0), &Value::Null));
    assert!(near(step(&file), 300.0 - 40.0), "the width and the kerning of the file: {file}");
    let document = run(&mut s, "textPreview.layout", json!({"text": "AV", "master": "low"}));
    assert!(near(step(&document), 900.0 - 40.0), "{document}");
    assert!(document.get("file").is_none());

    let mut empty = Session::new();
    assert!(near(step(&run(&mut empty, "textPreview.layout", ask.clone())), 260.0), "no document is open");
    assert!(empty.execute("textPreview.layout", &json!({"text": "AV"})).is_err());

    export(&mut s, "Low", &ttf);
    assert!(near(step(&run(&mut s, "textPreview.layout", ask)), 860.0), "the file is read again");
    let _ = std::fs::remove_dir_all(dir);
}

/// A folder lists its font files by name with why one cannot be read, and leaves other files and subfolders out; a
/// member of a collection is a font of its own.
#[test]
fn a_folder_lists_its_font_files_and_says_which_are_broken() {
    let dir = dir("folder");
    let mut s = open(font("wght", [100.0, 900.0]));
    let (a, b) = (dir.join("Low.ttf"), dir.join("Other.ttf"));
    export(&mut s, "Low", &a);
    export(&mut s, "High", &b);
    let ttc = dir.join("Both.ttc");
    run(&mut s, "collection.pack", json!({"fonts": [a, b], "output": ttc}));
    let bytes = std::fs::read(&a).unwrap();
    std::fs::write(dir.join("Cut.ttf"), &bytes[..20]).unwrap();
    std::fs::write(dir.join("Text.otf"), "not a font").unwrap();
    std::fs::write(dir.join("notes.txt"), "notes").unwrap();
    std::fs::create_dir(dir.join("Folder.ttf")).unwrap();

    let out = run(&mut s, "textPreview.fontFiles", json!({"folder": dir}));
    assert_eq!((&out["source"], &out["truncated"]), (&json!("folder"), &json!(false)));
    let files = out["files"].as_array().unwrap();
    let names: Vec<&str> = files.iter().map(|f| f["file"].as_str().unwrap()).collect();
    assert_eq!(names, ["Both.ttc", "Cut.ttf", "Low.ttf", "Other.ttf", "Text.otf"]);
    let broken: Vec<bool> = files.iter().map(|f| f.get("error").is_some()).collect();
    assert_eq!(broken, [false, true, false, false, true], "{out}");
    assert!(files[4]["error"].as_str().unwrap().contains("not a compiled font"), "{out}");
    assert_eq!(files[0]["faces"], 2);

    let face = |s: &mut Session, face: u32| step(&run(s, "textPreview.layout", json!({"text": "AV", "font": ttc, "face": face})));
    assert!(near(face(&mut s, 0), 300.0 - 40.0));
    assert!(near(face(&mut s, 1), 500.0 - 80.0));
    assert!(refused(&mut s, "textPreview.layout", json!({"text": "AV", "font": ttc, "face": 2})).contains("holds 2 fonts"));
    for p in [
        json!({"text": "AV", "font": dir.join("Cut.ttf")}),
        json!({"text": "AV", "font": dir.join("notes.txt")}),
        json!({"text": "AV", "font": dir.join("Gone.ttf")}),
        json!({"text": "AV", "font": a, "master": "low"}),
        json!({"text": "AV", "face": 0}),
    ] {
        refused(&mut s, "textPreview.layout", p);
    }
    for p in
        [json!({"source": "folder"}), json!({"source": "lastExport", "folder": dir}), json!({"source": "disk"}), json!({"folder": dir.join("none")})]
    {
        refused(&mut s, "textPreview.fontFiles", p);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Font files stay inside the automation read root: a path or folder outside it is refused, and a listed file outside it
/// is not read.
#[test]
fn font_files_outside_the_read_root_are_not_read() {
    let dir = dir("roots");
    let (inside, outside) = (dir.join("in"), dir.join("outside"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let mut s = open(font("wght", [100.0, 900.0]));
    export(&mut s, "Low", &inside.join("In.ttf"));
    let secret = outside.join("Out.ttf");
    export(&mut s, "Low", &secret);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret, inside.join("Link.ttf")).unwrap();
    let roots = AutomationRoots::new(Some(&inside), None).unwrap().unwrap();
    confine(Some(&roots), || {
        for id in ["textPreview.layout", "textPreview.render"] {
            assert!(refused(&mut s, id, json!({"text": "AV", "font": secret})).contains("outside the read root"));
            run(&mut s, id, json!({"text": "AV", "font": inside.join("In.ttf")}));
        }
        assert!(refused(&mut s, "textPreview.fontFiles", json!({"folder": outside})).contains("outside the read root"));
        let last = run(&mut s, "textPreview.fontFiles", json!({"source": "lastExport"}));
        assert!(last["files"][0]["error"].as_str().unwrap().contains("outside the read root"), "{last}");
        assert_eq!(last["files"][0]["family"], "");
        #[cfg(unix)]
        {
            let list = run(&mut s, "textPreview.fontFiles", json!({"folder": inside}));
            assert_eq!(list["files"][1]["file"], "Link.ttf");
            assert!(list["files"][1]["error"].as_str().unwrap().contains("outside the read root"), "{list}");
        }
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// With an optical-size axis each line stands at its size on the axis, inside the axis range, with the widths
/// interpolated there; without it every line is the shown master's.
#[test]
fn a_waterfall_line_stands_at_its_size_on_the_optical_axis() {
    let mut s = open(font("opsz", [8.0, 72.0]));
    let advance = |line: &Value| line["glyphs"][0]["advance"].as_f64().unwrap();
    let out = run(&mut s, "textPreview.waterfall", json!({"text": "A\nA", "sizes": [100, 40, 8]}));
    assert_eq!((&out["opticalSize"], &out["master"], &out["message"]), (&json!(true), &json!("low"), &Value::Null), "{out}");
    let lines = out["lines"].as_array().unwrap();
    let at: Vec<f64> = lines.iter().map(|l| l["location"]["opsz"].as_f64().unwrap()).collect();
    assert_eq!(at, [72.0, 40.0, 8.0], "100 points is past the axis");
    assert_eq!(lines.iter().map(|l| l["opticalSize"].as_f64().unwrap()).collect::<Vec<_>>(), at);
    for (line, (width, size)) in lines.iter().zip([(500.0, 100.0), (400.0, 40.0), (300.0, 8.0)]) {
        assert!(near(advance(line), width), "{line}");
        assert_eq!(line["glyphs"].as_array().unwrap().len(), 2, "the line break is left out: {line}");
        assert_eq!(line["shaped"], true);
        assert!((line["scale"].as_f64().unwrap() - size / 1000.0).abs() < 1e-9);
    }

    let plain = run(&mut s, "textPreview.waterfall", json!({"glyphs": ["A"], "sizes": [100, 8], "useOpticalSize": false, "master": "high"}));
    for line in plain["lines"].as_array().unwrap() {
        assert!(near(advance(line), 500.0) && line["opticalSize"].is_null() && line["location"]["opsz"] == 72.0, "{line}");
    }
    let mut weight = open(font("wght", [100.0, 900.0]));
    let none = run(&mut weight, "textPreview.waterfall", json!({"text": "A".repeat(501)}));
    assert_eq!((&none["opticalSize"], &none["cut"]), (&json!(false), &json!(true)));
    assert_eq!(none["lines"].as_array().unwrap().len(), 15, "the default sizes");
    assert_eq!(none["lines"][0]["glyphs"].as_array().unwrap().len(), 500);

    for p in [
        json!({"sizes": [12]}),
        json!({"text": "\n"}),
        json!({"text": "A", "glyphs": ["A"]}),
        json!({"glyphs": ["nope"]}),
        json!({"text": "A", "sizes": []}),
        json!({"text": "A", "sizes": [3]}),
        json!({"text": "A", "sizes": vec![12; 33]}),
        json!({"text": "A", "location": {"opsz": 20}}),
    ] {
        refused(&mut s, "textPreview.waterfall", p);
    }
}

/// The font of [`font`] with a red palette drawing of A as wide as its outline in each master, and the instances
/// Middle, halfway, NoColr there with Export COLR Table off, and a variable font setting.
fn palette_font() -> Session {
    let mut f = font("wght", [100.0, 900.0]);
    let mut a = glyph("A", 0x41, ["low", "high"], [200.0, 400.0]);
    for (master, w) in [("low", 200.0), ("high", 400.0)] {
        let mut l = layer(master, w);
        l.id = format!("{master}-red");
        l.info.attrs.color_palette = Some(PaletteEntry::Index(0));
        a.layers.push(l);
    }
    let mut glyphs: Vec<Arc<Glyph>> = f.glyphs.iter().cloned().collect();
    glyphs[1] = Arc::new(a);
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    let at = |name: &str| Instance { name: name.into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() };
    let mut off = at("NoColr");
    off.params.set("Export COLR Table", PlistValue::Bool(false));
    f.instances = Arc::new(vec![at("Middle"), off, Instance { kind: Some("variable".into()), ..at("Variable") }]);
    let mut s = open(f);
    run(&mut s, "colorPalette.addColor", json!({"color": "#FF0000"}));
    s
}

/// The pixel of a PNG reply at `(x, y)` font units.
fn pixel(out: &Value, x: f64, y: f64) -> [u8; 4] {
    let bytes = base64::engine::general_purpose::STANDARD.decode(out["png"].as_str().unwrap()).unwrap();
    let image = glyphcraft_engine::imagery::decode_rgba(&bytes, 1 << 24).unwrap();
    assert_eq!((json!(image.width), json!(image.height)), (out["width"].clone(), out["height"].clone()));
    let scale = out["scale"].as_f64().unwrap();
    let px = (out["origin"][0].as_f64().unwrap() + x * scale) as usize;
    let py = (out["origin"][1].as_f64().unwrap() - y * scale) as usize;
    let i = (py * image.width as usize + px) * 4;
    image.pixels[i..i + 4].try_into().unwrap()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

/// The picture is drawn from the compiled font: a colour glyph in colour, an instance between two masters with its own
/// outline, and as a plain outline where the instance's switch leaves the colour table out.
#[test]
fn a_picture_is_drawn_from_the_compiled_master_or_instance() {
    let mut s = palette_font();
    let ask = |more: Value| {
        let mut p = json!({"text": "A", "size": 100});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let low = run(&mut s, "textPreview.render", ask(json!({"master": "low"})));
    assert_eq!((&low["compiled"], &low["colorGlyphs"], &low["glyphs"]), (&json!(true), &json!(1), &json!(1)), "{}", low["warnings"]);
    assert_eq!((pixel(&low, 150.0, 300.0), pixel(&low, 250.0, 300.0)), (RED, WHITE), "A is 200 wide in the master");
    assert!(near(low["origin"][0].as_f64().unwrap(), PADDING));

    let middle = run(&mut s, "textPreview.render", ask(json!({"instance": "Middle"})));
    assert_eq!((&middle["instance"], &middle["compiled"]), (&json!("Middle"), &json!(true)));
    assert_eq!((pixel(&middle, 250.0, 300.0), pixel(&middle, 350.0, 300.0)), (RED, WHITE), "and 300 wide halfway");

    let off = run(&mut s, "textPreview.render", ask(json!({"instance": "NoColr"})));
    assert_eq!((&off["compiled"], &off["colorGlyphs"]), (&json!(true), &json!(0)));
    assert_eq!((pixel(&off, 250.0, 300.0), pixel(&off, 350.0, 300.0)), (BLACK, WHITE));
    let outlines = run(&mut s, "textPreview.render", ask(json!({"instance": "Middle", "color": false})));
    assert_eq!(pixel(&outlines, 250.0, 300.0), BLACK);

    // A location has no compiled font: the document's outlines, and the reply says so.
    let at = run(&mut s, "textPreview.render", ask(json!({"location": {"wght": 500}})));
    assert_eq!(at["compiled"], false);
    assert!(at["warnings"].to_string().contains("no font is compiled at a location"), "{}", at["warnings"]);
    assert_eq!((pixel(&at, 250.0, 300.0), pixel(&at, 350.0, 300.0)), (BLACK, WHITE));

    let svg = run(&mut s, "textPreview.render", json!({"text": "AVA", "size": 100, "format": "svg"}));
    let text = svg["svg"].as_str().unwrap();
    assert_eq!((text.matches("<image").count(), text.matches("<use").count()), (1, 2), "one image, used twice");
    assert!(svg.get("png").is_none());

    // An edit makes the next picture's font anew.
    run(&mut s, "colorPalette.setColor", json!({"index": 0, "color": "#0000FF"}));
    let blue = run(&mut s, "textPreview.render", ask(json!({"master": "low"})));
    assert_eq!(pixel(&blue, 150.0, 300.0), [0, 0, 255, 255]);

    let font = Arc::clone(&s.doc().unwrap().font);
    assert!(target_of(&font, &PreviewPlace::Instance(0)).is_ok());
    assert!(target_of(&font, &PreviewPlace::Instance(2)).unwrap_err().contains("variable font setting"));
    assert!(target_of(&font, &PreviewPlace::Instance(3)).is_err());
}

/// A build that was stopped is no answer: the same request shapes once it may run to its end.
#[test]
fn a_cancelled_request_keeps_no_unshaped_text() {
    let mut s = palette_font();
    for place in [json!({"master": "low"}), json!({"instance": "Middle"})] {
        let mut p = json!({"text": "AV"});
        p.as_object_mut().unwrap().extend(place.as_object().unwrap().clone());
        let stopped = glyphcraft_compile::stop::with(Some(std::rc::Rc::new(|| true)), || s.execute("textPreview.layout", &p));
        // A build may end before it asks whether to stop; it is then a whole one.
        if let Err(e) = &stopped {
            assert!(matches!(e, glyphcraft_engine::EngineError::Cancelled), "{e}");
        }
        assert_eq!(run(&mut s, "textPreview.layout", p.clone())["shaped"], true, "{p}");
    }
}

/// A right-to-left line ends at the right edge and a column runs down; a character without a glyph is named; a text
/// too tall for one picture goes on at `nextLine`; an exported file draws without the document.
#[test]
fn a_picture_frames_its_lines_and_goes_on_where_it_stops() {
    let mut s = palette_font();
    let rtl = run(&mut s, "textPreview.render", json!({"text": "V", "size": 100, "direction": "rtl"}));
    assert_eq!((&rtl["direction"], pixel(&rtl, -390.0, 300.0), pixel(&rtl, -50.0, 300.0)), (&json!("rtl"), BLACK, WHITE), "V stands 400 left of 0");
    let column = run(&mut s, "textPreview.render", json!({"text": "VV", "size": 100, "orientation": "vertical"}));
    assert_eq!(column["direction"], "vertical");
    assert!(column["height"].as_u64().unwrap() > column["width"].as_u64().unwrap(), "{} × {}", column["width"], column["height"]);

    let missing = run(&mut s, "textPreview.render", json!({"text": "A\u{e9}"}));
    assert!(missing["warnings"].to_string().contains("U+00E9"), "{}", missing["warnings"]);

    let long = "A\n".repeat(1_000);
    let first = run(&mut s, "textPreview.render", json!({"text": long, "size": 100}));
    let next = first["nextLine"].as_u64().expect("more lines");
    assert!(next > 1 && next < 1_000 && first["height"].as_u64().unwrap() <= 16_384, "{next}, {}", first["height"]);
    let rest = run(&mut s, "textPreview.render", json!({"text": long, "size": 100, "firstLine": next, "lineCount": 2}));
    assert_eq!((&rest["firstLine"], &rest["nextLine"], &rest["glyphs"]), (&json!(next), &json!(next + 2), &json!(2)));

    let dir = dir("picture");
    let ttf = dir.join("Middle.ttf");
    export(&mut s, "Middle", &ttf);
    let file = run(&mut Session::new(), "textPreview.render", json!({"text": "A", "size": 100, "font": ttf}));
    assert_eq!((pixel(&file, 250.0, 300.0), pixel(&file, 350.0, 300.0)), (RED, WHITE));
    assert_eq!(file["file"]["path"], json!(ttf));
    let _ = std::fs::remove_dir_all(dir);

    for p in [
        json!({"text": "A", "format": "gif"}),
        json!({"text": "A", "pixelsPerPoint": 9}),
        json!({"text": "A", "palette": 7}),
        json!({"text": "A", "palette": 0, "color": false}),
        json!({"text": "A".repeat(4_000), "size": 1000, "pixelsPerPoint": 8, "lineLength": 1_000_000}),
    ] {
        refused(&mut s, "textPreview.render", p);
    }
}
