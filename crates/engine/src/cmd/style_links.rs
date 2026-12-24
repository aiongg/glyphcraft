//! The links between the styles of a family: a style names the one it is the bold or the italic of
//! (its Link Style), and an export builds its four-style family from that name.
//!
//! What a link stands for is read before an edit ([`StyleLinks::of`]) and kept after it: a renamed
//! style takes the links to it along ([`StyleLinks::follow`]), a removed one leaves none behind
//! ([`StyleLinks::release`]).
//!
//! - A bold or italic style without a Link Style is linked to the one its own name gives without
//!   Bold and Italic, else to Regular, as an export reads it.
//! - A name stands for the static styles of the linked style's own family that have it, else for
//!   those of other families, else for those that have it but for letter case.
//! - Where several styles have the name, a link stays while one of them keeps it.
//! - A link to a style the font does not have stays as it is: its file can be another one.

use std::sync::Arc;

use glyphcraft_compile::info::linked_style_words;
use glyphcraft_fontinfo::target::instance_name;
use glyphcraft_fontinfo::warnings::family_of;
use glyphcraft_model::{Font, Instance};

use super::instances::is_static;

/// The base style of a bold or italic style whose name says nothing else.
const REGULAR: &str = "Regular";

/// The links of a font as they are before an edit.
pub(super) struct StyleLinks {
    /// The name of every export entry.
    names: Vec<String>,
    links: Vec<Link>,
}

struct Link {
    /// The entry that is linked.
    from: usize,
    /// The Link Style it states.
    stated: Option<String>,
    /// The entries the name stands for; never empty.
    to: Vec<usize>,
}

fn name_of(inst: &Instance) -> String {
    instance_name(inst).trim().to_string()
}

fn stated(inst: &Instance) -> Option<String> {
    inst.link_style.as_deref().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string)
}

/// The style `inst` is linked to without stating one.
fn implied(inst: &Instance) -> Option<String> {
    if !inst.is_bold && !inst.is_italic {
        return None;
    }
    let words = linked_style_words(&name_of(inst), inst.is_bold, inst.is_italic);
    Some(if words.is_empty() { REGULAR.to_string() } else { words })
}

impl StyleLinks {
    pub(super) fn of(font: &Font) -> Self {
        let names: Vec<String> = font.instances.iter().map(name_of).collect();
        let statics = || font.instances.iter().enumerate().filter(|(_, i)| is_static(i));
        let mut links = Vec::new();
        for (from, inst) in statics() {
            let own = stated(inst);
            let Some(name) = own.clone().or_else(|| implied(inst)) else { continue };
            let family = family_of(font, inst);
            let holders = |same: &dyn Fn(&str) -> bool| -> Vec<usize> {
                // A name can only imply another style.
                let all = || statics().filter(|(i, _)| (own.is_some() || *i != from) && names.get(*i).is_some_and(|n| same(n)));
                let near: Vec<usize> = all().filter(|(_, other)| family_of(font, other) == family).map(|(i, _)| i).collect();
                if near.is_empty() { all().map(|(i, _)| i).collect() } else { near }
            };
            let mut to = holders(&|n| n == name);
            if to.is_empty() {
                to = holders(&|n| n.eq_ignore_ascii_case(&name));
            }
            if !to.is_empty() {
                links.push(Link { from, stated: own, to });
            }
        }
        StyleLinks { names, links }
    }

    /// After an edit that changed names and left the entries where they were: a link whose styles
    /// all got another name states the new one. One the edit itself changed stays as it is.
    pub(super) fn follow(&self, font: &mut Font) {
        let now: Vec<String> = font.instances.iter().map(name_of).collect();
        if now == self.names || now.len() != self.names.len() {
            return;
        }
        let renamed = |i: &usize| now.get(*i) != self.names.get(*i);
        let mut changes: Vec<(usize, String)> = Vec::new();
        for link in self.links.iter().filter(|link| link.to.iter().all(renamed)) {
            let Some(name) = link.to.first().and_then(|i| now.get(*i)).filter(|n| !n.is_empty()) else { continue };
            let Some(inst) = font.instances.get(link.from) else { continue };
            let own = stated(inst);
            // Without a stated one, the name can give the right style as it is, and the entry can have become an upright.
            let fits = own.is_none() && implied(inst).is_none_or(|n| n == *name);
            if own == link.stated && !fits {
                changes.push((link.from, name.clone()));
            }
        }
        if changes.is_empty() {
            return;
        }
        let instances = Arc::make_mut(&mut font.instances);
        for (i, name) in changes {
            if let Some(inst) = instances.get_mut(i) {
                inst.link_style = Some(name);
            }
        }
    }

    /// Before the entries `gone` are taken out: clears the Link Style of each style that stays and is linked to them
    /// alone. It is then no bold of another style either, unless its own name calls it Bold. Returns the names of the
    /// styles.
    pub(super) fn release(&self, font: &mut Font, gone: &[usize]) -> Vec<String> {
        let lost = |link: &&Link| link.stated.is_some() && !gone.contains(&link.from) && link.to.iter().all(|i| gone.contains(i));
        let linked: Vec<usize> = self.links.iter().filter(lost).map(|link| link.from).collect();
        if linked.is_empty() {
            return Vec::new();
        }
        let instances = Arc::make_mut(&mut font.instances);
        let mut out = Vec::with_capacity(linked.len());
        for i in linked {
            let Some(inst) = instances.get_mut(i) else { continue };
            let name = name_of(inst);
            inst.link_style = None;
            inst.is_bold &= name.split_whitespace().any(|word| word == "Bold");
            out.push(name);
        }
        out
    }
}
