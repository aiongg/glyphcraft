//! What tests of places share: a small font, the window over it, and the ways to act. A test of one place stands in that
//! place's folder (`space/tests.rs` is the example).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use craft::host::{Host, ScriptedFiles};
use egui::{CursorIcon, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, TouchPhase, Vec2, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::{Anchor, Axis, Component, Font, Instance, Layer, Master, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_window::Action;
use glyphcraft_window::edit::{Edit, EditAct};
use serde_json::{Value, json};

use crate::app::{APP, GlyphCraftApp};
use crate::places::edit::texts::Text;
use crate::places::frame::Places;
use crate::places::frame::arrange::{Arrangement, Beside};
use crate::testing::TestApp;

impl TestApp {
    /// Does something with the places, as a button of the window does.
    pub fn with_places<R>(&mut self, act: impl FnOnce(&mut Places, &mut GlyphCraftApp) -> R) -> R {
        let mut places = self.app.places.take().unwrap();
        let out = act(&mut places, &mut self.app);
        self.app.places = Some(places);
        out
    }

    /// Puts a place beside the first one, or takes the second one away.
    pub fn beside(&mut self, place: Option<(&'static str, Beside)>) {
        self.with_places(|places, app| places.beside(app, place));
    }

    pub fn link(&mut self, on: bool) {
        self.with_places(|places, app| places.link(app, on));
    }

    /// What the state has of the Edit on a side, `second` for the second one, in the font that shows.
    pub fn edit(&self, second: bool) -> &Edit {
        let doc = self.app.session.active().unwrap().id;
        self.app.view.state.doc(doc).unwrap().desk(second).edit().unwrap()
    }

    /// Does something in the Edit that a side has, whatever shows there. Whether anything is another now.
    pub fn act_edit(&mut self, second: bool, act: EditAct) -> bool {
        let doc = self.app.session.active().unwrap().id;
        self.act_and_see(second, &Action::Edit { doc, second, act })
    }

    /// The Edit of a side has these texts, as one that shows them for the first time.
    pub fn give_texts(&mut self, second: bool, texts: Vec<Text>) {
        let doc = self.app.session.active().unwrap().id;
        self.act_and_see(second, &Action::Texts { doc, second, texts, own: None, given: false });
    }

    fn act_and_see(&mut self, second: bool, action: &Action) -> bool {
        self.with_places(|places, app| {
            let changed = app.act(action);
            if let Some(edit) = places.slot_mut(second).and_then(|slot| slot.made.get_mut(crate::places::edit::DEF.id)) {
                edit.see(&app.view.state, second);
            }
            changed
        })
    }
}

/// n, o, h and an n with a part, drawn at Light and Bold on a weight axis; h follows the left side of n. The sides
/// differ from letter to letter and from weight to weight.
pub fn font() -> Session {
    let mut s = Session::with_document();
    for (name, code, x, width) in [("n", "006E", 50, 400), ("o", "006F", 40, 420), ("h", "0068", 50, 390), ("H", "0048", 80, 500)] {
        s.execute("path.addRectangle", &json!({"glyph": name, "x": x, "y": 0, "width": width, "height": 500})).unwrap();
        s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": [name], "value": x + width + 30})).unwrap();
    }
    s.edit("a second weight", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        Arc::make_mut(&mut font.instances).push(Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() });
        let mut bold = font.default_master()?.clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![900.0]);
        let masters = Arc::make_mut(&mut font.masters);
        if let Some(light) = masters.first_mut() {
            light.location = PerAxis::as_read(vec![100.0]);
        }
        masters.push(bold);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            let mut layer = g.layers.first().cloned().unwrap_or_else(|| Layer::new("m02", 500.0));
            layer.id = "m02".into();
            layer.master = "m02".into();
            layer.width += 60.0;
            g.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    for master in masters(&s) {
        s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["h"], "layer": master, "value": "=n"})).unwrap();
    }
    s
}

