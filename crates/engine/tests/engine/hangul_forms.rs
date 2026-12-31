//! 5.5.3: a form of a Korean letter for a place, and the syllables that take it.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Component, Review, Shape};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn named(s: &Session, letter: char) -> String {
    let font = s.font().unwrap();
    font.glyphs.iter().find(|g| g.unicodes.contains(&u32::from(letter))).unwrap_or_else(|| panic!("no {letter}")).name.to_string()
}

/// Letters drawn as boxes, and syllables built of them.
fn built(letters: &str, syllables: &str) -> Session {
    let mut s = Session::with_document();
    let names: Vec<String> = letters.chars().chain(syllables.chars()).map(|c| format!("uni{:04X}", u32::from(c))).collect();
    run(&mut s, "glyph.addGlyphs", json!({"text": names.join(" ")}));
    for letter in letters.chars() {
        let glyph = named(&s, letter);
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": rect(200.0, 100.0, 520.0, 700.0)}));
    }
    let glyphs: Vec<String> = syllables.chars().map(|c| named(&s, c)).collect();
    run(&mut s, "glyph.createComposite", json!({"glyphs": glyphs, "allMasters": true}));
    s
}

fn parts(s: &Session, letter: char) -> Vec<Component> {
    let layer = s.font().unwrap().glyph(&named(s, letter)).unwrap().layers.first().unwrap().clone();
    layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.clone()) } else { None }).collect()
}

fn boxed(s: &Session, component: &Component) -> [f64; 4] {
    let font = s.font().unwrap();
    let outline = font.component_outline(component, &font.default_master().unwrap().id).unwrap();
    let ink = glyphcraft_geom::Shape::bounding_box(&outline);
    [ink.x0, ink.y0, ink.x1, ink.y1]
}

fn add(s: &mut Session, syllable: char, component: usize, place: &str) -> Value {
    let glyph = named(s, syllable);
    run(s, "glyph.addForm", json!({"glyph": glyph, "component": component, "place": place}))
}

#[test]
fn three_syllables_take_a_new_form_and_keep_their_boxes_a_reviewed_one_stays_and_one_undo_takes_all_back() {
    let mut s = built("ㄱㅏㅁㄴ", "가감간갈");
    let reviewed = named(&s, '갈');
    s.edit("reviewed", |f| {
        f.glyph_mut(&reviewed)?.info.set_review(Some(Review::Reviewed));
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().clone();
    let boxes: Vec<[f64; 4]> = ['가', '감', '간'].map(|c| boxed(&s, &parts(&s, c)[0])).into();
    let out = add(&mut s, '가', 0, "initial/right");
    let form = out["form"].as_str().unwrap().to_owned();
    assert_eq!(out["waiting"], json!([reviewed]), "{out}");
    for (c, was) in ['가', '감', '간'].into_iter().zip(&boxes) {
        let part = parts(&s, c)[0].clone();
        assert_eq!(part.glyph, form, "{c}");
        assert!(boxed(&s, &part).iter().zip(was).all(|(a, b)| (a - b).abs() <= 2.0), "{c}");
    }
    assert_eq!(parts(&s, '갈')[0].glyph, named(&s, 'ㄱ'));
    let waiting = s.query("glyph.formWaiting", &json!({"glyph": form})).unwrap();
    assert_eq!(waiting["glyphs"][0]["glyph"], json!(reviewed));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyphs, before.glyphs);
}

#[test]
fn the_more_specific_form_wins_and_a_saved_file_still_knows_what_it_is_for() {
    let mut s = built("ㄱㅏㅁ", "가감");
    let right = add(&mut s, '가', 0, "initial/right")["form"].as_str().unwrap().to_owned();
    let closed = add(&mut s, '감', 0, "initial/right/final")["form"].as_str().unwrap().to_owned();
    assert_eq!((parts(&s, '가')[0].glyph.to_string(), parts(&s, '감')[0].glyph.to_string()), (right.clone(), closed.clone()));
    let path = std::env::temp_dir().join(format!("glyphcraft-forms-{}.glyphcraft", std::process::id()));
    run(&mut s, "file.save", json!({"path": path}));
    let mut again = Session::new();
    run(&mut again, "file.open", json!({"path": path}));
    let rows = again.query("glyph.formPlaces", &json!({"glyph": closed})).unwrap();
    let on: Vec<&str> = rows["rows"].as_array().unwrap().iter().filter(|r| r["on"] == true).map(|r| r["place"].as_str().unwrap()).collect();
    assert_eq!(on, ["initial/right/final"]);
    std::fs::remove_file(&path).ok();
    // Without its place the syllable goes back to the next form.
    run(&mut again, "glyph.setFormPlaces", json!({"glyph": closed, "places": []}));
    assert_eq!(parts(&again, '감')[0].glyph, right);
}

#[test]
fn a_form_of_eo_for_its_place_after_u_reaches_the_syllables_that_hold_it_in_e() {
    let mut s = built("ㄱㅜㅓㅣ", "궈궤게");
    let form = add(&mut s, '궈', 2, "vowel/both/ㅜ")["form"].as_str().unwrap().to_owned();
    assert_eq!(parts(&s, '궈')[2].glyph, form);
    let e = parts(&s, '궤')[2].glyph.to_string();
    assert_ne!(e, named(&s, 'ㅔ'));
    let font = s.font().unwrap();
    let layer = font.glyph(&e).unwrap().layers.first().unwrap();
    assert!(layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if c.glyph == form)));
    assert_eq!(parts(&s, '게')[1].glyph, named(&s, 'ㅔ'), "another place");
}

