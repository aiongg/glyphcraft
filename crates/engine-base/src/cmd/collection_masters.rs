//! `file.open {faces}`: several members of a font collection as the masters of one document.
//!
//! Each member is read on its own, as `file.open {face}` reads it, and the second and later
//! members are added to the first as masters. Members that do not fit together are refused,
//! naming the first difference, and nothing opens.

#[cfg(test)]
#[path = "collection_masters_tests.rs"]
mod tests;

use glyphcraft_model::{Axis, Font, Master, PerAxis};

use crate::{EngineError, Result};

/// Most members one document takes as masters.
pub(super) const MAX_FACES: usize = 64;

/// One member as read: its font and the OS/2 weight and width classes that place it.
pub(super) struct Member {
    pub face: u32,
    pub font: Font,
    pub weight: u16,
    pub width: u16,
}

/// The OS/2 weight and width classes of member `face` of the file in `bytes`, 400 and 5 (the
/// regular ones) for a member without an OS/2 table.
pub(super) fn classes(bytes: &[u8], face: u32) -> (u16, u16) {
    use skrifa::raw::TableProvider as _;
    let font = skrifa::raw::FileRef::new(bytes).ok().and_then(|f| match f {
        skrifa::raw::FileRef::Font(f) => Some(f),
        skrifa::raw::FileRef::Collection(c) => c.get(face).ok(),
    });
    font.and_then(|f| f.os2().ok()).map_or((400, 5), |t| (t.us_weight_class(), t.us_width_class()))
}

/// The percentage of normal width a `usWidthClass` stands for (OpenType specification, OS/2).
fn width_percent(class: u16) -> f64 {
    match class {
        1 => 50.0,
        2 => 62.5,
        3 => 75.0,
        4 => 87.5,
        6 => 112.5,
        7 => 125.0,
        8 => 150.0,
        9 => 200.0,
        _ => 100.0,
    }
}

fn refuse(message: String) -> EngineError {
    EngineError::BadParams { command: "file.open".into(), message }
}

fn check_count(count: usize) -> Result<()> {
    if !(2..=MAX_FACES).contains(&count) {
        return Err(refuse(format!("`faces` must name 2 to {MAX_FACES} members of the collection")));
    }
    Ok(())
}