/// [`font`] with parts to add and to replace, every one other in each master: stems 80 and 160 wide, two corner shapes, of which
/// `_corner.slab` hangs at both feet of h, and two forms of the acute. cacute is its letter alone, nacute is drawn, Eacute has
/// the second form, and there is no aacute.
pub fn parts() -> Session {
    let mut s = font();
    let new = [
        ("_corner.foot", None),
        ("_corner.slab", None),
        ("acutecomb", Some(0x301)),
        ("acutecomb.001", None),
        ("cacute", Some(0x107)),
        ("nacute", Some(0x144)),
        ("Eacute", Some(0xC9)),
    ];
    for (name, code) in new {
        let unicodes: Vec<u32> = code.into_iter().collect();
        s.execute("glyph.newGlyph", &json!({"name": name, "unicodes": unicodes})).unwrap();
    }
    s.edit("parts", |font| {
        for (name, high) in [
            ("n", 500.0),
            ("h", 700.0),
            ("H", 700.0),
            ("a", 500.0),
            ("c", 500.0),
            ("E", 700.0),
            ("nacute", 500.0),
            ("acutecomb", 90.0),
            ("acutecomb.001", 60.0),
        ] {
            for (layer, stem) in font.glyph_mut(name)?.layers.iter_mut().zip([80.0, 160.0]) {
                layer.shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 50.0 + stem, high))];
            }
        }
        let line = |points: &[(f64, f64)]| Shape::Path(Path::new(false, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()));
        for (layer, (reach, high, inward)) in font.glyph_mut("_corner.foot")?.layers.iter_mut().zip([(40.0, 60.0, 10.0), (60.0, 80.0, 20.0)]) {
            layer.shapes = vec![line(&[(0.0, high), (-reach, high), (-reach, 0.0), (inward, 0.0)])];
        }
        for (layer, reach) in font.glyph_mut("_corner.slab")?.layers.iter_mut().zip([30.0, 45.0]) {
            layer.shapes = vec![line(&[(0.0, 30.0), (-reach, 0.0), (15.0, 0.0)])];
        }
        let letters = [("a", 500.0), ("c", 500.0), ("n", 500.0), ("E", 700.0)].map(|(name, y)| (name, "top", [(250.0, y), (270.0, y + 20.0)]));
        let marks = ["acutecomb", "acutecomb.001"].map(|name| (name, "_top", [(0.0, 500.0), (0.0, 520.0)]));
        for (name, anchor, at) in letters.into_iter().chain(marks) {
            for (layer, (x, y)) in font.glyph_mut(name)?.layers.iter_mut().zip(at) {
                layer.anchors.push(Anchor::new(anchor, x, y));
            }
        }
        for (name, parts) in [("cacute", &["c"][..]), ("Eacute", &["E", "acutecomb.001"][..])] {
            for layer in &mut font.glyph_mut(name)?.layers {
                layer.shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
            }
        }
        Ok(())
    })
    .unwrap();
    s.execute("glyph.addShape", &json!({"shape": "_corner.slab", "height": "baseline", "glyphs": ["h"]})).unwrap();
    s
}

/// [`font`] with an axis Breadth beside the weight: Light and Bold are drawn at 100 and, 80 units narrower, at 75 (`m03`
/// and `m04`). It starts from Light at 100.
pub fn two_axes() -> Session {
    let mut s = font();
    s.edit("a second axis", |font| {
        font.axes.edit().push(Axis { name: "Breadth".into(), tag: "wdth".into(), ..Axis::default() });
        let breadth = font.axes.last().unwrap().id;
        for instance in Arc::make_mut(&mut font.instances) {
            instance.location.set(breadth, 100.0);
        }
        let masters = Arc::make_mut(&mut font.masters);
        let mut narrow = masters.clone();
        for master in masters.iter_mut() {
            master.location.set(breadth, 100.0);
        }
        let from: Vec<String> = masters.iter().map(|m| m.id.clone()).collect();
        for (master, id) in narrow.iter_mut().zip(["m03", "m04"]) {
            master.id = id.into();
            master.name = format!("Narrow {}", master.name);
            master.location.set(breadth, 75.0);
        }
        masters.extend(narrow);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            for (from, id) in from.iter().zip(["m03", "m04"]) {
                let Some(mut layer) = g.layer(from).cloned() else { continue };
                layer.id = id.into();
                layer.master = id.into();
                layer.width -= 80.0;
                g.layers.push(layer);
            }
        }
        Ok(())
    })
    .unwrap();
    s
}

