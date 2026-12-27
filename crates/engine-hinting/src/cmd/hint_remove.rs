//! `hint.removeAll`: every hint of a letter in one step, whatever its kind.

use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "hint.removeAll",
            "Remove Hints",
            [],
            None,
            "{glyphs?: [names] (default: every glyph), master?: id (default: every master)} remove the PostScript hints and the TrueType instructions of the glyphs' master layers, as one undo step; for every glyph of the font and every master also the TrueType hinting that came with an opened font. Stems and alignment zones stay, and an export with autohint hints the letters again. Locked glyphs are skipped, and hinting that came with the font stays while a locked glyph uses it → {postscript: count (layers), truetype: count (instructions), imported: count (glyphs), skipped: [name], warnings?: [string]}",
            has_doc,
            run
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

fn run(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("hint.removeAll", v)?;
    let font = s.font()?;
    let given = p.opt_glyphs("glyphs", font)?;
    let glyphs: Vec<String> = given.unwrap_or_else(|| font.glyphs.iter().map(|g| g.name.clone()).collect());
    if let Some(unknown) = glyphs.iter().find(|name| font.glyph(name).is_none()) {
        return Err(p.bad(format!("there is no glyph `{unknown}`")));
    }
    let masters: Vec<String> = match p.opt_str("master")? {
        Some(id) if font.masters.iter().any(|m| m.id == id) => vec![id.to_string()],
        Some(id) => return Err(p.bad(format!("there is no master `{id}`"))),
        None => font.masters.iter().map(|m| m.id.clone()).collect(),
    };
    let named: std::collections::HashSet<&str> = glyphs.iter().map(String::as_str).collect();
    let whole = masters.len() == font.masters.len() && font.glyphs.iter().all(|g| named.contains(g.name.as_str()));
    // Each master with the glyphs that have a layer there: the commands refuse one without.
    let layers: Vec<(String, Vec<String>)> = masters
        .into_iter()
        .map(|id| {
            let there = glyphs.iter().filter(|name| font.glyph(name).is_some_and(|g| g.layer(&id).is_some())).cloned().collect();
            (id, there)
        })
        .collect();
    s.one_step("Remove Hints", |s| {
        let (mut postscript, mut truetype, mut imported) = (0u64, 0u64, 0u64);
        let mut skipped = std::collections::BTreeSet::new();
        let mut warnings: Vec<String> = Vec::new();
        for (master, names) in layers.iter().filter(|(_, names)| !names.is_empty()) {
            let ps = s.execute("hint.ps.clearGlyphHints", &json!({ "glyphs": names, "layers": [master] }))?;
            postscript = postscript.saturating_add(ps.get("cleared").and_then(Value::as_array).map_or(0, |list| list.len() as u64));
            let tt = s.execute("hint.tt.removeHints", &json!({ "glyphs": names, "layer": master }))?;
            truetype = truetype.saturating_add(tt.get("removed").and_then(Value::as_u64).unwrap_or(0));
            for reply in [&ps, &tt] {
                let list = reply.get("skipped").and_then(Value::as_array).into_iter().flatten();
                skipped.extend(list.filter_map(|entry| entry.as_str().or_else(|| entry.get("glyph")?.as_str())).map(str::to_string));
            }
        }
        if whole {
            match s.execute("hint.tt.removeImportedHinting", &json!({})) {
                Ok(reply) => imported = reply.get("glyphs").and_then(Value::as_u64).unwrap_or(0),
                Err(EngineError::Locked(name)) => {
                    warnings.push(format!("the TrueType hinting that came with the font stays: the locked glyph {name} uses it"));
                }
                Err(e) => return Err(e),
            }
        }
        let mut out = json!({ "postscript": postscript, "truetype": truetype, "imported": imported, "skipped": skipped });
        if let (Some(out), false) = (out.as_object_mut(), warnings.is_empty()) {
            out.insert("warnings".into(), json!(warnings));
        }
        Ok(out)
    })
}
