//! What names a master outside its layers, kerning and interpolation weights: parameters by name
//! or id, components pinned to it, and ignored audit results.
//!
//! Renaming a master ([`rename`]) keeps every parameter on the masters it named before. Removing
//! one leaves parameters and components as they are and reports them ([`naming_removed`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_fontinfo::catalog::Names;
use glyphcraft_fontinfo::names::names_of;
use glyphcraft_interp::params::{DISABLE_MASTERS, ORIGIN_BY_NAME};
use glyphcraft_model::plist::{Array, Str, Value as Plist};
use glyphcraft_model::{Font, Master, Param, Shape};

/// Most glyph names one warning lists.
const MAX_GLYPHS: usize = 10;

fn names_a_master(prm: &Param) -> bool {
    matches!(names_of(&prm.name), Names::Master)
}

/// The names in a Disable Masters value, a list or one text with commas or line breaks, as
/// [`glyphcraft_interp::params::disabled_masters`] reads them.
fn listed(value: &Plist) -> Vec<&str> {
    let names: Vec<&str> = match value {
        Plist::Array(a) => a.items.iter().filter_map(Plist::as_str).collect(),
        Plist::String(s) => s.as_str().split([',', '\n', '\r']).collect(),
        _ => Vec::new(),
    };
    names.into_iter().map(str::trim).filter(|n| !n.is_empty()).collect()
}

/// The masters, by their names, that the entries `listed` stand for.
fn holding(names: &[String], listed: &[&str]) -> BTreeSet<usize> {
    names.iter().enumerate().filter(|(_, n)| listed.contains(&n.as_str())).map(|(i, _)| i).collect()
}

// ── Renaming ────────────────────────────────────────────────────────────────────────────────────

/// The masters' ids and names while one of them is renamed.
struct Renaming {
    ids: Vec<String>,
    before: Vec<String>,
    after: Vec<String>,
    /// The renamed master.
    renamed: usize,
}

impl Renaming {
    /// The master `text` names: by id where the parameter takes one, else the first of that name.
    fn named(&self, names: &[String], by_id: bool, text: &str) -> Option<usize> {
        let id = if by_id { self.ids.iter().position(|id| id == text) } else { None };
        id.or_else(|| names.iter().position(|n| n == text))
    }

    /// A value naming one master, `text`, kept on it. `Err` is what the user should know when no
    /// value can say so.
    fn single(&self, param: &str, text: &str) -> Result<Option<String>, String> {
        let by_id = param != ORIGIN_BY_NAME;
        let Some(meant) = self.named(&self.before, by_id, text) else { return Ok(None) };
        if self.named(&self.after, by_id, text) == Some(meant) {
            return Ok(None);
        }
        let name = self.after.get(meant).cloned().unwrap_or_default();
        if self.named(&self.after, by_id, &name) == Some(meant) {
            return Ok(Some(name));
        }
        match self.ids.get(meant) {
            Some(id) if by_id => Ok(Some(id.clone())),
            _ => Err(format!("`{param}` names a master by its name alone, and `{text}` is now the name of another master first")),
        }
    }

    /// A Disable Masters value that leaves out the masters it left out before; `None` when it
    /// does so as it is. Also what the user should know when names can no longer tell them apart.
    fn list(&self, value: &Plist) -> (Option<Plist>, Vec<String>) {
        let (Some(old), Some(new)) = (self.before.get(self.renamed), self.after.get(self.renamed)) else { return (None, Vec::new()) };
        let names = listed(value);
        let meant = holding(&self.before, &names);
        let mut next: Vec<&str> = Vec::with_capacity(names.len().saturating_add(1));
        for name in &names {
            // The old name stays while another master has it.
            if *name != old.as_str() || self.after.contains(old) {
                next.push(name);
            }
            if *name == old.as_str() && !names.contains(&new.as_str()) && !next.contains(&new.as_str()) {
                next.push(new);
            }
        }
        let now = holding(&self.after, &next);
        let mut warnings = Vec::new();
        for i in now.difference(&meant) {
            let name = self.after.get(*i).map_or("", String::as_str);
            warnings.push(format!("`{DISABLE_MASTERS}` goes by name, so it now leaves out master #{i} (`{name}`) too"));
        }
        if next == names {
            return (None, warnings);
        }
        // A name with a comma can only stand in a list.
        let text = matches!(value, Plist::String(_)) && !next.iter().any(|n| n.contains(','));
        let value = if text {
            Plist::String(Str::new(next.join(", ")))
        } else {
            Plist::Array(Array { items: next.iter().map(|n| Plist::String(Str::new(*n))).collect(), ..Default::default() })
        };
        (Some(value), warnings)
    }

    /// `params` with what names a master kept on it; `None` when nothing changes.
    fn params(&self, params: &[Param], owner: &str, warnings: &mut Vec<String>) -> Option<Vec<Param>> {
        let mut out: Option<Vec<Param>> = None;
        for (i, prm) in params.iter().enumerate().filter(|(_, p)| names_a_master(p)) {
            let next = if prm.name == DISABLE_MASTERS {
                let (next, notes) = self.list(&prm.value);
                if !prm.disabled {
                    warnings.extend(notes.into_iter().map(|n| format!("{owner}: {n}")));
                }
                next
            } else {
                match prm.value.as_str().map(|text| self.single(&prm.name, text)) {
                    Some(Ok(next)) => next.map(|t| Plist::String(Str::new(t))),
                    Some(Err(note)) => {
                        if !prm.disabled {
                            warnings.push(format!("{owner}: {note}"));
                        }
                        None
                    }
                    None => None,
                }
            };
            if let Some(value) = next
                && let Some(slot) = out.get_or_insert_with(|| params.to_vec()).get_mut(i)
            {
                slot.value = value;
            }
        }
        out
    }
}

