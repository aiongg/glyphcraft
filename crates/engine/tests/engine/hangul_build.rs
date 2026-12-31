//! 5.5.4: Create Composite builds Korean syllables from the 24 letters.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Component, Review, Shape, Transform};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn named(s: &Session, letter: char) -> String {
    let font = s.font().unwrap();
    font.glyphs.iter().find(|g| g.unicodes.contains(&u32::from(letter))).unwrap_or_else(|| panic!("no {letter}")).name.to_string()
}

/// A font with these letters, each drawn as a box of its own size, and these syllables, empty.
fn font_with(letters: &str, syllables: &str) -> Session {
    let mut s = Session::with_document();
    let names: Vec<String> = letters.chars().chain(syllables.chars()).map(|c| format!("uni{:04X}", u32::from(c))).collect();
    run(&mut s, "glyph.addGlyphs", json!({"text": names.join(" ")}));
    for (at, letter) in letters.chars().enumerate() {
        let (glyph, more) = (named(&s, letter), 12.0 * at as f64);
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": rect(200.0, 100.0, 520.0 + more, 700.0 - more)}));
    }
    s
}

fn build(s: &mut Session, syllables: &str) -> Value {
    let glyphs: Vec<String> = syllables.chars().map(|c| named(s, c)).collect();
    run(s, "glyph.createComposite", json!({"glyphs": glyphs, "allMasters": true}))
}

fn parts(s: &Session, letter: char) -> Vec<Component> {
    let font = s.font().unwrap();
    let layer = font.glyph(&named(s, letter)).unwrap().layers.first().unwrap();
    layer.shapes.iter().map(|shape| if let Shape::Component(c) = shape { c.clone() } else { panic!("{letter} holds a path") }).collect()
}

fn names(s: &Session, letter: char) -> Vec<String> {
    parts(s, letter).iter().map(|c| c.glyph.to_string()).collect()
}

/// The box of a component: left, bottom, right, top.
fn ink(s: &Session, component: &Component) -> [f64; 4] {
    let font = s.font().unwrap();
    let outline = font.outline(&component.glyph, &font.default_master().unwrap().id).unwrap();
    let ink = component.affine().transform_rect_bbox(glyphcraft_geom::Shape::bounding_box(&outline));
    [ink.x0, ink.y0, ink.x1, ink.y1]
}

fn review(s: &mut Session, letter: char, change: impl Fn(&mut Component)) {
    let name = named(s, letter);
    s.edit("reviewed", |f| {
        let mut glyph = f.glyph_mut(&name)?;
        glyph.info.set_review(Some(Review::Reviewed));
        for shape in glyph.layers.iter_mut().flat_map(|l| &mut l.shapes) {
            if let Shape::Component(c) = shape {
                change(c);
            }
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_syllable_has_its_letters_in_their_layout_and_one_undo_takes_all_back() {
    let mut s = font_with("ㅎㅏㄴㄱㅗ", "한고까과");
    let before = s.font().unwrap().clone();
    let out = build(&mut s, "한고까과");
    assert_eq!(out["notComposed"], json!([]), "{out}");
    let letter = |s: &Session, c: char| named(s, c);
    assert_eq!(names(&s, '한'), [letter(&s, 'ㅎ'), letter(&s, 'ㅏ'), letter(&s, 'ㄴ')]);
    let of: Vec<[f64; 4]> = parts(&s, '한').iter().map(|c| ink(&s, c)).collect();
    // The stem of ㄴ stands left of ㅏ, which may reach down beside it.
    assert!(of[0][2] <= of[1][0] && of[2][3] <= of[0][1] && of[2][1] < of[1][1], "ㅏ beside ㅎ, ㄴ below both: {of:?}");
    let of: Vec<[f64; 4]> = parts(&s, '고').iter().map(|c| ink(&s, c)).collect();
    // The stem of ㅗ stands inside ㄱ.
    assert!(of[1][3] < of[0][3] && of[1][1] < of[0][1] && of[1][0] < of[0][0] && of[1][2] > of[0][2], "ㅗ below ㄱ and wider: {of:?}");
    assert!(parts(&s, '한').iter().all(|c| c.scale_strokes() == 30.0));
    assert_eq!(s.font().unwrap().glyph(&named(&s, '한')).unwrap().info.review(), Some(Review::ToReview));
    // ㄲ is a glyph of its own, made of two ㄱ, and one component; ㅘ stands in two places.
    let double = letter(&s, 'ㄲ');
    assert_eq!(names(&s, '까'), [double, letter(&s, 'ㅏ')]);
    assert_eq!(names(&s, 'ㄲ'), [letter(&s, 'ㄱ'), letter(&s, 'ㄱ')]);
    assert_eq!(names(&s, '과'), [letter(&s, 'ㄱ'), letter(&s, 'ㅗ'), letter(&s, 'ㅏ')]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyphs, before.glyphs);
}

#[test]
fn a_reviewed_syllable_stays_and_gives_the_others_its_places() {
    let mut s = font_with("ㄱㅏㄴㅗ", "가나노");
    build(&mut s, "가나노");
    let boxes = |s: &Session, c: char| parts(s, c).iter().map(|part| ink(s, part)).collect::<Vec<_>>();
    let before = ['가', '나', '노'].map(|c| boxes(&s, c));
    review(&mut s, '가', |c| {
        if let Transform::Decomposed { pos, scale, .. } = &mut c.transform {
            *pos = (pos.0 - 31.0, pos.1 + 17.0);
            scale.0 *= 0.9;
        }
    });
    let reviewed = s.font().unwrap().glyph(&named(&s, '가')).unwrap().clone();
    let out = build(&mut s, "가나노");
    assert_eq!(out["kept"], json!([named(&s, '가')]), "{out}");
    assert_eq!(s.font().unwrap().glyph(&named(&s, '가')).unwrap(), &reviewed);
    // ㄴ starts in another box than ㄱ and is corrected by as much; ㅏ stands in both exactly alike.
    let now = ['가', '나', '노'].map(|c| boxes(&s, c));
    for part in 0..2 {
        for side in 0..4 {
            let by = |syllable: usize| now[syllable][part][side] - before[syllable][part][side];
            assert!((by(0) - by(1)).abs() <= 2.0, "part {part}, side {side}: {before:?} {now:?}");
        }
    }
    assert!(before[0][0] != now[0][0] && now[0][1].iter().zip(now[1][1]).all(|(a, b)| (a - b).abs() <= 1.0), "{now:?}");
    assert_eq!(before[2], now[2], "another layout");
}
