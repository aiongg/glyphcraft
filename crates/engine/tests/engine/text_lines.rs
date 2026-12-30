//! Lines of text in the font as it is now (`textPreview.layout` with `lines`, `glyphcraft_engine::live_lines`): after
//! every kind of edit, at every kind of place, a line is what a full build of the changed font shapes, and an edit of
//! an outline, a side, an anchor or a kerning value takes no build.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;
use std::time::Instant;

use glyphcraft_compile::preview::{PreviewKind, instance_layout_font_of, layout_font_with};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, Lines, LinesAsk, lines, lines_before, lines_now};
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_engine::live_lines::{builds, keep_built};
use glyphcraft_engine::model::plist::Value;
use glyphcraft_engine::model::{
    Anchor, Axis, Component, Family, Font, Glyph, GlyphTable, Instance, Layer, Master, PartProperty, Path, Shape, SmartPole, SmartValue, Snippet,
    SourceFormat,
};
use glyphcraft_engine::prelude::*;
use glyphcraft_engine::preview_shapers::{build_options, shaper_of};
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::strings::{Look, Reach, Shown, StringGlyph, StringLine, shape_string};
use serde_json::json;

const MASTERS: [&str; 2] = ["thin", "black"];

/// A glyph with a box, wider and higher in Black, and anchors (name, x, y) that move with it.
fn glyph(name: &str, unicode: Option<char>, width: f64, anchors: &[(&str, f64, f64)]) -> Glyph {
    let mut g = Glyph::new(name);
    g.unicodes = unicode.map(u32::from).into_iter().collect();
    g.layers = MASTERS
        .iter()
        .zip([0.0, 80.0])
        .map(|(master, more)| {
            let mut l = Layer::new(*master, width + more);
            l.shapes = vec![Shape::Path(Path::rect(20.0, 0.0, width - 60.0, 500.0 + more))];
            l.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, x + more / 2.0, y + more)).collect();
            l
        })
        .collect();
    g
}

/// Two masters and an instance between them. Latin with groups, an exception, marks above and below, a composed letter
/// and a ligature with two parts, whose suffix puts it in liga where the code is automatic; an
/// unkerned Cyrillic letter; a substitution, and positioning written in the code.
fn font() -> Font {
    let mut f = Font::new("Lines");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |(id, at): (&&str, f64)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    f.masters = Arc::new(MASTERS.iter().zip([100.0, 900.0]).map(master).collect());
    f.instances = Arc::new(vec![Instance { name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() }]);
    let mut a = glyph("A", Some('A'), 600.0, &[("top", 300.0, 700.0)]);
    a.kern_groups.right = Some("A".into());
    let mut v = glyph("V", Some('V'), 560.0, &[]);
    v.kern_groups.left = Some("V".into());
    let mut w = glyph("W", Some('W'), 800.0, &[]);
    w.kern_groups.left = Some("V".into());
    let mut composed = glyph("aacute", Some('á'), 500.0, &[]);
    for l in &mut composed.layers {
        l.shapes = vec![Shape::Component(Component::new("a", 0.0, 0.0)), Shape::Component(Component::new("acutecomb", 130.0, 20.0))];
    }
    let glyphs = vec![
        glyph("space", Some(' '), 250.0, &[]),
        a,
        v,
        w,
        glyph("O", Some('O'), 700.0, &[("top", 350.0, 700.0)]),
        glyph("a", Some('a'), 500.0, &[("top", 250.0, 520.0), ("bottom", 250.0, 0.0)]),
        composed,
        glyph("f", Some('f'), 300.0, &[]),
        glyph("i", Some('i'), 240.0, &[]),
        glyph("f_i.liga", None, 520.0, &[("top_1", 150.0, 720.0), ("top_2", 400.0, 720.0)]),
        glyph("a.alt", None, 480.0, &[("top", 240.0, 500.0)]),
        glyph("acutecomb", Some('\u{301}'), 200.0, &[("_top", 100.0, 500.0), ("top", 100.0, 700.0)]),
        glyph("dotbelowcomb", Some('\u{323}'), 200.0, &[("_bottom", 100.0, 0.0)]),
        glyph("Ve-cy", Some('В'), 580.0, &[]),
        glyph("Ge-cy", Some('Г'), 480.0, &[]),
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let ltr = &mut Arc::make_mut(&mut f.kerning).ltr;
    for (master, group, exception) in [("thin", -40.0, -12.0), ("black", -80.0, -30.0)] {
        ltr.set(master, "@MMK_L_A", "@MMK_R_V", group);
        ltr.set(master, "A", "W", exception);
    }
    let feature = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), ..Snippet::default() };
    Arc::make_mut(&mut f.features).features =
        vec![feature("liga", "sub f i by f_i.liga;"), feature("ss01", "sub a by a.alt;"), feature("cpsp", "pos O <5 0 10 0>;")];
    f
}

fn texts() -> Vec<LineText> {
    let text = |t: &str| LineText::Text(t.into());
    vec![
        text("AVAWOA VO"),
        text("a\u{301}\u{301} a\u{323}\u{301} \u{e1}\u{301} O\u{301}V"),
        text("fi\u{301} f\u{301}i"),
        text("ГВА ВГ"),
        LineText::Glyphs(["f_i.liga", "acutecomb", "a.alt", "acutecomb", "A", "V"].map(String::from).to_vec()),
    ]
}

fn places() -> Vec<Place> {
    vec![Place::Master("thin".into()), Place::Master("black".into()), Place::Instance(0), Place::Location(vec![250.0]), Place::Location(vec![777.0])]
}

/// (glyph or missing character, item, x, y, advance) of one glyph.
type Placed = (String, usize, f64, f64, f64);

/// Where every glyph of every line stands.
fn places_of(lines: &[StringLine]) -> Vec<Vec<Placed>> {
    lines.iter().map(|l| l.glyphs.iter().map(|g| (name_of(&g.shown), g.item, g.x, g.y, g.advance)).collect()).collect()
}

fn name_of(shown: &Shown) -> String {
    match shown {
        Shown::Glyph(name) => name.to_string(),
        Shown::Missing(c) => format!("missing {c:?}"),
    }
}