/// The first member with the other members added as masters, on a Weight axis, a Width axis or
/// both, wherever the members' classes differ. Each master's name is its member's style name.
pub(super) fn merge(mut members: Vec<Member>) -> Result<(Font, Vec<String>)> {
    check_count(members.len())?;
    let first = members.remove(0);
    let (base_face, mut font) = (first.face, first.font);
    let mut seen = vec![(first.weight, first.width)];
    for m in &members {
        if m.font.masters.len() != 1 || !m.font.axes.is_empty() {
            return Err(refuse(format!("member {} is a variable font or has several masters; open it on its own", m.face)));
        }
        if m.font.units_per_em != font.units_per_em {
            return Err(refuse(format!(
                "members {base_face} and {} have different units per em ({} and {})",
                m.face, font.units_per_em, m.font.units_per_em
            )));
        }
        if seen.contains(&(m.weight, m.width)) {
            return Err(refuse(format!("member {} has the weight and width classes of another member, so the masters would share a place", m.face)));
        }
        seen.push((m.weight, m.width));
        compatible(&font, base_face, m)?;
    }
    if font.masters.len() != 1 || !font.axes.is_empty() {
        return Err(refuse(format!("member {base_face} is a variable font or has several masters; open it on its own")));
    }
    let weights = seen.iter().any(|c| c.0 != first.weight);
    let widths = seen.iter().any(|c| c.1 != first.width);
    let mut axes = Vec::new();
    if weights {
        axes.push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    }
    if widths {
        axes.push(Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() });
    }
    let place = |weight: u16, width: u16| -> Vec<f64> {
        let mut at = Vec::new();
        if weights {
            at.push(f64::from(weight));
        }
        if widths {
            at.push(width_percent(width));
        }
        at
    };
    let mut taken: std::collections::HashSet<String> = font.masters.iter().map(|m| m.id.clone()).collect();
    let mut masters = font.masters.as_ref().clone();
    if let Some(m) = masters.first_mut() {
        m.location = PerAxis::as_read(place(first.weight, first.width));
    }
    let base_defs = font.metrics.clone();
    let mut kerning = font.kerning.as_ref().clone();
    let mut warnings = Vec::new();
    for m in members {
        let id = (2..).map(|n| format!("m{n:02}")).find(|id| !taken.contains(id)).ok_or_else(|| refuse("no free master id".into()))?;
        taken.insert(id.clone());
        let Some(own) = m.font.masters.first() else { continue };
        let values = base_defs.at(base_defs.iter().map(|d| {
            let there = m.font.metrics.iter().find(|o| o.kind == d.kind && o.name == d.name);
            there.and_then(|o| own.metric_values.on(o.id)).copied().unwrap_or_default()
        }));
        let mut name = own.name.clone();
        if masters.iter().any(|o| o.name == name) {
            name = format!("{name} {}", m.face);
        }
        // Stems and numbers are font-wide lists with a value per master: they carry over when the lists agree.
        let stems = m.font.stems.len() == font.stems.len() && m.font.stems.iter().zip(font.stems.iter()).all(|(a, b)| a.horizontal == b.horizontal);
        let numbers = m.font.numbers.iter().map(|n| &n.name).eq(font.numbers.iter().map(|n| &n.name));
        if !stems && !own.stem_values.is_empty() {
            warnings.push(format!("the stem widths of member {} are not kept: member {base_face} has other stems", m.face));
        }
        if !numbers && !own.number_values.is_empty() {
            warnings.push(format!("the numbers of member {} are not kept: member {base_face} has others", m.face));
        }
        let carried = super::kern_carry::kerning_for(&m.font, &own.id, &font.glyphs);
        match &carried {
            Some((_, false)) => {}
            Some((_, true)) => warnings.push(format!(
                "the kerning groups of member {} differ from those of member {base_face}, which the document has: master {name} has the kerning of the groups that differ as pairs of their glyphs",
                m.face
            )),
            None => warnings.push(format!(
                "the kerning groups of member {} differ from those of member {base_face}, which the document has, and have too many glyphs to make pairs of: check the group kerning of master {name}",
                m.face
            )),
        }
        let pairs = carried.as_ref().map_or(m.font.kerning.as_ref(), |(kerning, _)| kerning);
        let mut linked = own.clone();
        glyphcraft_model::guide_data::renumber_lines(&mut linked, |i| {
            let own = m.font.metrics.get(i)?;
            base_defs.iter().position(|d| own.kind == d.kind && own.name == d.name)
        });
        masters.push(Master {
            id: id.clone(),
            name,
            location: PerAxis::as_read(place(m.weight, m.width)),
            metric_values: values,
            stem_values: if stems { font.stems.at(own.stem_values.in_order(&m.font.stems).iter().copied()) } else { Default::default() },
            number_values: if numbers { font.numbers.at(own.number_values.in_order(&m.font.numbers).iter().copied()) } else { Default::default() },
            ..linked
        });
        for g in font.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
            let Some(layer) = m.font.glyph(&g).and_then(|o| o.layer(&own.id)).cloned() else { continue };
            let mut layer = layer;
            layer.id = id.clone();
            layer.master = id.clone();
            font.glyph_mut(&g)?.layers.push(layer);
        }
        for (table, from) in [(&mut kerning.ltr, &pairs.ltr), (&mut kerning.rtl, &pairs.rtl), (&mut kerning.vertical, &pairs.vertical)] {
            for k in from.0.iter().filter(|k| k.master == own.id) {
                table.0.push(glyphcraft_model::MasterKerning { master: id.clone(), firsts: k.firsts.clone() });
            }
        }
        kerning.add_contexts(pairs, &own.id, &id);
        if m.font.features != font.features {
            warnings.push(format!("the OpenType features of member {} are not kept: the document has those of member {base_face}", m.face));
        }
    }
    font.axes = axes.into();
    font.masters = std::sync::Arc::new(masters);
    font.kerning = std::sync::Arc::new(kerning);
    font.check()?;
    Ok((font, warnings))
}

/// Refuses member `m` when its glyphs are not the base font's, or a glyph's outline cannot
/// interpolate with the base's.
fn compatible(base: &Font, base_face: u32, m: &Member) -> Result<()> {
    let base_master = base.masters.first().map(|b| b.id.as_str()).unwrap_or_default();
    let own_master = m.font.masters.first().map(|b| b.id.as_str()).unwrap_or_default();
    if base.glyphs.len() != m.font.glyphs.len() {
        return Err(refuse(format!("members {base_face} and {} have different glyphs ({} and {})", m.face, base.glyphs.len(), m.font.glyphs.len())));
    }
    for g in base.glyphs.iter() {
        let Some(other) = m.font.glyph(&g.name) else {
            return Err(refuse(format!("member {} has no glyph {}, which member {base_face} has", m.face, g.name)));
        };
        match (g.layer(base_master), other.layer(own_master)) {
            (Some(a), Some(b)) if super::match_masters::compatible(a, b) => {}
            _ => {
                return Err(refuse(format!(
                    "glyph {} has different outlines in members {base_face} and {}: they cannot be masters of one font",
                    g.name, m.face
                )));
            }
        }
    }
    Ok(())
}

/// The members `faces` of the collection at `path` as one font with a master each.
pub fn open(path: &std::path::Path, faces: &[u32]) -> Result<(Font, Vec<String>)> {
    // Before any member is read: each one costs a whole parse.
    check_count(faces.len())?;
    if !super::collection::is_collection_file(path) {
        return Err(refuse(format!("{} is not a font collection, so it has no `faces`", path.display())));
    }
    let bytes = crate::io::read_file(path)?;
    let mut members = Vec::new();
    let mut warnings = Vec::new();
    for &face in faces {
        let mut native = false;
        let (font, own) = crate::io::open_source(path, Some(face), &mut native)?;
        warnings.extend(own.into_iter().map(|w| format!("member {face}: {w}")));
        let (weight, width) = classes(&bytes, face);
        members.push(Member { face, font, weight, width });
    }
    let (font, merged) = merge(members)?;
    warnings.extend(merged);
    Ok((font, warnings))
}