/// [`font`] with the optical size beside the weight: Light and Bold are drawn at 18 (`m01`, `m02`), 6 (`m03`, `m04`) and 72
/// (`m05`, `m06`). It starts from Light at 18. The left side and the width of n and the kerning of n and o are others in every
/// drawing ([`OPTICAL`]).
pub fn optical() -> Session {
    let mut s = font();
    s.edit("optical sizes", |font| {
        font.axes.edit().push(Axis { name: "Optical".into(), tag: "opsz".into(), ..Axis::default() });
        let optical = font.axes.last().unwrap().id;
        for instance in Arc::make_mut(&mut font.instances) {
            instance.location.set(optical, 18.0);
        }
        let masters = Arc::make_mut(&mut font.masters);
        let usual = masters.clone();
        for master in masters.iter_mut() {
            master.location.set(optical, 18.0);
        }
        let mut made = Vec::new();
        for (size, called, ids) in [(6.0, "Caption", ["m03", "m04"]), (72.0, "Display", ["m05", "m06"])] {
            for (from, id) in usual.iter().zip(ids) {
                let mut master = from.clone();
                master.id = id.into();
                master.name = format!("{called} {}", from.name);
                master.location.set(optical, size);
                masters.push(master);
                made.push((from.id.clone(), id));
            }
        }
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            for (from, id) in &made {
                let Some(mut layer) = g.layer(from).cloned() else { continue };
                layer.id = (*id).into();
                layer.master = (*id).into();
                g.layers.push(layer);
            }
        }
        Ok(())
    })
    .unwrap();
    for (master, (left, width, kern)) in masters(&s).into_iter().zip(OPTICAL) {
        s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["n"], "layer": master, "value": left})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": ["n"], "layer": master, "value": width})).unwrap();
        s.execute("kerning.setPair", &json!({"left": "n", "right": "o", "value": kern, "master": master})).unwrap();
    }
    s
}

/// The left side and the width of n and the kerning of n and o at each master of [`optical`].
pub const OPTICAL: [(f64, f64, f64); 6] =
    [(50.0, 480.0, -10.0), (51.0, 540.0, -20.0), (56.0, 520.0, -30.0), (57.0, 580.0, -40.0), (42.0, 440.0, -50.0), (43.0, 500.0, -60.0)];

/// A font with the axes `axes` and a master at each of `places`, called `m0`, `m1` …; it starts from the first. The left side
/// of n and its width are others in every drawing ([`n_at`]).
pub fn font_at(axes: &[&str], places: &[&[f64]]) -> Session {
    let mut s = Session::with_document();
    s.execute("path.addRectangle", &json!({"glyph": "n", "x": 0, "y": 0, "width": 400, "height": 500})).unwrap();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["n"], "unicodes": ["006E"]})).unwrap();
    s.edit("masters", |font| {
        font.axes = axes.iter().map(|tag| Axis { name: (*tag).into(), tag: (*tag).into(), ..Axis::default() }).collect();
        let one = font.default_master()?.clone();
        let named =
            |(i, at): (usize, &&[f64])| Master { id: format!("m{i}"), name: format!("M{i}"), location: PerAxis::as_read(at.to_vec()), ..one.clone() };
        font.masters = Arc::new(places.iter().enumerate().map(named).collect());
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            let Some(drawn) = g.layer(&one.id).cloned() else { continue };
            g.layers = (0..places.len()).map(|i| Layer { id: format!("m{i}"), master: format!("m{i}"), ..drawn.clone() }).collect();
        }
        Ok(())
    })
    .unwrap();
    for i in 0..places.len() {
        let (left, width) = n_at(i);
        s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["n"], "layer": format!("m{i}"), "value": left})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": ["n"], "layer": format!("m{i}"), "value": width})).unwrap();
    }
    s
}

/// The left side and the width of n at the master `i` of [`font_at`].
pub fn n_at(i: usize) -> (f64, f64) {
    (10.0 + 2.0 * i as f64, 500.0 + 20.0 * i as f64)
}

