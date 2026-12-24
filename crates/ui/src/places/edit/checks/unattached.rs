//! Marks that stand right on the canvas and stay where they are in the files: the glyph and the mark have matching
//! anchors, and a line shaped by the font's features leaves the mark at its own place.
//!
//! One base glyph is shaped for each mark and anchor, so that the work grows with the marks and not with the glyphs.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk, MAX_LINES, lines};
use glyphcraft_engine::components::propagate::effective_anchors_for_master_with;
use glyphcraft_model::glyphdata::{Category, SubCategory};
use glyphcraft_textlayout::strings::Shown;

use crate::places::marks::ready::{general, takes_general};

/// The id of the check, which is the window's and not the engine's.
pub const CHECK: &str = "places.notInFeatures";
/// Most pairs shaped in one run.
const MOST: usize = 4_000;

/// Each base glyph and mark whose anchors match and which the features leave apart.
pub fn unattached(session: &mut Session) -> Vec<(Arc<str>, Arc<str>)> {
    let pairs = pairs(session);
    let Some(master) = session.font().ok().and_then(|font| font.default_master().ok().map(|m| m.id.clone())) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for chunk in pairs.chunks(MAX_LINES) {
        let asked = chunk.iter().map(|(base, mark)| LineText::Glyphs(vec![base.to_string(), mark.to_string()])).collect();
        let Ok(made) = lines(session, &LinesAsk::new(asked, Place::Master(master.clone()))) else { break };
        // A font that can't be shaped says so in other checks.
        if !made.shaped {
            break;
        }
        for ((base, mark), line) in chunk.iter().zip(&made.lines) {
            let apart = line.glyphs.iter().any(|g| g.on.is_none() && matches!(&g.shown, Shown::Glyph(name) if name == mark));
            if apart {
                out.push((Arc::clone(base), Arc::clone(mark)));
            }
        }
    }
    out
}

/// One base glyph for each anchor that each mark sits at.
fn pairs(session: &mut Session) -> Vec<(Arc<str>, Arc<str>)> {
    let Ok(data) = session.glyph_data() else { return Vec::new() };
    let Ok(font) = session.font() else { return Vec::new() };
    let Ok(master) = font.default_master() else { return Vec::new() };
    let Ok(all) = effective_anchors_for_master_with(font, Some(&data), &master.id) else { return Vec::new() };
    let anchors = all.anchors;
    let script = |code: Option<u32>, given: &Option<String>| given.clone().or_else(|| data.script_for_code_point(code?).map(str::to_string));
    // The first base glyph with each anchor in each script.
    let mut bases: HashMap<&str, BTreeMap<Option<String>, &str>> = HashMap::new();
    let mut marks = Vec::new();
    for glyph in font.glyphs.iter().filter(|g| g.export) {
        let Some(own) = anchors.get(&glyph.name) else { continue };
        let info = data.lookup(&glyph.name, &glyph.unicodes);
        let code = glyph.unicodes.first().copied();
        let is_mark = info.category.map(|c| c.value) == Some(Category::Mark);
        if is_mark {
            if info.sub_category.map(|s| s.value) == Some(SubCategory::Nonspacing) {
                marks.push((glyph, own, code));
            }
            continue;
        }
        let of = script(code, &glyph.info.script);
        for a in own.iter().filter(|a| !a.name.starts_with('_')) {
            bases.entry(a.name.as_str()).or_default().entry(of.clone()).or_insert(glyph.name.as_str());
        }
    }
    let mut out = Vec::new();
    for (mark, own, code) in marks {
        // A general mark goes on the letters Unicode writes such marks on, every other on those of its own script.
        let shared = code.is_some_and(general);
        let of = if shared { None } else { script(code, &mark.info.script) };
        for at in own.iter().filter_map(|a| a.name.strip_prefix('_')) {
            let Some(carry) = bases.get(at) else { continue };
            let found = carry.iter().find(|(script, _)| match (&of, script.as_deref()) {
                (Some(of), script) => script == Some(of.as_str()),
                (None, Some(script)) => !shared || takes_general(&data, script),
                (None, None) => false,
            });
            if let Some((_, base)) = found {
                out.push((Arc::from(*base), Arc::from(mark.name.as_str())));
                if out.len() >= MOST {
                    return out;
                }
            }
        }
    }
    out
}
