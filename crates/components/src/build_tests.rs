//! The steps of `build.rs` with a source of no script.

use glyphcraft_geom::Rect;
use glyphcraft_model::plist::{Array, Dict, Value};
use glyphcraft_model::{Font, Glyph, Path, Shape, fc_keys::FORM_FOR};

use crate::build::{Builder, Form, Inks, Made, Part, Recipe, Source};

const FACE: Rect = Rect::new(0.0, 0.0, 1000.0, 1000.0);

/// `house` is a roof on walls, and walls are two posts.
struct Houses;

fn part(letter: &str, place: &str, frame: Rect, made: Made) -> Part {
    let places = vec![place.to_string(), format!("{place}/house")];
    Part { letter: letter.into(), kin: "", places, passed: Vec::new(), frame, blank: (letter.into(), None), made }
}

fn recipe(parts: Vec<Part>) -> Recipe {
    Recipe { layout: None, script: "none", face: FACE, parts }
}

impl Source for Houses {
    fn recipe(&self, glyph: &Glyph) -> Option<Recipe> {
        let post = |x: f64| part("post", "below", Rect::new(x, 0.0, x + 300.0, 1000.0), Made::Drawn);
        let walls = recipe(vec![post(0.0), post(700.0)]);
        let roof = part("roof", "on top", Rect::new(0.0, 600.0, 1000.0, 1000.0), Made::Drawn);
        let below = part("walls", "below", Rect::new(100.0, 0.0, 900.0, 600.0), Made::Shared(Box::new(walls)));
        (glyph.name == "house").then(|| recipe(vec![roof, below]))
    }

    fn stands_for(&self, _: &Font, glyph: &Glyph) -> Vec<Form> {
        vec![Form { letter: glyph.name.to_string(), places: Vec::new(), from: None, boxes: Vec::new() }]
    }
}

fn font() -> Font {
    let mut font = Font::new("Houses");
    for name in ["house", "roof", "steep", "walls", "post"] {
        font.add_glyph(name, Vec::new(), 1000.0).unwrap();
        if ["roof", "steep", "post"].contains(&name) {
            font.glyph_mut(name).unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 500.0, 500.0))];
        }
    }
    font
}

fn components(glyph: &Glyph) -> Vec<String> {
    glyph.layers[0].shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.glyph.to_string()) } else { None }).collect()
}

#[test]
fn parts_with_parts_are_built_first_and_a_stored_form_stands_in_its_place() {
    let mut font = font();
    let built = |font: &Font| {
        let mut ready = font.clone();
        let builder = Builder::new(font, vec![Box::new(Houses)]);
        let plan = builder.plan(font.glyph("house").unwrap()).unwrap();
        let first: Vec<String> = builder.first(&plan).iter().map(|(piece, _)| piece.glyph.clone()).collect();
        let mut inks = Inks::default();
        for (piece, inner) in builder.first(&plan) {
            let mut glyph = Glyph::clone(font.glyph(&piece.glyph).unwrap());
            builder.compose(&ready, &mut inks, &mut glyph, &inner);
            *ready.glyph_mut(&piece.glyph).unwrap() = glyph;
        }
        let mut house = Glyph::clone(font.glyph("house").unwrap());
        builder.compose(&ready, &mut inks, &mut house, &plan);
        (first, components(ready.glyph("walls").unwrap()), components(&house))
    };
    let (first, walls, house) = built(&font);
    assert_eq!((first, walls, house), (vec!["walls".into()], vec!["post".into(), "post".into()], vec!["roof".into(), "walls".into()]));

    // The name of the form says nothing; what is stored with it does.
    let mut stored = Dict::new();
    let text = |words: &str| Value::String(words.into());
    stored.insert("letter", text("roof"));
    stored.insert("places", Value::Array(Array { items: vec![text("on top/house"), text("elsewhere")], ..Array::default() }));
    font.glyph_mut("steep").unwrap().info.user_data.0.insert(FORM_FOR, Value::Dict(stored));
    assert_eq!(built(&font).2, ["steep", "walls"]);
}
