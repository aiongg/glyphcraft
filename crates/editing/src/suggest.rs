//! What the tools' snapping suggestions read from the document: the declared stems of the edited layer's master that
//! apply to the glyph, and the master's `suggestDistance`. The window and the headless driver both fill the scene
//! with it.

use glyphcraft_engine::Session;
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::plist::Value;
use glyphcraft_engine::model::{Font, Glyph, Master, StemDef};
use glyphcraft_tools::suggestions::{DeclaredStem, Suggest, Switches};

use crate::target::{EditTarget, active_master, edited_glyph};

/// The master parameter that holds Suggest Distance's distances.
pub const DISTANCE_PARAMETER: &str = "suggestDistance";

/// What the suggestions that are `on` read for the edited glyph: the declared stems of the active layer's master that
/// apply to it, and the master's `suggestDistance`.
pub fn suggest(session: &Session, font: &Font, target: &EditTarget, on: Switches) -> Suggest {
    let off = || Suggest { on, ..Suggest::default() };
    if !(on.stems || on.distance) {
        return off();
    }
    let Some(master) = active_master(font, target) else { return off() };
    let glyph = edited_glyph(font, target).and_then(|name| font.glyph(name)).map(|g| &**g);
    let stems = if on.stems { stems(session, font, glyph, master) } else { Vec::new() };
    let distance = if on.distance { master.params.get(DISTANCE_PARAMETER).and_then(distance) } else { None };
    Suggest::new(on, stems, distance)
}

fn stems(session: &Session, font: &Font, glyph: Option<&Glyph>, master: &Master) -> Vec<DeclaredStem> {
    let filtered = font.stems.iter().any(|d| d.filter.as_deref().is_some_and(|f| !f.trim().is_empty()));
    let data = if filtered { session.glyph_data().ok() } else { None };
    font.stems
        .iter()
        .zip(master.stem_values.iter())
        .filter(|(def, _)| applies(def, glyph, font, data.as_deref(), &master.id))
        .map(|(def, &width)| DeclaredStem { width, horizontal: def.horizontal })
        .collect()
}

/// Whether a stem is suggested in `glyph`: always without a filter, and also when its filter does not read as a glyph
/// predicate.
fn applies(def: &StemDef, glyph: Option<&Glyph>, font: &Font, data: Option<&GlyphData>, master: &str) -> bool {
    let Some(text) = def.filter.as_deref().map(str::trim).filter(|t| !t.is_empty()) else { return true };
    let (Some(glyph), Some(data)) = (glyph, data) else { return true };
    let Ok(scope) = glyphcraft_glyphquery::parse_predicate(text) else { return true };
    let Ok(env) = glyphcraft_glyphquery::Env::new(font, data, Some(master)) else { return true };
    glyphcraft_glyphquery::guide_in_scope(Some(&scope), glyph, &env)
}

/// `suggestDistance` as `(x, y)`: a dictionary with `x` and `y` (a missing one is 0), an array of two numbers, or one
/// number for both.
pub fn distance(value: &Value) -> Option<(f64, f64)> {
    let num = |v: &Value| v.as_num().map(|n| n.as_f64()).or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()));
    if let Some(d) = value.as_dict() {
        let (x, y) = (d.get("x").and_then(num), d.get("y").and_then(num));
        return (x.is_some() || y.is_some()).then(|| (x.unwrap_or(0.0), y.unwrap_or(0.0)));
    }
    if let Some(a) = value.as_array() {
        let mut items = a.items.iter();
        return match (items.next().and_then(num), items.next().and_then(num), items.next()) {
            (Some(x), Some(y), None) => Some((x, y)),
            _ => None,
        };
    }
    num(value).map(|v| (v, v))
}

#[cfg(test)]
mod tests {
    use glyphcraft_engine::model::plist::{Array, Dict, Number, Value};

    use super::distance;

    #[test]
    fn suggest_distance_reads_a_dictionary_an_array_or_one_number() {
        let n = |v: i64| Value::Number(Number::int(v));
        let mut d = Dict::new();
        d.insert("x", n(30));
        assert_eq!(distance(&Value::Dict(d)), Some((30.0, 0.0)));
        assert_eq!(distance(&Value::Array(Array { items: vec![n(10), n(20)], ..Default::default() })), Some((10.0, 20.0)));
        assert_eq!(distance(&n(12)), Some((12.0, 12.0)));
        assert_eq!(distance(&Value::Dict(Dict::new())), None);
    }
}