/// `texts` shaped with a full build of the document's font made for this call.
fn from_a_full_build(s: &Session, place: &Place, texts: &[LineText]) -> Vec<StringLine> {
    let mut font = Font::clone(&s.doc().unwrap().font);
    let options = build_options(s).unwrap();
    let built = match place {
        Place::Master(m) => layout_font_with(&font, m, PreviewKind::Full, &options),
        Place::Instance(i) => instance_layout_font_of(&font, *i, PreviewKind::Full, &options),
        Place::Location(at) => {
            let location = font.axes.at(at.iter().copied());
            Arc::make_mut(&mut font.instances).push(Instance { name: "There".into(), location, ..Instance::default() });
            instance_layout_font_of(&font, 1, PreviewKind::Full, &options)
        }
    };
    let shaper = shaper_of(&built.unwrap()).unwrap();
    let reach = |line: &LineText| -> Vec<Reach> {
        match line {
            LineText::Text(t) => {
                t.chars().zip(shaper.nominal(t.chars())).map(|(c, g)| if g.is_some() { Reach::Glyph(c) } else { Reach::Missing(c) }).collect()
            }
            LineText::Glyphs(names) => {
                names.iter().map(|n| shaper.char_of(&font, n, None).map_or(Reach::Missing('\u{FFFD}'), Reach::Glyph)).collect()
            }
        }
    };
    let look = Look { shaper: &shaper, language: None, features: &[], advance: &|_| None, units_per_em: f64::from(font.units_per_em) };
    texts.iter().map(|t| shape_string(&reach(t), None, &look)).collect()
}

fn check(s: &mut Session, what: &str) {
    for place in places() {
        let live = lines(s, &LinesAsk::new(texts(), place.clone())).unwrap();
        assert!(live.shaped, "{what}, {place:?}: {:?}", live.message);
        assert_eq!(places_of(&live.lines), places_of(&from_a_full_build(s, &place, &texts())), "{what}, {place:?}");
    }
}

fn layer<'a>(g: &'a mut Glyph, master: &str) -> &'a mut Layer {
    g.layers.iter_mut().find(|l| l.id == master).unwrap()
}

fn move_anchor(f: &mut Font, glyph: &str, anchor: &str, by: (f64, f64)) {
    let mut g = f.glyphs.get_mut(glyph).unwrap();
    let a = layer(&mut g, "thin").anchors.iter_mut().find(|a| a.name == anchor).unwrap();
    (a.x, a.y) = (a.x + by.0, a.y + by.1);
}

fn kern(f: &mut Font, first: &str, second: &str, value: f64) {
    for master in MASTERS {
        Arc::make_mut(&mut f.kerning).ltr.set(master, first, second, value);
    }
}

/// An edit, whether it takes a build, and what it does.
type Edit = (&'static str, bool, fn(&mut Font));

const EDITS: &[Edit] = &[
    ("an outline", false, |f| layer(&mut f.glyphs.get_mut("A").unwrap(), "thin").shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 9.0, 9.0))]),
    ("a side", false, |f| layer(&mut f.glyphs.get_mut("A").unwrap(), "thin").width += 37.0),
    ("a side of a component's glyph", false, |f| layer(&mut f.glyphs.get_mut("a").unwrap(), "black").width -= 11.0),
    ("an anchor of a letter and of what is composed of it", false, |f| move_anchor(f, "a", "top", (13.0, 40.0))),
    ("an anchor of a mark", false, |f| move_anchor(f, "acutecomb", "_top", (-7.0, 15.0))),
    ("the anchor a mark offers a mark", false, |f| move_anchor(f, "acutecomb", "top", (3.0, 60.0))),
    ("an anchor of a ligature's second part", false, |f| move_anchor(f, "f_i.liga", "top_2", (20.0, -30.0))),
    ("a component's place", false, |f| {
        layer(&mut f.glyphs.get_mut("aacute").unwrap(), "thin").shapes[1] = Shape::Component(Component::new("acutecomb", 170.0, 44.0));
    }),
    ("a kerning value of groups", false, |f| kern(f, "@MMK_L_A", "@MMK_R_V", -133.0)),
    ("a kerning value of glyphs", false, |f| kern(f, "A", "W", 21.0)),
    ("an exception to 0", false, |f| kern(f, "A", "W", 0.0)),
    ("a new pair in a kerned script", false, |f| kern(f, "O", "@MMK_R_V", -9.0)),
    ("a new pair in one master", false, |f| Arc::make_mut(&mut f.kerning).ltr.set("black", "O", "A", -50.0)),
    ("the first pair of a script", true, |f| kern(f, "Ge-cy", "Ve-cy", -25.0)),
    ("a removed pair", true, |f| {
        for master in MASTERS {
            Arc::make_mut(&mut f.kerning).ltr.remove(master, "A", "W");
        }
    }),
    ("a new glyph", true, |f| f.glyphs.push(glyph("T", Some('T'), 500.0, &[]))),
    ("a renamed glyph", true, |f| f.glyphs.get_mut("W").unwrap().name = "W.new".into()),
    ("a glyph in a group", true, |f| f.glyphs.get_mut("O").unwrap().kern_groups.left = Some("V".into())),
    ("a new anchor", true, |f| {
        for l in &mut f.glyphs.get_mut("O").unwrap().layers {
            l.anchors.push(Anchor::new("bottom", 350.0, 0.0));
        }
    }),
    ("a changed feature", true, |f| Arc::make_mut(&mut f.features).features[0].code = "sub a a by f_i.liga; sub A V by O;".into()),
];

/// The live line is the full build's after each edit, after a second one on top, and after undoing both.
#[test]
fn a_live_line_is_the_full_builds_line() {
    let mut s = Session::new();
    s.add_document(font(), None).unwrap();
    check(&mut s, "as opened");
    assert_eq!(builds(&s), 1, "one build serves every place");
    for (what, takes_build, edit) in EDITS {
        let before = builds(&s);
        s.edit(what, |f| {
            edit(f);
            Ok(())
        })
        .unwrap();
        check(&mut s, what);
        assert_eq!(builds(&s) > before, *takes_build, "{what}: {} builds", builds(&s) - before);
        let edited = builds(&s);
        s.edit("a side on top", |f| {
            layer(&mut f.glyphs.get_mut("V").unwrap(), "black").width += 5.0;
            Ok(())
        })
        .unwrap();
        check(&mut s, &format!("{what} and a side"));
        for _ in 0..2 {
            s.execute("edit.undo", &json!({})).unwrap();
        }
        check(&mut s, &format!("{what}, undone"));
        assert_eq!(builds(&s), edited, "{what}: a side on top and undo take no build");
    }
}