/// A font whose letters are the characters `drawn`, each a box, and `empty`, each with nothing in it.
pub fn font_of(drawn: &[u32], empty: &[u32]) -> Session {
    let shapes = font().font().unwrap().glyph("n").unwrap().layers[0].shapes.clone();
    let mut font = Font::new("Test");
    font.glyphs = Default::default();
    for (i, code) in drawn.iter().chain(empty).enumerate() {
        let name = if *code > 0xFFFF { format!("u{code:X}") } else { format!("uni{code:04X}") };
        font.add_glyph(&name, vec![*code], 500.0).unwrap();
        if i < drawn.len() {
            font.glyph_mut(&name).unwrap().layers[0].shapes = shapes.clone();
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// The characters of a language, by its script and id: `thai/th`.
pub fn characters(key: &str) -> Vec<u32> {
    let sets = glyphcraft_engine::glyph_data::language_sets().unwrap();
    let set = sets.iter().find(|l| format!("{}/{}", l.script, l.id) == key).unwrap_or_else(|| panic!("no language {key}"));
    set.characters.iter().copied().filter(|c| char::from_u32(*c).is_some_and(|c| !c.is_whitespace() && !c.is_control())).collect()
}

pub fn masters(s: &Session) -> Vec<String> {
    s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect()
}

/// The window as `glyphcraft --new-window` opens it, over [`font`], in Masters at the view of n: no tab of the old window is open.
pub fn started() -> TestApp {
    started_with(font())
}

/// [`started`] over another font that has an n.
pub fn started_with(session: Session) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = session;
    t.frames(2);
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "letter"}));
    t
}

/// The window as it opens with `place` on the first side and Edit on the second: over `session`, whose Edit never showed on the first.
pub fn with_edit_beside(place: &str, session: Session) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    let window = Arrangement::read(&json!({"first": {"place": place}, "second": {"place": "edit"}}));
    t.with_places(|places, app| places.arrange(app, window));
    t.app.session = session;
    t.frames(2);
    t
}

/// The window with places over [`font`], in Masters at the view of n, with a tab of the old window open behind it.
pub fn window() -> TestApp {
    let mut t = TestApp::with(font());
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "letter"}));
    t
}

/// Opens a copy of the font in front behind it, with the same names and ids in it.
pub fn open_beside(t: &mut TestApp) {
    let front = t.app.session.active().unwrap().id;
    let copy = Font::clone(t.app.session.font().unwrap());
    t.app.session.add_document(copy, None).unwrap();
    let index = t.app.session.documents().iter().position(|doc| doc.id == front).unwrap();
    t.app.session.execute("document.activate", &json!({"index": index})).unwrap();
    t.frames(2);
}

/// Turns on a switch of the View menu, whose command is `id`.
pub fn show(t: &mut TestApp, id: &str) {
    t.ok("engine.execute", json!({"command": id, "params": {"on": true}}));
    t.frames(4);
}

pub fn go(t: &mut TestApp, params: Value) {
    t.ok("engine.execute", json!({"command": "places.go", "params": params}));
    t.frames(3);
}

pub fn key(t: &mut TestApp, key: &str, mods: Value) {
    let mut params = mods;
    params["key"] = json!(key);
    t.ok("ui.key", params);
    t.frames(2);
}

/// The left side and the width of a letter at a weight.
pub fn sides(t: &TestApp, glyph: &str, master: usize) -> (f64, f64) {
    sides_of(t.app.session.font().unwrap(), glyph, master)
}

/// [`sides`] in a font that need not be in front.
pub fn sides_of(font: &Font, glyph: &str, master: usize) -> (f64, f64) {
    let id = &font.masters[master].id;
    let glyph = font.glyph(glyph).unwrap();
    let box_ = craft::behavior::kurbo::Shape::bounding_box(&font.outline_of(glyph, id).unwrap());
    (box_.x0, glyph.layer(id).unwrap().width)
}

pub fn steps(t: &TestApp) -> usize {
    t.app.session.active().unwrap().history.undo.len()
}

/// Presses a key with Cmd (Ctrl), as [`key`].
pub fn chord(t: &mut TestApp, name: &str) {
    key(t, name, json!({"cmd": true}));
}

/// Types into the field whose name starts with `field`, after a click on it, and enters it.
pub fn enter(t: &mut TestApp, field: &str, text: &str) {
    let id = element(t, field);
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
}

