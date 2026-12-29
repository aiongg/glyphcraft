use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Component, Font, Glyph, Layer, Path, Shape};
use glyphcraft_kit::json;
use glyphcraft_kit::state::{Desk, Front, Link, Place, Stand};

use super::follow;

const NAMES: [&str; 3] = ["one", "two", "three"];

/// Three glyphs with a part at the left, each at its own place and width; the first is open and its part selected.
fn session() -> (Session, Desk, Stand, String) {
    let mut font = Font::new("Test");
    let master = font.masters.first().unwrap().id.clone();
    let layer = |shape: Shape| {
        let mut layer = Layer::new(&master, 1000.0);
        layer.shapes.push(shape);
        layer
    };
    let mut part = Glyph::new("part");
    part.layers.push(layer(Shape::Path(Path::rect(0.0, 0.0, 200.0, 700.0))));
    font.glyphs.push(part.into());
    let mut session = Session::new();
    session.add_document(font, None).unwrap();
    for (at, name) in NAMES.iter().enumerate() {
        session.execute("glyph.newGlyph", &json!({ "name": name })).unwrap();
        session.execute("glyph.addComponent", &json!({ "glyph": name, "component": "part" })).unwrap();
        session.execute("component.disableAutomaticAlignment", &json!({ "glyph": name })).unwrap();
        let params = json!({ "glyph": name, "component": 0, "x": 10 * at, "scaleX": 100 - 10 * at });
        session.execute("component.setTransform", &params).unwrap();
    }
    let mut desk = Desk::default();
    let mut stand = Stand::default();
    let tab = desk.open(&["one".to_owned()]).unwrap();
    stand.front = Front::Tab(tab);
    desk.tab_mut(tab).unwrap().open_at(Place { line: 0, letter: 0 });
    (session, desk, stand, master)
}

fn part(session: &Session, name: &str, master: &str) -> Component {
    let layer = session.doc().unwrap().font.glyph(name).unwrap().layer(master).unwrap();
    let Some(Shape::Component(own)) = layer.shapes.first() else { panic!("{name} has no component") };
    own.clone()
}

fn places(session: &Session, master: &str) -> [[f64; 2]; 3] {
    NAMES.map(|name| {
        let [wide, .., x, _] = part(session, name, master).affine().as_coeffs();
        [x.round(), (wide * 100.0).round()]
    })
}

/// A drag of the open component by 30 to the right, to four fifths of its width.
fn drag(session: &mut Session, desk: &Desk, stand: &mut Stand) {
    session.begin("Move").unwrap();
    session.preview("component.setTransform", &json!({ "glyph": "one", "component": 0, "x": 12, "scaleX": 90 })).unwrap();
    assert_eq!(follow(session, desk, stand), None);
    session.preview("component.setTransform", &json!({ "glyph": "one", "component": 0, "x": 30, "scaleX": 80 })).unwrap();
    session.commit().unwrap();
    assert_eq!(follow(session, desk, stand), None);
}

#[test]
fn a_linked_drag_changes_each_from_its_own_numbers_and_is_one_step_of_undo() {
    let (mut session, desk, mut stand, master) = session();
    let before = places(&session, &master);
    stand.used_in.link = Some(Link {
        letter: "one".to_owned(),
        base: "part".to_owned(),
        master: master.clone(),
        component: part(&session, "one", &master).id,
        members: vec![("two".to_owned(), 0), ("three".to_owned(), 0)],
        seen: 0,
    });
    stand.used_in.out.insert("three".to_owned());
    follow(&mut session, &desk, &mut stand);
    let steps = session.doc().unwrap().history.undo.len();

    drag(&mut session, &desk, &mut stand);
    // Moved by the same 30 and made narrower by the same factor, 0.8; the one left out stays.
    assert_eq!(places(&session, &master), [[30.0, 80.0], [40.0, 72.0], [20.0, 80.0]]);
    assert_eq!(session.doc().unwrap().history.undo.len(), steps + 1);
    session.execute("edit.undo", &json!({})).unwrap();
    follow(&mut session, &desk, &mut stand);
    assert_eq!(places(&session, &master), before);
    session.execute("edit.redo", &json!({})).unwrap();
    follow(&mut session, &desk, &mut stand);
    assert_eq!(places(&session, &master), [[30.0, 80.0], [40.0, 72.0], [20.0, 80.0]]);
}

#[test]
fn without_the_link_a_drag_changes_the_open_glyph_alone() {
    let (mut session, desk, mut stand, master) = session();
    drag(&mut session, &desk, &mut stand);
    assert_eq!(places(&session, &master), [[30.0, 80.0], [10.0, 90.0], [20.0, 80.0]]);
}

#[test]
fn a_linked_share_for_strokes_reaches_the_others_in_the_same_step_of_undo() {
    let (mut session, desk, mut stand, master) = session();
    stand.used_in.link = Some(Link {
        letter: "one".to_owned(),
        base: "part".to_owned(),
        master: master.clone(),
        component: part(&session, "one", &master).id,
        members: vec![("two".to_owned(), 0), ("three".to_owned(), 0)],
        seen: 0,
    });
    stand.used_in.out.insert("three".to_owned());
    follow(&mut session, &desk, &mut stand);
    let steps = session.doc().unwrap().history.undo.len();

    session.execute("component.setTransform", &json!({ "glyph": "one", "component": 0, "scaleStrokes": 40 })).unwrap();
    assert_eq!(follow(&mut session, &desk, &mut stand), None);
    let shares = |session: &Session| NAMES.map(|name| part(session, name, &master).stated_scale_strokes());
    assert_eq!(shares(&session), [Some(40.0), Some(40.0), None]);
    assert_eq!(session.doc().unwrap().history.undo.len(), steps + 1);
    session.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(shares(&session), [None, None, None]);
}