/// Beside automatic feature code too: a value, a pair and an outline take no build, and where the stored code did not
/// follow a new or a renamed glyph a line is shaped as an export writes the code.
#[test]
fn a_line_follows_the_automatic_code_an_export_writes() {
    let mut f = font();
    let features = Arc::make_mut(&mut f.features);
    features.features[0].automatic = true;
    let systems = Snippet { name: "Languagesystems".into(), code: "languagesystem DFLT dflt;\n".into(), automatic: true, ..Snippet::default() };
    features.prefixes.push(systems);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    check(&mut s, "as opened");
    assert_eq!(names(&mut s, "fi"), ["f_i.liga"]);
    let opened = builds(&s);
    for (what, _, edit) in
        EDITS.iter().filter(|(what, ..)| ["an outline", "a kerning value of groups", "a new pair in a kerned script"].contains(what))
    {
        s.edit(what, |f| {
            edit(f);
            Ok(())
        })
        .unwrap();
        check(&mut s, what);
        assert_eq!(builds(&s), opened, "{what}");
    }
    // A ligature that the stored code does not have, and one that it has and an export no longer writes.
    s.edit("a ligature", |f| {
        f.glyphs.push(glyph("f_f", None, 610.0, &[]));
        Ok(())
    })
    .unwrap();
    check(&mut s, "a ligature");
    assert_eq!(names(&mut s, "ff"), ["f_f"]);
    s.edit("a rename", |f| {
        f.glyphs.get_mut("f").unwrap().name = "eff".into();
        Ok(())
    })
    .unwrap();
    check(&mut s, "a rename");
    assert_eq!(names(&mut s, "fi"), ["eff", "i"]);
}

/// The glyphs a live line of `text` shows in the first master.
fn names(s: &mut Session, text: &str) -> Vec<String> {
    let ask = LinesAsk::new(vec![LineText::Text(text.into())], Place::Master("thin".into()));
    lines(s, &ask).unwrap().lines[0].glyphs.iter().map(|g| name_of(&g.shown)).collect()
}

/// A window's question writes no automatic code. The drawings of figures that say in which style the plain ones are
/// drawn take a build, which writes it; no other drawing does.
#[test]
fn a_window_asks_for_lines_without_writing_the_automatic_code() {
    let mut f = font();
    Arc::make_mut(&mut f.features).features[0].automatic = true;
    for (name, unicode) in [("zero", Some('0')), ("zero.lf", None), ("zero.tf", None)] {
        f.glyphs.push(glyph(name, unicode, 540.0, &[]));
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let place = Place::Master("thin".into());
    let ask = LinesAsk::new(texts(), place.clone());
    lines(&mut s, &ask).unwrap();
    let written = |s: &Session| s.automatic_code_of(s.doc().unwrap()).count();
    let opened = written(&s);
    for (name, answered) in [("A", true), ("zero.lf", false)] {
        s.edit("an outline", |f| {
            layer(&mut f.glyphs.get_mut(name).unwrap(), "thin").shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 9.0, 9.0))];
            Ok(())
        })
        .unwrap();
        assert_eq!(lines_now(&mut s, &ask).unwrap().is_ok(), answered, "{name}");
        assert_eq!(written(&s), opened, "{name}");
    }
    let live = lines(&mut s, &ask).unwrap();
    assert!(written(&s) > opened);
    assert_eq!(places_of(&live.lines), places_of(&from_a_full_build(&s, &place, &texts())));
}