/// The number fields called `name`, the highest on the screen first: that of the options bar before that of Properties.
pub fn numbers(t: &mut TestApp, name: &str) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": name}));
    let shown = |e: &&Value| e["label"] == name && e["rect"].is_array();
    let mut fields: Vec<&Value> = all["elements"].as_array().unwrap().iter().filter(shown).collect();
    fields.sort_by(|a, b| a["rect"][1].as_f64().unwrap().total_cmp(&b["rect"][1].as_f64().unwrap()));
    assert!(!fields.is_empty(), "no `{name}` in {all}");
    fields.into_iter().map(|e| e["id"].as_str().unwrap().to_string()).collect()
}

/// Types into the field `id`, after a click on it, and enters it.
pub fn type_into(t: &mut TestApp, id: &str, text: &str) {
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
}

/// Presses the start of the field `name`, which has no keyboard yet, and types `~`; what the field has then.
pub fn typed_at_the_start(t: &mut TestApp, name: &str) -> String {
    let field = rect(t, name);
    t.ok("ui.click", json!({"x": field.left() + 3.0, "y": field.top() + 12.0}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "~"}));
    t.frames(2);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let shown = all["elements"].as_array().unwrap().iter().find(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)));
    shown.unwrap()["value"].as_str().unwrap_or_default().to_string()
}

/// What the window says over its bottom line.
pub fn said(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["said"].clone()
}

/// Whether an element is a title of the menu bar. Edit is also a place, and other titles begin like other controls, so
/// [`element`] and [`found`] pass them over; [`title`] finds them.
fn is_title(t: &TestApp, e: &Value) -> bool {
    e["role"].as_str().is_some_and(|role| role.starts_with("menuItem"))
        && t.app.catalog.menu.menus.iter().any(|menu| e["label"] == menu.title.as_str())
}

/// The title `name` of the menu bar, when it shows.
pub fn title(t: &mut TestApp, name: &str) -> Option<String> {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name && is_title(t, e));
    found.map(|e| e["id"].as_str().unwrap().to_string())
}

/// The first element whose name starts with `name`, but for the titles of the menu bar.
pub fn element(t: &mut TestApp, name: &str) -> String {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)) && !is_title(t, e));
    found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].as_str().unwrap().to_string()
}

