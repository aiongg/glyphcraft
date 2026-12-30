use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Anchor, Font, Glyph, GlyphTable, Layer};
use glyphcraft_kit::{Desk, Place};

use crate::features::Compiled;
use crate::plan::Kept;

/// The origin of the open accent gives the tool its units. While it is held, `_top` moves by the distance of the pointer.
#[test]
fn a_drag_of_the_anchor_of_an_accent_keeps_the_accent_in_its_place() {
    let mut font = Font::new("Test");
    font.glyphs = GlyphTable::default();
    let master = font.masters.first().map(|master| master.id.clone()).unwrap_or_default();
    for (name, anchors) in [("a", vec![("top", 300.0, 500.0)]), ("acutecomb", vec![("_top", 100.0, 500.0)])] {
        let mut glyph = Glyph::new(name);
        let mut layer = Layer::new(&master, 600.0);
        layer.anchors.extend(anchors.into_iter().map(|(name, x, y)| Anchor::new(name, x, y)));
        glyph.layers.push(layer);
        font.glyphs.push(glyph);
    }
    let mut session = Session::new();
    session.add_document(font, None).unwrap();
    let mut desk = Desk::default();
    let id = desk.open(&["a".to_owned(), "acutecomb".to_owned()]).unwrap();
    let mut compiled = Compiled::default();
    compiled.marks = Arc::new(HashSet::from(["acutecomb".to_owned()]));
    let compiled = Rc::new(compiled);
    let mut kept = Kept::default();
    let mut x = |session: &Session, held: bool| {
        let plan = kept.of((session.doc().unwrap(), &|_, _| None), desk.tab_mut(id).unwrap(), ((1000.0, 1000.0), 0.0), None, Some(&compiled), held);
        plan.letter(Place { line: 0, letter: 1 }).unwrap().1.x
    };
    let before = x(&session, false);

    let doc = session.doc_mut().unwrap();
    let font = std::sync::Arc::make_mut(&mut doc.font);
    font.glyph_mut("acutecomb").unwrap().layer_mut(&master).unwrap().anchors.first_mut().unwrap().x = 130.0;
    doc.bump_revision();

    assert_eq!(x(&session, true), before);
    assert!(x(&session, false) < before, "after the release the accent stands on its anchor again");
}
