//! 5.5.1 What Han characters consist of: the components and their boxes are those of
//! [`glyphcraft_glyphdata::han_places`].

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::Rect;
use glyphcraft_glyphdata::han_parts::{self, Kind};
use glyphcraft_glyphdata::han_places::{self, Frame};
use glyphcraft_glyphdata::{code_point_name, parse_code_point_name};
use glyphcraft_model::{Font, Glyph};

use crate::build::{Form, Made, Part, Recipe, Source};

pub(crate) struct Han {
    components: HashMap<u16, &'static han_parts::Component>,
    /// The characters that are components of others.
    characters: HashSet<u32>,
}

fn rect(frame: Frame) -> Rect {
    let [l, b, r, t] = frame.map(f64::from);
    Rect::new(l, b, r, t)
}

impl Han {
    pub(crate) fn new() -> Han {
        let list = &han_parts::parts().components;
        let character = |c: &han_parts::Component| match c.kind {
            Kind::Character(code) | Kind::Form(code, _) => Some(code),
            Kind::Part => None,
        };
        Han { components: list.iter().map(|c| (c.number, c)).collect(), characters: list.iter().filter_map(character).collect() }
    }
}

impl Source for Han {
    fn recipe(&self, glyph: &Glyph) -> Option<Recipe> {
        let code = glyph.unicodes.first().copied().or_else(|| parse_code_point_name(&glyph.name))?;
        let data = han_places::places();
        let part = |placed: &han_places::Placed| {
            let component = self.components.get(&placed.number)?;
            let (letter, side) = match component.kind {
                Kind::Character(c) => (code_point_name(c), placed.side),
                Kind::Form(c, side) => (code_point_name(c), Some(side)),
                Kind::Part => (component.name(), None),
            };
            let place = side.and_then(|side| han_parts::PLACES.get(usize::from(side)));
            Some(Part {
                letter,
                kin: "",
                passed: Vec::new(),
                places: place.map(|place| (*place).to_string()).into_iter().collect(),
                frame: rect(placed.frame),
                blank: (component.name(), component.code_point()),
                made: Made::Drawn,
            })
        };
        let parts = data.of(code)?.iter().map(part).collect::<Option<Vec<_>>>()?;
        Some(Recipe { layout: None, script: "han", face: rect(data.face), parts })
    }

    fn stands_for(&self, font: &Font, glyph: &Glyph) -> Vec<Form> {
        let codes = |glyph: &Glyph| -> Vec<u32> {
            let named = parse_code_point_name(&glyph.name).filter(|_| glyph.unicodes.is_empty());
            glyph.unicodes.iter().copied().chain(named).filter(|code| self.characters.contains(code)).collect()
        };
        if glyph.name.starts_with("_part.cns") {
            return vec![Form { letter: glyph.name.clone(), places: Vec::new(), from: None, boxes: Vec::new() }];
        }
        if let Some((base, end)) = glyph.name.rsplit_once('.')
            && han_parts::PLACES.contains(&end)
        {
            let of = match font.glyph(base) {
                Some(base) => codes(base),
                None => parse_code_point_name(base).into_iter().collect(),
            };
            return of
                .into_iter()
                .map(|code| Form { letter: code_point_name(code), places: vec![end.to_string()], from: None, boxes: Vec::new() })
                .collect();
        }
        codes(glyph).into_iter().map(|code| Form { letter: code_point_name(code), places: Vec::new(), from: None, boxes: Vec::new() }).collect()
    }
}