/// Presses the first control whose name starts with `name`.
pub fn press(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Opens the menu of `from` and picks `what`: a control in the window behind the menu may have the same name.
pub fn choose(t: &mut TestApp, from: &str, what: &str) {
    press(t, from);
    pick_row(t, what);
}

/// Opens the menu `name` of the menu bar with the pointer and picks `what`.
pub fn choose_in_bar(t: &mut TestApp, name: &str, what: &str) {
    open_in_bar(t, name);
    pick_row(t, what);
}

/// Presses the title `name` of the menu bar, which opens its menu.
pub fn open_in_bar(t: &mut TestApp, name: &str) {
    let id = title(t, name).unwrap_or_else(|| panic!("no menu `{name}`"));
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Picks the row `what` of the menu that is open.
pub fn pick_row(t: &mut TestApp, what: &str) {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let rows = all["elements"].as_array().unwrap().iter().filter(|e| e["role"].as_str().is_some_and(|r| r.starts_with("menuItem")));
    let row = rows.clone().find(|e| e["label"] == what).unwrap_or_else(|| panic!("no `{what}` among {:?}", rows.collect::<Vec<_>>()));
    t.ok("ui.click", json!({"element": row["id"]}));
    t.frames(4);
}

/// Picks where a set or a text is kept, in the choice that stands furthest to the left:
/// `Kept in this font` or `Kept on this computer`.
pub fn keep(t: &mut TestApp, shelf: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let mut choices: Vec<&Value> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Saved in").collect();
    choices.sort_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap()));
    let id = choices.first().unwrap_or_else(|| panic!("nothing to choose in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    press(t, shelf);
}

/// What the font keeps under `name` in its record; `null` when nothing.
pub fn kept(t: &TestApp, name: &str) -> Value {
    glyphcraft_engine::font_record::get(t.app.session.font().unwrap(), name).map_or(Value::Null, |(_, value)| value)
}

/// Where the first element whose name starts with `name` stands, else the first line of text that does, which has its
/// words as its value; `None` when there is none. What a field holds does not count.
pub fn found(t: &mut TestApp, name: &str) -> Option<Rect> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let all = all["elements"].as_array().unwrap();
    let starts = |e: &Value, key: &str| e[key].as_str().is_some_and(|n| n.starts_with(name));
    let named = all.iter().find(|e| starts(e, "label") && !is_title(t, e));
    let rect = named.or_else(|| all.iter().find(|e| e["role"] == "label" && starts(e, "value")))?["rect"].clone();
    let at = |i: usize| rect[i].as_f64().map(|v| v as f32);
    Some(Rect::from_min_max(pos2(at(0)?, at(1)?), pos2(at(2)?, at(3)?)))
}

/// As [`found`], for an element that must be there.
pub fn rect(t: &mut TestApp, name: &str) -> Rect {
    found(t, name).unwrap_or_else(|| panic!("no `{name}` with a place on screen"))
}

/// The words painted in `at`, a letter that is not drawn among them: it stands there as text.
pub fn written(t: &TestApp, at: Rect) -> Vec<String> {
    t.frames.texts().iter().filter(|run| at.contains(run.rect.center())).map(|run| run.text.clone()).collect()
}

/// The pointer rests at `at`; the cursor it has there.
pub fn hover(t: &mut TestApp, at: Pos2) -> CursorIcon {
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame();
    t.frames.cursor_icon()
}

fn scroll(phase: TouchPhase, delta: Vec2, source: MouseWheelSource, modifiers: Modifiers) -> Event {
    let unit = if source == MouseWheelSource::Trackpad { MouseWheelUnit::Point } else { MouseWheelUnit::Line };
    Event::MouseWheel { unit, delta, phase, source, modifiers }
}

/// Two fingers on a trackpad with the pointer at `at`, as macOS reports them: they come down, go on by `by` and lift.
pub fn swipe(t: &mut TestApp, at: Pos2, by: Vec2) {
    let step = |phase, delta| scroll(phase, delta, MouseWheelSource::Trackpad, Modifiers::NONE);
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![step(TouchPhase::Start, Vec2::ZERO)]);
    for _ in 0..4 {
        t.frame_with(vec![step(TouchPhase::Move, by / 4.0)]);
    }
    t.frame_with(vec![step(TouchPhase::End, Vec2::ZERO)]);
    t.frames(3);
}

/// Turns the wheel of a mouse by `lines` with `held` down, the pointer at `at`.
pub fn wheel(t: &mut TestApp, at: Pos2, lines: f32, held: Modifiers) {
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frames.hold(held);
    t.frame_with(vec![scroll(TouchPhase::Move, vec2(0.0, lines), MouseWheelSource::Wheel, held)]);
    // A notch runs out over some passes.
    t.frames(30);
    t.frames.hold(Modifiers::NONE);
    t.frames(2);
}

/// Turns the wheel over the list or the panel the element `id` stands in until it shows.
pub fn reveal(t: &mut TestApp, id: &Value) {
    let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap_or(f64::NAN) as f32;
    for _ in 0..40 {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let all = all["elements"].as_array().unwrap();
        let Some(at) = all.iter().position(|e| e["id"] == *id) else { return };
        let target = &all[at];
        if target["visible"] == true {
            return;
        }
        // What stands next to it in the same list and shows is what the pointer can rest on.
        let beside = |e: &&Value| {
            let across = side(e, 0) < side(target, 2) && side(e, 2) > side(target, 0);
            e["visible"] == true && e["enabled"] == true && e["in"] == target["in"] && across && e["role"] != "slider"
        };
        let Some(near) = all[..at].iter().rev().find(beside).or_else(|| all[at + 1..].iter().find(beside)) else { return };
        // One that the edge of the panel cuts has its middle outside.
        let Some(rest) = crate::control::shown_at(&t.app, &near["id"]) else { return };
        let lines = if side(target, 1) > side(near, 1) { -2.0 } else { 2.0 };
        wheel(t, rest, lines, Modifiers::NONE);
    }
}