/// The first place the letter in `component` of `syllable` can have a form for.
fn place(s: &mut Session, syllable: char, component: usize) -> String {
    let glyph = named(s, syllable);
    let rows = s.query("glyph.formPlaces", &json!({"glyph": glyph, "component": component})).unwrap();
    rows["rows"][0]["place"].as_str().unwrap().to_owned()
}

fn set_reviewed(s: &mut Session, glyph: &str) {
    s.edit("reviewed", |f| {
        f.glyph_mut(glyph)?.info.set_review(Some(Review::Reviewed));
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_letter_that_is_there_twice_takes_the_form_where_it_stands_whatever_the_order_of_the_shapes() {
    let mut s = built("ㄱㅗ", "고곡");
    let gok = named(&s, '곡');
    s.edit("reorder", |f| {
        f.glyph_mut(&gok)?.layers[0].shapes.reverse();
        Ok(())
    })
    .unwrap();
    set_reviewed(&mut s, &gok);
    let at = place(&mut s, '고', 0);
    let form = add(&mut s, '고', 0, &at)["form"].as_str().unwrap().to_owned();
    let waiting = s.query("glyph.formWaiting", &json!({"glyph": form})).unwrap();
    assert_eq!(waiting["glyphs"][0]["component"], json!(2), "{waiting}");
    // Add Form on the glyph itself.
    run(&mut s, "edit.undo", json!({}));
    let form = add(&mut s, '곡', 2, &at)["form"].as_str().unwrap().to_owned();
    let shown: Vec<String> = parts(&s, '곡').iter().map(|c| c.glyph.to_string()).collect();
    assert_eq!((&shown[0], &shown[2]), (&named(&s, 'ㄱ'), &form));
}

#[test]
fn what_a_form_draws_beyond_the_box_it_was_begun_with_shows_in_every_syllable() {
    // Without a form: where the letter stands in each syllable.
    let mut plain = built("ㄱㅏㅁㄴ", "가감간");
    let mut s = built("ㄱㅏㅁㄴ", "가감");
    let gam = named(&s, '감');
    set_reviewed(&mut s, &gam);
    set_reviewed(&mut plain, &gam);
    let at = place(&mut s, '가', 0);
    let form = add(&mut s, '가', 0, &at)["form"].as_str().unwrap().to_owned();
    s.edit("longer", |f| {
        let mut glyph = f.glyph_mut(&form)?;
        for shape in &mut glyph.layers[0].shapes {
            let Shape::Path(path) = shape else { continue };
            let low = path.nodes.iter().map(|n| n.y).fold(f64::MAX, f64::min);
            path.nodes.iter_mut().filter(|n| n.y == low).for_each(|n| n.y -= 100.0);
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "component.setForm", json!({"glyph": gam, "components": [0], "form": form}));
    run(&mut s, "glyph.addGlyphs", json!({"text": "간"}));
    let gan = named(&s, '간');
    run(&mut s, "glyph.createComposite", json!({"glyphs": [gan], "allMasters": true}));
    for c in ['가', '감', '간'] {
        let part = parts(&s, c)[0].clone();
        assert_eq!(part.glyph, form, "{c}");
        let (now, was) = (boxed(&s, &part), boxed(&plain, &parts(&plain, c)[0]));
        let longer = 100.0 * part.affine().as_coeffs()[3];
        assert!((now[3] - was[3]).abs() <= 3.0 && (was[1] - now[1] - longer).abs() <= 3.0, "{c}: {now:?} {was:?}");
    }
}