/// While a figure is dragged whose drawing the automatic code goes by, its lines go on with the code there is, at the
/// widths of now, and no step takes a build. The end of the drag takes one, though the font stays as the last step left it.
#[test]
fn a_drag_of_a_measured_figure_takes_one_build_at_its_end() {
    let mut f = font();
    let lnum = Snippet { name: "lnum".into(), code: "sub zero.osf by zero.lf;\n".into(), automatic: true, ..Snippet::default() };
    Arc::make_mut(&mut f.features).features.push(lnum);
    // The plain zero is drawn like the lining one, so lnum leaves it alone.
    for (name, unicode, width) in [("zero", Some('0'), 540.0), ("zero.lf", None, 540.0), ("zero.tf", None, 600.0), ("zero.osf", None, 500.0)] {
        f.glyphs.push(glyph(name, unicode, width, &[]));
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let texts = vec![LineText::Text("0".into()), LineText::Glyphs(vec!["zero.lf".into()])];
    let mut ask = LinesAsk::new(texts, Place::Master("thin".into()));
    ask.features = vec![FeatureSetting { tag: glyphcraft_textlayout::tag("lnum").unwrap(), value: 1, range: None }];
    let zero = |lines: &Lines| name_of(&lines.lines[0].glyphs[0].shown);
    assert_eq!(zero(&lines(&mut s, &ask).unwrap()), "zero");
    let opened = builds(&s);
    let written = |s: &Session| s.automatic_code_of(s.doc().unwrap()).count();
    let at_first = written(&s);

    let drag = |s: &mut Session| {
        s.begin("Move Node").unwrap();
        for step in 1..=5 {
            let width = 540.0 + 10.0 * f64::from(step);
            let steps = json!([
                {"command": "path.addRectangle", "params": {"glyph": "zero.lf", "layer": "thin", "x": 30, "y": 600, "width": 40, "height": 10 * step}},
                {"command": "spacing.setWidth", "params": {"glyphs": ["zero.lf"], "layer": "thin", "value": width}},
            ]);
            s.preview("command.batch", &json!({"steps": steps})).unwrap();
            let Ok(now) = lines_now(s, &ask).unwrap() else { panic!("step {step} takes a build") };
            assert!(now.passing);
            assert_eq!((zero(&now).as_str(), now.lines[1].glyphs[0].advance), ("zero", width));
        }
    };
    drag(&mut s);
    assert_eq!((builds(&s), written(&s)), (opened, at_first));
    let revision = s.doc().unwrap().revision;
    assert!(s.commit().unwrap());
    assert_eq!(s.doc().unwrap().revision, revision, "the revision does not say that the drag is over");
    let Err(wanted) = lines_now(&mut s, &ask).unwrap() else { panic!("the code was not looked at again") };
    let built = wanted.run().unwrap();
    keep_built(&mut s, built);
    let Ok(after) = lines_now(&mut s, &ask).unwrap() else { panic!("a second build") };
    assert_eq!(zero(&after), "zero.tf", "drawn like no other, the plain zero is an oldstyle one");
    let mut fresh = Session::new();
    fresh.add_document(Font::clone(&s.doc().unwrap().font), None).unwrap();
    assert_eq!(after, lines(&mut fresh, &ask).unwrap());

    // A drag taken back and an undo find the build of the font they give back.
    s.execute("edit.undo", &json!({})).unwrap();
    for _ in 0..2 {
        let Ok(before) = lines_now(&mut s, &ask).unwrap() else { panic!("the first build is still there") };
        assert_eq!((zero(&before).as_str(), before.passing), ("zero", false));
        drag(&mut s);
        s.cancel().unwrap();
    }
    assert_eq!(builds(&s), opened + 1);
}

/// The language systems that automatic code lists are those of the scripts that kern in any master. A line of the first
/// master stands after a pair that only that one got, of a script it kerned before; the first pair of a script in another
/// master takes a build, whatever the first master kerns.
#[test]
fn a_first_pair_in_another_master_takes_a_build_where_automatic_code_lists_the_scripts() {
    let mut f = font();
    let listed = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\n".into();
    let prefix = Snippet { name: "Languagesystems".into(), code: listed, automatic: true, ..Snippet::default() };
    Arc::make_mut(&mut f.features).prefixes.push(prefix);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let place = Place::Master("thin".into());
    let ask = LinesAsk::new(texts(), place.clone());
    lines(&mut s, &ask).unwrap();
    for (master, first, second, answered) in
        [("thin", "O", "@MMK_R_V", true), ("black", "Ge-cy", "Ve-cy", false), ("thin", "Ge-cy", "Ve-cy", false), ("thin", "Ve-cy", "Ge-cy", true)]
    {
        s.edit("a pair", |f| {
            Arc::make_mut(&mut f.kerning).ltr.set(master, first, second, -25.0);
            Ok(())
        })
        .unwrap();
        assert_eq!(lines_now(&mut s, &ask).unwrap().is_ok(), answered, "{first} {second} in {master}");
        let live = lines(&mut s, &ask).unwrap();
        assert_eq!(places_of(&live.lines), places_of(&from_a_full_build(&s, &place, &texts())), "{first} {second} in {master}");
    }
}

/// While a font is built after an edit, a line stands as the last one shaped it: joined, with its marks, at the widths of
/// now. A line that font cannot show is left out.
#[test]
fn until_the_next_build_a_line_stands_as_the_last_one_shaped_it() {
    let mut s = Session::new();
    s.add_document(font(), None).unwrap();
    let text = |t: &str| LineText::Text(t.into());
    let ask = |place: Place| LinesAsk::new(vec![text("fi\u{301}"), text("AVT"), text("OW")], place);
    assert_eq!(lines_before(&mut s, &ask(Place::Master("thin".into()))).unwrap(), vec![None, None, None], "nothing was built yet");
    for place in places() {
        lines(&mut s, &ask(place)).unwrap();
    }
    s.edit("a new letter, a wider one and one less", |f| {
        f.glyphs.push(glyph("T", Some('T'), 500.0, &[]));
        for l in &mut f.glyphs.get_mut("f_i.liga").unwrap().layers {
            l.width += 40.0;
        }
        f.glyphs.get_mut("W").unwrap().name = "W.new".into();
        Ok(())
    })
    .unwrap();
    let mut before = |place: &Place| {
        assert!(lines_now(&mut s, &ask(place.clone())).unwrap().is_err(), "{place:?}: the edit takes a build");
        lines_before(&mut s, &ask(place.clone())).unwrap()
    };
    let before: Vec<_> = places().iter().map(&mut before).collect();
    for (place, before) in places().into_iter().zip(before) {
        assert!(before[1].is_none() && before[2].is_none(), "{place:?}: a letter it lacks, and one that is gone");
        let after = lines(&mut s, &ask(place.clone())).unwrap();
        assert_eq!(places_of(&[before[0].clone().unwrap()]), places_of(&after.lines[..1]), "{place:?}");
    }
}

/// A letter whose form changes along the axis, and code that reads the axis: each place has its own build.
#[test]
fn a_place_with_forms_of_its_own_is_built() {
    let mut f = font();
    Arc::make_mut(&mut f.features).features.push(Snippet {
        name: "ss02".into(),
        code: "pos A (wght=100:10 wght=900:90);".into(),
        ..Snippet::default()
    });
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    check(&mut s, "a variable value");
    let before = builds(&s);
    s.edit("a side", |f| {
        layer(&mut f.glyphs.get_mut("A").unwrap(), "thin").width += 37.0;
        Ok(())
    })
    .unwrap();
    check(&mut s, "a variable value and a side");
    assert_eq!(builds(&s), before);
}

/// Code that includes files: a build is kept while the files stay as they are, and serves every place.
#[test]
fn a_build_with_included_files_is_kept_until_one_changes() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-text-lines-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("more.fea"), "sub f i by f_i.liga; # (a note)\n").unwrap();
    let mut f = font();
    Arc::make_mut(&mut f.features).features[0].code = "include(more.fea);".into();
    let mut s = Session::new();
    s.add_document(f, Some(dir.join("Lines.glyphcraft"))).unwrap();
    let widen = |s: &mut Session| {
        s.edit("a side", |f| {
            layer(&mut f.glyphs.get_mut("A").unwrap(), "thin").width += 37.0;
            Ok(())
        })
        .unwrap();
    };
    check(&mut s, "included");
    widen(&mut s);
    check(&mut s, "included and a side");
    assert_eq!(builds(&s), 1);
    std::fs::write(dir.join("more.fea"), "sub f i by f_i.liga; sub A V by O;\n").unwrap();
    // What another program writes counts from the next look at the disk on.
    s.look_again();
    widen(&mut s);
    check(&mut s, "another file and a side");
    assert_eq!(builds(&s), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A designspace's rule swaps two glyphs from 600 on: the places below share a build, the ones above have their own,
/// which follows the glyph the line does not name.
#[test]
fn a_place_where_a_rule_swaps_glyphs_is_built() {
    let mut f = font();
    f.source.format = SourceFormat::Designspace;
    let document = r#"<designspace format="5.0"><rules><rule name="heavy"><conditionset><condition name="Weight" minimum="600" maximum="900"/></conditionset><sub name="a" with="a.alt"/></rule></rules></designspace>"#;
    Arc::make_mut(&mut f.extra).insert(Family::Designspace, "document", Value::String(document.into()));
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    check(&mut s, "a rule");
    assert_eq!(builds(&s), 2);
    s.edit("a side of the other glyph", |f| {
        layer(&mut f.glyphs.get_mut("a.alt").unwrap(), "thin").width += 37.0;
        Ok(())
    })
    .unwrap();
    let (heavy, alone) = (Place::Location(vec![777.0]), vec![LineText::Text("aa\u{301}V".into())]);
    let live = lines(&mut s, &LinesAsk::new(alone.clone(), heavy.clone())).unwrap();
    assert_eq!(places_of(&live.lines), places_of(&from_a_full_build(&s, &heavy, &alone)));
    check(&mut s, "a rule and a side");
    assert_eq!(builds(&s), 2);
}

/// A font without feature code, kerning and marks has no layout tables: an edit takes no build, the first pair does.
#[test]
fn a_font_without_layout_tables_is_followed() {
    let mut f = font();
    f.kerning = Arc::default();
    f.features = Arc::default();
    let names: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    for name in names {
        f.glyphs.get_mut(&name).unwrap().layers.iter_mut().for_each(|l| l.anchors.clear());
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    check(&mut s, "nothing");
    s.edit("a side", |f| {
        layer(&mut f.glyphs.get_mut("A").unwrap(), "thin").width += 37.0;
        Ok(())
    })
    .unwrap();
    check(&mut s, "nothing and a side");
    assert_eq!(builds(&s), 1);
    s.edit("the first pair", |f| {
        kern(f, "A", "V", -20.0);
        Ok(())
    })
    .unwrap();
    check(&mut s, "the first pair");
    assert_eq!(builds(&s), 2);
}

/// A change to the font that makes the marks hold.
type Cure<'a> = &'a dyn Fn(&mut Font);

/// Generated marks go to the language systems of the feature code, and a shaper reads `GPOS` for Hebrew text only under
/// `hebr`: without that record the marks are loose. The line shows that and says why, and says nothing once the code
/// lists the script or a pair is kerned.
#[test]
fn hebrew_marks_without_a_record_of_the_script_say_why_they_are_loose() {
    let listed = "languagesystem hebr dflt;";
    let list = |f: &mut Font| {
        let code = format!("languagesystem DFLT dflt;\n{listed}");
        Arc::make_mut(&mut f.features).prefixes.push(Snippet { name: "Languagesystems".into(), code, ..Snippet::default() });
    };
    let kern_bet = |f: &mut Font| {
        for master in MASTERS {
            Arc::make_mut(&mut f.kerning).rtl.set(master, "bet-hb", "bet-hb", -20.0);
        }
    };
    let cures: [(&str, Cure<'_>); 2] = [("listed", &list), ("kerned", &kern_bet)];
    for (what, cure) in cures {
        let mut f = font();
        f.kerning = Arc::default();
        f.glyphs.push(glyph("bet-hb", Some('\u{5d1}'), 600.0, &[("bottom", 310.0, 0.0)]));
        f.glyphs.push(glyph("patah-hb", Some('\u{5b7}'), 0.0, &[("_bottom", 137.0, 0.0)]));
        let mut s = Session::new();
        s.add_document(f, None).unwrap();
        let ask = |s: &mut Session| lines(s, &LinesAsk::new(vec![LineText::Text("\u{5d1}\u{5b7}".into())], Place::Master("thin".into()))).unwrap();
        let held = |out: &glyphcraft_engine::cmd::text_preview_lines::Lines| out.lines[0].glyphs.iter().any(|g| g.on.is_some());
        let loose = ask(&mut s);
        assert!(loose.shaped && !held(&loose), "{what}");
        assert!(loose.message.as_ref().is_some_and(|m| m.contains(listed)), "{what}: {:?}", loose.message);
        s.edit("the script's record", |f| {
            cure(f);
            Ok(())
        })
        .unwrap();
        let held_now = ask(&mut s);
        assert!(held(&held_now) && held_now.message.is_none(), "{what}: {:?}", held_now.message);
    }
}

/// The first pair of a script the code does not list, and a change of it: every mark stays where it is, on its letter,
/// on another mark or in the letter the font has for both, and the gap is narrower by the value.
#[test]
fn a_first_pair_leaves_the_marks_on_their_letters() {
    // The place in the line of the glyph a mark stands on, that glyph's anchor, and the way from it to the mark.
    type On = (usize, String, (f64, f64));
    let mut f = font();
    f.kerning = Arc::default();
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let place = Place::Master("thin".into());
    let word = [LineText::Text("A\u{301}AVa\u{323}\u{301}O\u{301}\u{301}".into())];
    let line = |s: &mut Session| lines(s, &LinesAsk::new(word.to_vec(), place.clone())).unwrap();
    let standing = |l: &StringLine| -> Vec<(String, Option<On>)> {
        let on = |g: &StringGlyph| g.on.as_ref().map(|on| (on.glyph, on.anchor.clone(), on.offset));
        l.glyphs.iter().map(|g| (name_of(&g.shown), on(g))).collect()
    };
    // A shaper joins the acute to its `a` across the dot below, with and without a pair: the font has `aacute`. It has no
    // letter for the other marks.
    let expected: Vec<(String, Option<On>)> = [
        ("A", None),
        ("acutecomb", Some((0, "top", (200.0, 200.0)))),
        ("A", None),
        ("V", None),
        ("aacute", None),
        ("dotbelowcomb", Some((4, "bottom", (150.0, 0.0)))),
        ("O", None),
        ("acutecomb", Some((6, "top", (250.0, 200.0)))),
        ("acutecomb", Some((7, "top", (0.0, 200.0)))),
    ]
    .map(|(name, on)| (name.to_string(), on.map(|(glyph, anchor, offset)| (glyph, anchor.to_string(), offset))))
    .to_vec();
    let before = line(&mut s).lines;
    assert_eq!(standing(&before[0]), expected, "without a pair");
    for value in [-20.0, -80.0] {
        s.edit("a pair", |f| {
            kern(f, "A", "V", value);
            Ok(())
        })
        .unwrap();
        let after = line(&mut s);
        assert_eq!((standing(&after.lines[0]), after.message), (expected.clone(), None), "{value}");
        assert_eq!(after.lines[0].length - before[0].length, value);
        assert_eq!(places_of(&after.lines), places_of(&from_a_full_build(&s, &place, &word)), "{value}");
    }
}

/// Without a `mark` feature a shaper puts a Hebrew letter and its point together where the font has a glyph for both.
/// After an edit the letter and the point still stand apart, the marks on their letters and the pair beside a point
/// kerned.
#[test]
fn hebrew_points_stay_on_their_letters_after_an_edit() {
    type Letter = (&'static str, char, f64, &'static [(&'static str, f64, f64)]);
    let letters: [Letter; 8] = [
        ("shin-hb", '\u{5e9}', 700.0, &[("right", 600.0, 540.0), ("bottom", 340.0, 0.0)]),
        ("lamed-hb", '\u{5dc}', 510.0, &[]),
        ("vav-hb", '\u{5d5}', 260.0, &[("top", 130.0, 540.0)]),
        ("shindot-hb", '\u{5c1}', 0.0, &[("_right", 84.0, 540.0)]),
        ("qamats-hb", '\u{5b8}', 0.0, &[("_bottom", 139.0, 0.0)]),
        ("holam-hb", '\u{5b9}', 0.0, &[("_top", 90.0, 540.0)]),
        ("shinshindot-hb", '\u{fb2a}', 700.0, &[]),
        ("vavholam-hb", '\u{fb4b}', 260.0, &[]),
    ];
    let mut f = font();
    for (name, c, width, anchors) in letters {
        f.glyphs.push(glyph(name, Some(c), width, anchors));
    }
    let code = "languagesystem DFLT dflt;\nlanguagesystem hebr dflt;".into();
    Arc::make_mut(&mut f.features).prefixes.push(Snippet { name: "Languagesystems".into(), code, ..Snippet::default() });
    let set = |f: &mut Font, value: f64| {
        for master in MASTERS {
            Arc::make_mut(&mut f.kerning).rtl.set(master, "lamed-hb", "vav-hb", value);
        }
    };
    set(&mut f, -20.0);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let place = Place::Master("thin".into());
    let word = [LineText::Text("\u{5e9}\u{5c1}\u{5b8}\u{5dc}\u{5d5}\u{5b9}".into())];
    let line = |s: &mut Session| lines(s, &LinesAsk::new(word.to_vec(), place.clone())).unwrap().lines;
    let before = line(&mut s);
    assert_eq!(before[0].glyphs.iter().filter(|g| g.on.is_some()).count(), 3, "{before:?}");
    s.edit("a kerning value", |f| {
        set(f, -80.0);
        Ok(())
    })
    .unwrap();
    let after = line(&mut s);
    assert_eq!(builds(&s), 1, "the kept build is followed");
    assert_eq!(places_of(&after), places_of(&from_a_full_build(&s, &place, &word)));
    assert_eq!(before[0].length - after[0].length, 60.0, "the gap is narrower by the change");
    // Each mark stands where it stood on its letter.
    let held = |l: &[StringLine]| l[0].glyphs.iter().filter_map(|g| g.on.as_ref().map(|on| (g.item, on.offset))).collect::<Vec<_>>();
    assert_eq!(held(&after), held(&before));
}

/// `U+200D` joins the letters beside it in a font without a glyph for it, in `text` as in `lines`.
#[test]
fn a_joiner_the_font_lacks_draws_nothing() {
    let mut s = Session::new();
    s.add_document(font(), None).unwrap();
    let out = s.execute("textPreview.layout", &json!({"text": "A\u{200d}V"})).unwrap();
    let glyphs = out["lines"][0]["glyphs"].as_array().unwrap();
    assert_eq!(glyphs.iter().map(|g| g["name"].as_str()).collect::<Vec<_>>(), [Some("A"), Some("V")], "{out}");
}

/// How long lines take after an edit in a font of 20,000 glyphs, beside a full build. Run by hand:
/// `cargo test -p glyphcraft-engine --test engine text_lines::timing -- --ignored --nocapture`.
#[test]
#[ignore = "prints times"]
fn timing() {
    let mut f = font();
    for i in 0..20_000u32 {
        f.glyphs.push(glyph(&format!("uni{:04X}", 0x4E00 + i), char::from_u32(0x4E00 + i), 1000.0, &[]));
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    let mut timed = |what: &str, edit: fn(&mut Font, f64)| {
        for place in [Place::Master("thin".into()), Place::Location(vec![300.0])] {
            let mut total = 0.0;
            for i in 0..10 {
                s.edit(what, |f| {
                    edit(f, f64::from(i));
                    Ok(())
                })
                .unwrap();
                let from = Instant::now();
                assert!(lines(&mut s, &LinesAsk::new(texts(), place.clone())).unwrap().shaped);
                total += from.elapsed().as_secs_f64() * 100.0;
            }
            println!("{what}, {place:?}: {total:.1} ms a call, {} builds so far", builds(&s));
        }
    };
    timed("first calls", |_, _| {});
    timed("a side", |f, i| layer(&mut f.glyphs.get_mut("A").unwrap(), "thin").width = 600.0 + i);
    timed("an anchor", |f, i| move_anchor(f, "a", "top", (i, i)));
    timed("a kerning value", |f, i| kern(f, "@MMK_L_A", "@MMK_R_V", -40.0 - i));
    let from = Instant::now();
    from_a_full_build(&s, &Place::Master("thin".into()), &texts());
    println!("a full build and the lines: {:.1} ms", from.elapsed().as_secs_f64() * 1000.0);
}

/// How long a word takes at each master after an edit of one of its letters in the font at `GLYPHCRAFT_LINES_FONT`. Run
/// by hand: `cargo test -p glyphcraft-engine --test engine text_lines::timing_of_a_file -- --ignored --nocapture`.
#[test]
#[ignore = "prints times of a font named in the environment"]
fn timing_of_a_file() {
    let Ok(path) = std::env::var("GLYPHCRAFT_LINES_FONT") else {
        eprintln!("GLYPHCRAFT_LINES_FONT names no font: skipped");
        return;
    };
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let texts = || vec![LineText::Text("Hamburgefonstiv AVATAR".into())];
    for round in 0..4 {
        for (i, master) in masters.iter().enumerate() {
            let before = builds(&s);
            let from = Instant::now();
            let out = lines(&mut s, &LinesAsk::new(texts(), Place::Master(master.clone()))).unwrap();
            let ms = from.elapsed().as_secs_f64() * 1000.0;
            println!("round {round}, master {i}: {ms:.1} ms, {} builds, shaped {}", builds(&s) - before, out.shaped);
        }
        s.edit("a side", |f| {
            f.glyphs.get_mut("a").unwrap().layers[0].width += 1.0;
            Ok(())
        })
        .unwrap();
    }
}

/// A letter with another form from 600 on, which only a feature puts into the line, has at a master in that range the
/// width and the anchors of the form that is drawn: as the line at the location of the master has it. A letter that
/// cannot be made there keeps the width of the master and takes nothing from the others.
#[test]
fn a_letter_a_feature_puts_in_has_the_width_of_its_form_for_a_range() {
    let mut f = font();
    let alternates = |g: &mut Glyph| {
        for (master, width) in [("thin", 1000.0), ("black", 1100.0)] {
            let mut layer = g.layer(master).unwrap().clone();
            layer.id = format!("{master}-range");
            layer.width = width;
            layer.anchors = vec![Anchor::new("bottom", width / 2.0, -100.0)];
            layer.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_engine::model::AxisRule { min: Some(600.0), max: None }]);
            g.layers.push(layer);
        }
    };
    alternates(&mut f.glyph_mut("a.alt").unwrap());
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    // With an acute the letter would be the one the font has for both.
    let ask = |place: Place| {
        let mut ask = LinesAsk::new(vec![LineText::Text("a\u{323}V".into())], place);
        ask.features =
            vec![glyphcraft_textlayout::shaping::FeatureSetting { tag: glyphcraft_textlayout::tag("ss01").unwrap(), value: 1, range: None }];
        ask
    };
    let widths = |s: &mut Session, ask: &LinesAsk| -> Vec<(String, f64)> {
        let out = lines(s, ask).unwrap();
        assert!(out.shaped, "{:?}", out.message);
        out.lines[0].glyphs.iter().filter(|g| name_of(&g.shown) != "dotbelowcomb").map(|g| (name_of(&g.shown), g.advance)).collect()
    };
    let row = |a: f64, v: f64| vec![("a.alt".to_string(), a), ("V".to_string(), v)];
    let black = ask(Place::Master("black".into()));
    assert_eq!(widths(&mut s, &black), row(1100.0, 640.0));
    assert_eq!(widths(&mut s, &ask(Place::Master("thin".into()))), row(480.0, 560.0), "outside the range");
    let there = lines(&mut s, &ask(Place::Location(vec![900.0]))).unwrap();
    assert_eq!(places_of(&lines(&mut s, &black).unwrap().lines), places_of(&there.lines), "the mark stands on the form too");
    let as_drawn = LinesAsk { forms: false, ..black.clone() };
    assert_eq!(widths(&mut s, &as_drawn), row(560.0, 640.0), "a caller that draws the master itself");

    s.edit("V no longer blends", |font| {
        let mut glyph = font.glyph_mut("V")?;
        let Some(Shape::Path(path)) = glyph.layer_mut("thin").unwrap().shapes.first_mut() else { panic!("no path") };
        path.nodes.pop();
        Ok(())
    })
    .unwrap();
    assert_eq!(widths(&mut s, &black), row(1100.0, 640.0), "beside a letter that cannot be made");
}

/// A line of the finished font has a glyph whose drawing is left out as a style there does: its width, so that the next one stands
/// where it does in the style, and the marks on it. A line of the drawings has the drawing.
#[test]
fn a_line_of_the_finished_font_stands_as_in_the_style() {
    let mut s = Session::new();
    s.add_document(font(), None).unwrap();
    s.execute("glyph.setSourceActive", &json!({"glyph": "a", "source": "black", "active": false})).unwrap();
    let ask = |place: Place, finished: bool| LinesAsk { finished, ..LinesAsk::new(vec![LineText::Text("a\u{323}V\u{e1}V".into())], place) };
    let black = || Place::Master("black".into());
    let drawn = lines(&mut s, &ask(black(), false)).unwrap().lines;
    let style = lines(&mut s, &ask(Place::Location(vec![900.0]), false)).unwrap().lines;
    let finished = lines(&mut s, &ask(black(), true)).unwrap().lines;
    let v = |lines: &[StringLine]| lines[0].glyphs.iter().find(|g| name_of(&g.shown) == "V").unwrap().x;
    assert_eq!((v(&drawn), v(&finished)), (580.0, 500.0));
    assert_eq!(places_of(&finished), places_of(&style));
    let thin = |s: &mut Session, finished: bool| places_of(&lines(s, &ask(Place::Master("thin".into()), finished)).unwrap().lines);
    assert_eq!(thin(&mut s, true), thin(&mut s, false), "nothing is left out there");
}

/// What follows a left-out drawing stands as an export has it, though the glyph it follows is not in the line: a side with a
/// key, and letters in a row with the kerning between them. A view of the place has the same width.
#[test]
fn what_follows_a_left_out_drawing_stands_as_in_an_export() {
    let mut f = font();
    f.glyph_mut("O").unwrap().info.metrics_keys.right = Some("=a".into());
    let mut row = glyph("a_a", None, 980.0, &[]);
    for (l, (second, width)) in row.layers.iter_mut().zip([(480.0, 980.0), (520.0, 1100.0)]) {
        l.shapes = [0.0, second].map(|x| Shape::Component(Component::new("a", x, 0.0))).to_vec();
        l.width = width;
    }
    f.glyphs.push(row);
    let ltr = &mut Arc::make_mut(&mut f.kerning).ltr;
    ltr.set("thin", "a", "a", -20.0);
    ltr.set("black", "a", "a", -60.0);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s.execute("glyph.setSourceActive", &json!({"glyph": "a", "source": "black", "active": false})).unwrap();
    let texts = || ["O", "a_a"].map(|name| LineText::Glyphs(vec![name.to_string()])).to_vec();
    let heavy = || Place::Location(vec![900.0]);
    for place in [Place::Master("thin".into()), Place::Location(vec![777.0]), Place::Instance(0), heavy()] {
        let live = lines(&mut s, &LinesAsk::new(texts(), place.clone())).unwrap();
        assert_eq!(places_of(&live.lines), places_of(&from_a_full_build(&s, &place, &texts())), "{place:?}");
    }
    let made = lines(&mut s, &LinesAsk::new(texts(), heavy())).unwrap();
    assert_eq!(made.lines.iter().map(|l| l.glyphs[0].advance).collect::<Vec<_>>(), [700.0, 940.0]);
    let view = s.location_view(&[900.0], &["aacute".to_string(), "O".to_string()]).unwrap();
    assert_eq!(["aacute", "O"].map(|name| view.glyph(name).unwrap().layers[0].width), [500.0, 700.0]);

    // O changes with the drawing of a, which is none of its components.
    let since = s.doc().unwrap().revision;
    s.execute("glyph.setSourceActive", &json!({"glyph": "a", "source": "black", "active": true})).unwrap();
    let out = s.execute("font.glyphOutlines", &json!({"glyphs": ["O", "V"], "location": {"wght": 900}, "since": since})).unwrap();
    assert_eq!([0, 1].map(|i| out["glyphs"][i]["unchanged"] == true), [false, true], "{out}");
}

/// Marks sit on a letter at the anchors of what is drawn there, in the shaped line and in the glyphs alike: a pinned part
/// passes on those of its own layer, a smart one those at its value, and an ordinary one beside them those of its glyph,
/// which has a drawing between the masters. So do one drawn at a location and one of a glyph with properties but no layers
/// for them. A backup changes nothing in this, nor do layers for a range the place is not in.
/// The letter itself sits on nothing: its accent makes no mark of it.
#[test]
fn marks_sit_at_the_anchors_of_the_parts_that_are_drawn() {
    let smart = |value: f64| {
        let mut part = Component::new("_bar", 0.0, 0.0);
        part.info.smart_values = vec![SmartValue { property: "Width".into(), value }];
        part
    };
    let pinned = |name: &str, x: f64, y: f64| {
        let mut part = Component::new(name, x, y);
        part.info.master_id = Some("black".into());
        part
    };
    let base = || Component::new("a", 0.0, 0.0);
    let placed = || {
        let mut part = base();
        part.set_location(&[("wght".to_string(), 400.0)].into());
        part
    };
    let accent = || Component::new("acutecomb", 130.0, 20.0);
    let of = |id: &str, master: &str, shapes: Vec<Shape>| {
        let mut l = Layer::new(master, 500.0);
        l.id = id.into();
        l.shapes = shapes;
        l
    };
    let backup = |shapes: Vec<Shape>| vec![of("backup", "thin", shapes)];
    let range = |parts: [[Component; 2]; 2]| -> Vec<Layer> {
        let layers = MASTERS.iter().zip(parts).map(|(master, parts)| {
            let mut l = of(&format!("{master}-range"), master, parts.map(Shape::Component).to_vec());
            l.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_engine::model::AxisRule { min: Some(600.0), max: None }]);
            l
        });
        layers.collect()
    };
    let smart_places = [[(150.0, 0.0), (230.0, 720.0)], [(187.5, 0.0), (245.0, 750.0)]];
    let plain_places = [[(250.0, 0.0), (230.0, 720.0)], [(300.0, 130.0), (245.0, 750.0)]];
    // The parts in Thin and in Black, the other layers, then where the marks below and above sit in Thin and at 400.
    type Case = (&'static str, [[Component; 2]; 2], Vec<Layer>, [[(f64, f64); 2]; 2]);
    const NO_POLES: &str = "with properties, but no layers for them";
    let cases: [Case; 11] = [
        ("drawn at a location", [[placed(), accent()], [placed(), accent()]], vec![], plain_places),
        (NO_POLES, [[base(), accent()], [base(), accent()]], vec![], plain_places),
        (
            "pinned",
            [[pinned("a", 0.0, 0.0), accent()], [pinned("a", 0.0, 0.0), accent()]],
            vec![],
            [[(290.0, 80.0), (230.0, 720.0)], [(290.0, 80.0), (245.0, 750.0)]],
        ),
        (
            "pinned in one master to the other",
            [[pinned("a", 0.0, 0.0), accent()], [base(), accent()]],
            vec![],
            [[(290.0, 80.0), (230.0, 720.0)], [(290.0, 80.0), (245.0, 750.0)]],
        ),
        ("smart", [[smart(25.0), accent()], [smart(75.0), accent()]], vec![], smart_places),
        (
            "smart, with a backup drawn as paths",
            [[smart(25.0), accent()], [smart(75.0), accent()]],
            backup(vec![Shape::Path(Path::rect(0.0, 0.0, 300.0, 500.0))]),
            smart_places,
        ),
        (
            "ordinary, with a backup that has a pinned part",
            [[base(), accent()], [base(), accent()]],
            backup([pinned("a", 0.0, 0.0), accent()].map(Shape::Component).to_vec()),
            plain_places,
        ),
        (
            "ordinary, with a smart part in a range",
            [[base(), accent()], [base(), accent()]],
            range([[base(), smart(25.0)], [base(), smart(75.0)]]),
            plain_places,
        ),
        (
            "ordinary, with a pinned part in a range",
            [[base(), accent()], [base(), accent()]],
            range([[pinned("a", 0.0, 0.0), accent()], [pinned("a", 0.0, 0.0), accent()]]),
            plain_places,
        ),
        (
            "smart, in a range too",
            [[smart(25.0), accent()], [smart(75.0), accent()]],
            range([[smart(50.0), accent()], [smart(100.0), accent()]]),
            smart_places,
        ),
        (
            "ordinary beside pinned",
            [[base(), pinned("acutecomb", 130.0, 20.0)], [base(), pinned("acutecomb", 130.0, 20.0)]],
            vec![],
            [[(250.0, 0.0), (270.0, 800.0)], [(300.0, 130.0), (270.0, 800.0)]],
        ),
    ];
    for (case, parts, others, places) in cases {
        let mut f = font();
        let mut bar = Glyph::new("_bar");
        let properties = vec![PartProperty {
            name: "Width".into(),
            bottom_value: 0.0,
            top_value: 100.0,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        }];
        bar.info.parts = properties.clone();
        for master in MASTERS {
            for (top, wide) in [(false, 100.0), (true, 300.0)] {
                let mut l = Layer::new(master, 500.0);
                l.id = if top { format!("{master}-wide") } else { master.into() };
                l.info.attrs.smart_poles = vec![SmartPole { property: "Width".into(), top }];
                l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, wide, 500.0))];
                l.anchors = vec![Anchor::new("bottom", wide, 0.0)];
                bar.layers.push(l);
            }
        }
        f.glyphs.push(bar);
        {
            let mut a = f.glyph_mut("a").unwrap();
            let mut between = a.layers[0].clone();
            between.id = "between".into();
            between.info.attrs.coordinates = PerAxis::as_read(vec![Some(400.0)]);
            between.anchors = vec![Anchor::new("top", 265.0, 550.0), Anchor::new("bottom", 300.0, 130.0)];
            a.layers.push(between);
            if case == NO_POLES {
                a.info.parts = properties.clone();
            }
        }
        for (layer, parts) in f.glyph_mut("aacute").unwrap().layers.iter_mut().zip(parts) {
            layer.shapes = parts.into_iter().map(Shape::Component).collect();
        }
        f.glyph_mut("aacute").unwrap().layers.extend(others);
        let mut s = Session::new();
        s.add_document(f, None).unwrap();
        let names = ["a", "aacute", "dotbelowcomb", "acutecomb"].map(String::from).to_vec();
        for (place, want) in [(Place::Master("thin".into()), 0), (Place::Location(vec![400.0]), 1), (Place::Instance(0), 1)] {
            let out = lines(&mut s, &LinesAsk::new(vec![LineText::Glyphs(names.clone())], place.clone())).unwrap();
            let glyphs = &out.lines[0].glyphs;
            assert!(glyphs[..2].iter().all(|g| g.on.is_none()), "{case}, {place:?}: {glyphs:?}");
            for (mark, at) in glyphs[2..].iter().zip(places[want]) {
                let on = mark.on.as_ref().unwrap_or_else(|| panic!("{case}, {place:?}: {glyphs:?}"));
                let off = (on.anchor_at.0 - at.0).abs().max((on.anchor_at.1 - at.1).abs());
                assert!(on.glyph == 1 && off <= 1.0, "{case}, {place:?}: {on:?}, not {at:?}");
            }
        }
    }
}