/// Turns the wheel in the middle of the panel `panel` until the first element whose name starts with `name` shows whole.
pub fn scroll_to(t: &mut TestApp, name: &str, panel: &str) {
    for _ in 0..40 {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let shown = all["elements"].as_array().unwrap().iter().find(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)));
        if shown.unwrap_or_else(|| panic!("no `{name}` in {all}"))["visible"] == true {
            return;
        }
        // The tab has the panel's name too.
        let body = all["elements"].as_array().unwrap().iter().find(|e| e["role"] == "tabPanel" && e["label"] == panel);
        let side = |i: usize| body.unwrap_or_else(|| panic!("no panel `{panel}` in {all}"))["rect"][i].as_f64().unwrap() as f32;
        let at = rect(t, name);
        let inside = pos2(at.center().x, (side(1) + side(3)) / 2.0);
        wheel(t, inside, if at.top() > inside.y { -3.0 } else { 3.0 }, Modifiers::NONE);
    }
    panic!("`{name}` does not come into view");
}

/// A pinch on a trackpad with the pointer at `at`, which makes things `by` times as large.
pub fn pinch(t: &mut TestApp, at: Pos2, by: f32) {
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![Event::Zoom(by)]);
    t.frames(3);
}

/// Presses `button` at `from`, goes to `to` in small steps and lets go.
pub fn drag(t: &mut TestApp, button: PointerButton, from: Pos2, to: Pos2) {
    let press = |pos, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(from)]);
    t.frame_with(vec![press(from, true)]);
    for part in 1..=8u8 {
        t.frame_with(vec![Event::PointerMoved(from + (to - from) * (f32::from(part) / 8.0))]);
    }
    t.frame_with(vec![press(to, false)]);
    t.frames(3);
}

/// As [`drag`] with the main button, while Space is held.
pub fn drag_with_space(t: &mut TestApp, from: Pos2, to: Pos2) {
    let space = |pressed| Event::Key { key: Key::Space, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    t.frame_with(vec![space(true)]);
    t.frame();
    drag(t, PointerButton::Primary, from, to);
    t.frame_with(vec![space(false)]);
    t.frames(3);
}

/// Where egui wrote over two controls that have one id, with the id; empty when each has its own.
pub fn clashes(t: &TestApp) -> Vec<String> {
    t.frames.texts().iter().filter(|run| run.text.contains(" use of ")).map(|run| run.text.clone()).collect()
}

fn names(t: &mut TestApp, wanted: impl Fn(&Value) -> bool) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter(|e| wanted(e)).filter_map(|e| e["label"].as_str().map(str::to_string)).collect()
}

/// Picks each row that is on in the menu `open` opens, each in a window of its own from `make`. None may answer with a
/// parameter it lacks, and one that ends in `…` opens a dialog or a file window, or shows something new.
pub fn every_row_works(make: impl Fn() -> TestApp, open: impl Fn(&mut TestApp)) {
    let on = |e: &Value| e["role"].as_str().is_some_and(|role| role.starts_with("menuItem")) && e["enabled"] == true;
    // The window, and the file windows that open over it, which stay open.
    let make = || {
        let (mut t, files) = (make(), Arc::new(ScriptedFiles::held()));
        t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
        (t, files)
    };
    let (mut t, _) = make();
    let before = names(&mut t, on);
    open(&mut t);
    let rows: Vec<String> = names(&mut t, on).into_iter().filter(|row| !before.contains(row)).collect();
    assert!(!rows.is_empty(), "no menu opened");
    for row in rows {
        let (mut t, files) = make();
        let before = names(&mut t, |_| true);
        open(&mut t);
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let found = all["elements"].as_array().unwrap().iter().find(|e| on(e) && e["label"] == row.as_str()).unwrap();
        t.ok("ui.click", json!({"element": found["id"]}));
        t.frames(8);
        let said = said(&mut t);
        let told = format!("{} {said}", t.app.status);
        assert!(!told.contains('`'), "{row}: {told}");
        if row.ends_with('…') {
            let shows = t.app.dialogs.open.is_some() || files.open() > 0 || names(&mut t, |_| true).iter().any(|name| !before.contains(name));
            assert!(shows, "{row} opens nothing: {told}");
        }
    }
}