/// Renames master `i` and keeps every parameter that names a master, switched-off ones included,
/// on the masters it named: Disable Masters, the origin, linked metrics, the source of hints. A
/// name that another master has as well is written as an id where the parameter takes one.
/// Returns what the caller should tell the user.
pub(super) fn rename(font: &mut Font, i: usize, name: &str) -> Vec<String> {
    let before: Vec<String> = font.masters.iter().map(|m| m.name.clone()).collect();
    let mut after = before.clone();
    match after.get_mut(i) {
        Some(slot) if slot.as_str() != name => *slot = name.to_string(),
        _ => return Vec::new(),
    }
    let names = Renaming { ids: font.masters.iter().map(|m| m.id.clone()).collect(), before, after, renamed: i };
    let mut warnings = Vec::new();

    if let Some(next) = names.params(&font.info.params.0, "the font", &mut warnings) {
        Arc::make_mut(&mut font.info).params.0 = next;
    }
    let masters: Vec<(usize, Vec<Param>)> = font
        .masters
        .iter()
        .enumerate()
        .filter_map(|(k, m)| names.params(&m.params.0, &format!("master `{}`", font.master_label(m)), &mut warnings).map(|p| (k, p)))
        .collect();
    let list = Arc::make_mut(&mut font.masters);
    for (k, params) in masters {
        if let Some(m) = list.get_mut(k) {
            m.params.0 = params;
        }
    }
    if let Some(m) = list.get_mut(i) {
        m.name = name.to_string();
    }
    let exports: Vec<(usize, Vec<Param>)> = font
        .instances
        .iter()
        .enumerate()
        .filter_map(|(k, inst)| names.params(&inst.params.0, &format!("instance `{}`", inst.name), &mut warnings).map(|p| (k, p)))
        .collect();
    if !exports.is_empty() {
        let list = Arc::make_mut(&mut font.instances);
        for (k, params) in exports {
            if let Some(inst) = list.get_mut(k) {
                inst.params.0 = params;
            }
        }
    }
    warnings
}

// ── Removing ────────────────────────────────────────────────────────────────────────────────────

/// One warning for each parameter, at any level, that names one of the masters `gone` by id or
/// name, and one for the components pinned to them or to their layers.
pub(super) fn naming_removed(font: &Font, gone: &[&Master]) -> Vec<String> {
    let stays = |m: &Master| !gone.iter().any(|g| g.id == m.id);
    let removed = |prm: &Param| -> Vec<String> {
        if !names_a_master(prm) {
            return Vec::new();
        }
        if prm.name == DISABLE_MASTERS {
            // A name a remaining master has too still says something.
            let names = listed(&prm.value);
            let lost = |m: &&&Master| names.contains(&m.name.as_str()) && !font.masters.iter().any(|o| stays(o) && o.name == m.name);
            return gone.iter().filter(lost).map(|m| font.master_label(m).to_string()).collect();
        }
        let Some(text) = prm.value.as_str() else { return Vec::new() };
        gone.iter().find(|m| m.id == text || (!m.name.is_empty() && m.name == text)).map(|m| font.master_label(m).to_string()).into_iter().collect()
    };
    let mut out = Vec::new();
    let mut report = |owner: &str, params: &[Param]| {
        for prm in params {
            out.extend(removed(prm).into_iter().map(|m| format!("{owner}'s parameter `{}` names the deleted master `{m}`", prm.name)));
        }
    };
    report("the font", &font.info.params.0);
    for m in font.masters.iter().filter(|m| stays(m)) {
        report(&format!("master `{}`", font.master_label(m)), &m.params.0);
    }
    for inst in font.instances.iter() {
        report(&format!("instance `{}`", inst.name), &inst.params.0);
    }
    out.extend(pinned_warning(font, gone));
    out
}

/// The glyphs with a component, on a layer that stays, pinned to one of the masters `gone` or to
/// a layer of one.
fn pinned_warning(font: &Font, gone: &[&Master]) -> Option<String> {
    let is_gone = |master: &str| gone.iter().any(|m| m.id == master);
    let pinned = |shape: &Shape| {
        let Shape::Component(c) = shape else { return false };
        c.info
            .master_id
            .as_deref()
            .is_some_and(|id| is_gone(id) || font.glyph(&c.glyph).and_then(|base| c.pinned_layer(base)).is_some_and(|l| is_gone(&l.master)))
    };
    let glyphs: Vec<&str> =
        font.glyphs.iter().filter(|g| g.layers.iter().any(|l| !is_gone(&l.master) && l.shapes.iter().any(pinned))).map(|g| g.name.as_str()).collect();
    if glyphs.is_empty() {
        return None;
    }
    let mut names: Vec<String> = glyphs.iter().take(MAX_GLYPHS).map(|n| format!("`{n}`")).collect();
    if glyphs.len() > MAX_GLYPHS {
        names.push(format!("and {} more", glyphs.len().saturating_sub(MAX_GLYPHS)));
    }
    Some(format!("components in {} are pinned to a deleted master; they now follow the layer they are on", names.join(", ")))
}
