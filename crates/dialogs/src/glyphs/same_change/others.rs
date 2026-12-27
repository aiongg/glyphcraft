//! The other glyphs that have a component in the same place, and how they look with the change. The engine says which they
//! are and what each still lacks of the change.

use std::collections::HashMap;

use glyphcraft_geom::BezPath;
use glyphcraft_kit::engine::{History, Session};
use glyphcraft_kit::{Value, json, plain};
use glyphcraft_widgets::changed_component::{ChangedComponent, component_at};

pub const COMMAND: &str = "component.sameChange";

/// A glyph with the component.
pub struct Other {
    pub name: String,
    pub character: Option<char>,
    pub width: f64,
    /// The component where it is now, and the glyph with the change.
    pub was: BezPath,
    pub then: BezPath,
    /// Why it can't be changed.
    pub problem: Option<String>,
    /// Marked Reviewed: only changed when one ticks it.
    pub reviewed: bool,
}

/// The parameters of [`COMMAND`] for the change of `source` in these glyphs.
pub fn params(source: &ChangedComponent, glyphs: &[&str], every_master: bool) -> Value {
    json!({ "glyph": source.glyph, "component": source.at, "master": source.master, "glyphs": glyphs, "allMasters": every_master })
}

/// The glyphs that have the component of `source` where that was before, each with the change made in `session`, which is a
/// copy. A copy has no steps of Undo, and the engine reads the change from them: `history` are those of the font.
pub fn others(session: &mut Session, history: History, source: &ChangedComponent) -> Result<Vec<Other>, String> {
    session.doc_mut().map_err(|e| plain(&e))?.history = history;
    let asked = json!({ "glyph": source.glyph, "component": source.at, "master": source.master });
    let listed = session.query("component.sameChangeGlyphs", &asked).map_err(|e| plain(&e))?;
    let font = session.font().map_err(|e| plain(&e))?;
    let Some(base) = font.glyph(&source.base).and_then(|base| font.outline_of(base, &source.master).ok()) else { return Ok(Vec::new()) };
    let other = |row: &Value| {
        let glyph = font.glyph(row["glyph"].as_str()?)?;
        let layer = glyph.layer(&source.master)?;
        let component = component_at(layer, usize::try_from(row["component"].as_u64()?).ok()?)?;
        Some(Other {
            name: glyph.name.to_string(),
            character: glyph.unicodes.first().copied().and_then(char::from_u32),
            width: layer.width,
            was: component.affine() * base.clone(),
            then: BezPath::new(),
            problem: row["problem"].as_str().map(str::to_owned),
            reviewed: row["reviewed"].as_bool().unwrap_or(false),
        })
    };
    let mut found: Vec<Other> = listed["glyphs"].as_array().into_iter().flatten().filter_map(other).collect();
    let can: Vec<&str> = found.iter().filter(|other| other.problem.is_none()).map(|other| other.name.as_str()).collect();
    if !can.is_empty() {
        let reply = session.execute(COMMAND, &params(source, &can, false)).map_err(|e| plain(&e))?;
        let skipped = reply["skipped"].as_array().into_iter().flatten();
        let skipped: HashMap<&str, &str> = skipped.filter_map(|row| Some((row["glyph"].as_str()?, row["problem"].as_str()?))).collect();
        for other in &mut found {
            if let Some(problem) = skipped.get(other.name.as_str()) {
                other.problem = Some((*problem).to_owned());
            }
        }
    }
    let font = session.font().map_err(|e| plain(&e))?;
    for other in &mut found {
        let Some((glyph, layer)) = font.glyph(&other.name).and_then(|glyph| Some((glyph, glyph.layer(&source.master)?))) else { continue };
        other.width = layer.width;
        other.then = font.layer_outline_of(glyph, layer).unwrap_or_default();
    }
    Ok(found)
}
