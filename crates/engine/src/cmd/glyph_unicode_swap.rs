//! Swap Unicode Values (`glyph.swapUnicodes`): a glyph gets code points that another one has, and the other one gets those
//! it gives up.

use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind};

const ID: &str = "glyph.swapUnicodes";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.swapUnicodes",
            "Swap Unicode Values",
            [],
            None,
            "{glyph: name, unicodes: [hex | number]} gives the glyph these code points instead of its own (hex text such as \"0041\" or \"U+0041\", or a number). Every other glyph that has one of them loses it, and the first of those glyphs in glyph order gets the code points the glyph had and no longer has → {glyphs: [{glyph, unicodes: [hex]}] (the glyphs that changed)}",
            has_doc,
            swap_unicodes
        )
        .targets(&[TargetKind::Glyphs]),
    ]
}

fn swap_unicodes(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new(ID, p)?;
    let name = p.str("glyph")?.to_string();
    let codes = super::common::code_points(&p, "unicodes")?.ok_or_else(|| p.bad("`unicodes` is required"))?;
    let font = s.font()?;
    let Some(glyph) = font.glyph(&name) else {
        return Err(p.bad(format!("there is no glyph `{name}`")));
    };
    let mut given: Vec<u32> = glyph.unicodes.iter().copied().filter(|code| !codes.contains(code)).collect();
    let mut changes: Vec<(String, Vec<u32>)> = vec![(name.clone(), codes.clone())];
    for other in font.glyphs.iter().filter(|g| g.name != name && g.unicodes.iter().any(|code| codes.contains(code))) {
        let mut now: Vec<u32> = other.unicodes.iter().copied().filter(|code| !codes.contains(code)).collect();
        for code in std::mem::take(&mut given) {
            if !now.contains(&code) {
                now.push(code);
            }
        }
        changes.push((other.name.clone(), now));
    }
    changes.retain(|(name, codes)| font.glyph(name).is_some_and(|g| g.unicodes != *codes));
    if !changes.is_empty() {
        s.edit("Swap Unicode Values", |font| {
            for (name, codes) in &changes {
                font.glyph_mut(name)?.unicodes = codes.clone();
            }
            Ok(())
        })?;
    }
    let hex = |codes: &[u32]| codes.iter().map(|code| format!("{code:04X}")).collect::<Vec<String>>();
    let rows: Vec<Value> = changes.iter().map(|(name, codes)| json!({ "glyph": name, "unicodes": hex(codes) })).collect();
    Ok(json!({ "glyphs": rows }))
}
