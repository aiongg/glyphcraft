//! The automatic feature code as an export writes it, for what the editor compiles: the previews ([`crate::preview`],
//! [`crate::live`]) and the checks of the code.
//!
//! An export writes the automatic entries anew for the glyphs it holds ([`crate::layout`]), so a font whose stored
//! automatic code is of an earlier state (a glyph was renamed, added or removed since) exports right. The previews and
//! the checks compile the same code; what the font stores stays as it is, and what they report is placed in it
//! ([`glyphcraft_features::stored_place`]).
//!
//! Writing the code reads every glyph's properties and, for a Languagesystems prefix beside kerning, compiles the
//! substitutions once. [`AutomaticCode`] keeps the last results. One holds while what the generators read is the same:
//! the entries, the settings, the glyphs with their names, code points, properties, components and the names of their
//! anchors, and, for that prefix, which glyphs and groups kern. Drawings, widths and the places of anchors count only
//! for the glyphs the generators measure ([`AutoContext::measured`]).
//!
//! A window asks with [`AutomaticCode::known`], which writes nothing, and leaves the writing to a build or a check on
//! another thread.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use glyphcraft_features::auto::{AutoContext, Measured, refresh};
use glyphcraft_interp::instance::values_master;
use glyphcraft_model::axes::named_origin;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::param_names::canonical_params;
use glyphcraft_model::{Features, Font, Glyph, Master, Params, Target};

use crate::export_params::DISABLE_AUTOMATIC;
use crate::layout::{UPDATE_FEATURES, writes_anew};
use crate::live::{NewPair, new_pairs, same, same_settings, same_structure};

/// Most results kept beside those of the documents: of drafts of an entry, and of interpolated fonts.
const MAX_ASIDE: usize = 4;

/// Most lists of glyphs, beside those that export, that results are kept for in a document: masters whose builds hold
/// other glyphs than the font exports, and other ones than each other.
const MAX_LISTS: usize = 4;

/// The automatic prefix whose code goes by the kerning.
const LANGUAGE_SYSTEMS: &str = "Languagesystems";

/// What the generated code goes by beside the names and the structure of the glyphs.
#[derive(Debug, Default)]
struct Reads {
    measured: Measured,
    /// Any drawing may count: predicate tokens choose the glyphs of the code whose kerned scripts are listed.
    everything: bool,
}

/// The entries of a font with the automatic ones as an export writes them.
#[derive(Debug)]
pub struct Written {
    pub features: Arc<Features>,
    reads: Reads,
}

impl Written {
    /// The code goes by drawings, widths or the places of anchors, so it may be another one at each place of a design.
    pub(crate) fn measured(&self) -> bool {
        self.reads.everything || !self.reads.measured.is_empty()
    }

    /// Whether the generators read the same glyphs in `now` as in `before`, the font this was written for. The kerning
    /// is not compared.
    pub(crate) fn holds_for_glyphs(&self, before: &Font, now: &Font) -> bool {
        same_glyphs(before, now, &self.reads)
    }

    /// Whether the code cannot go by the pairs `added` to the kerning of `before`, the font this was written for.
    pub(crate) fn holds_for_pairs(&self, before: &Font, added: &[NewPair]) -> bool {
        added.is_empty() || !lists_language_systems(before)
    }
}

/// A state of a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct State {
    document: u64,
    revision: u64,
}

struct Kept {
    /// What it was written for.
    state: Option<State>,
    font: Font,
    data: Arc<GlyphData>,
    names: Option<Vec<String>>,
    /// `None`: the code could not be written, and an export compiles it as stored.
    written: Option<Arc<Written>>,
}

#[derive(Default)]
struct Store {
    /// How many results were ever kept.
    count: u64,
    /// Of each document's stored entries: for the glyphs that export, and for each list of glyphs that a master's build
    /// holds where these are others.
    stored: Vec<Arc<Kept>>,
    /// Newest last.
    aside: VecDeque<Arc<Kept>>,
    /// The documents closed, of which nothing is kept any more: a build may end after that.
    closed: HashSet<u64>,
}

/// The last automatic code written: a handle to one store that every clone sees.
#[derive(Clone, Default)]
pub struct AutomaticCode {
    store: Arc<Mutex<Store>>,
    state: Option<State>,
    aside: bool,
}

/// What is kept changes no result.
impl PartialEq for AutomaticCode {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for AutomaticCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AutomaticCode")
    }
}

impl AutomaticCode {
    /// The same store for the font of document `document` at `revision`: the result of its stored entries stays until one
    /// of the same or a later revision.
    pub fn of_document(&self, document: u64, revision: u64) -> Self {
        Self { store: Arc::clone(&self.store), state: Some(State { document, revision }), aside: false }
    }

    /// The same store for a font that is not the document's as it is: a draft of an entry, an instance.
    pub fn aside(&self) -> Self {
        Self { aside: true, ..self.clone() }
    }

    /// How many times automatic code was written and kept. What [`AutomaticCode::known`] does not know it may know once
    /// this is another number.
    pub fn count(&self) -> u64 {
        self.store.lock().map_or(0, |store| store.count)
    }

    /// Drops the results of `document`, which was closed, and keeps none that a build of it still brings. Its id is no
    /// other document's later.
    pub fn close(&self, document: u64) {
        let Ok(mut store) = self.store.lock() else { return };
        store.closed.insert(document);
        let is_open = |k: &Arc<Kept>| k.state.is_none_or(|state| state.document != document);
        store.stored.retain(is_open);
        store.aside.retain(is_open);
    }

    /// The entries of `font` with the automatic ones written anew for the glyphs `names` (`None`: those that export);
    /// `None` when they cannot be written, and an export compiles them as stored. Whether it writes them anew at all is
    /// the caller's to ask ([`written_anew_at`]).
    pub fn written(&self, font: &Font, data: &Arc<GlyphData>, names: Option<&[String]>) -> Option<Arc<Written>> {
        if let Some(known) = self.known(font, data, names) {
            return known;
        }
        let names = names.filter(|names| !are_the_exporting(font, names));
        let written = write(font, data, names);
        self.keep(Kept {
            state: self.state,
            font: font.clone(),
            data: Arc::clone(data),
            names: names.map(<[String]>::to_vec),
            written: written.clone(),
        });
        written
    }

    /// What [`AutomaticCode::written`] gives, if it is kept: it takes a comparison of the glyphs and writes nothing.
    pub fn known(&self, font: &Font, data: &Arc<GlyphData>, names: Option<&[String]>) -> Option<Option<Arc<Written>>> {
        let names = names.filter(|names| !are_the_exporting(font, names));
        // The comparison may take a while, so nothing else waits for it.
        let store = self.store.lock().ok()?;
        let own = |k: &&Arc<Kept>| k.state.map(|state| state.document) == self.state.map(|state| state.document);
        let kept: Vec<Arc<Kept>> = store.stored.iter().filter(own).chain(store.aside.iter().rev()).cloned().collect();
        drop(store);
        let found = kept.into_iter().find(|k| k.is_for(font, data, names))?;
        if let Ok(mut store) = self.store.lock()
            && let Some(at) = store.aside.iter().position(|k| Arc::ptr_eq(k, &found))
            && let Some(used) = store.aside.remove(at)
        {
            store.aside.push_back(used);
        }
        Some(found.written.clone())
    }

    fn keep(&self, new: Kept) {
        // A poisoned store is only a cache: the result is not kept.
        let Ok(mut store) = self.store.lock() else { return };
        if self.state.is_some_and(|state| store.closed.contains(&state.document)) {
            return;
        }
        if let Some(state) = self.state.filter(|_| !self.aside) {
            store.keep_stored(state, new);
            return;
        }
        store.count = store.count.saturating_add(1);
        while store.aside.len() >= MAX_ASIDE {
            store.aside.pop_front();
        }
        store.aside.push_back(Arc::new(new));
    }
}

impl Store {
    /// Keeps `new`, of the stored entries at `state`, in place of the result for the same glyphs, unless that is of a later
    /// revision: a build of an earlier one may end after it.
    fn keep_stored(&mut self, state: State, new: Kept) {
        let revision = |k: &Kept| k.state.filter(|other| other.document == state.document).map(|other| other.revision);
        if self.stored.iter().any(|k| k.names == new.names && revision(k).is_some_and(|other| other > state.revision)) {
            return;
        }
        self.stored.retain(|k| revision(k).is_none() || k.names != new.names);
        self.stored.push(Arc::new(new));
        self.count = self.count.saturating_add(1);
        // The font may have moved on from the glyphs of a list.
        let lists = self.stored.iter().enumerate().filter(|(_, k)| k.names.is_some());
        let of_document: Vec<(u64, usize)> = lists.filter_map(|(at, k)| Some((revision(k)?, at))).collect();
        if of_document.len() > MAX_LISTS
            && let Some((_, oldest)) = of_document.into_iter().min()
        {
            self.stored.remove(oldest);
        }
    }
}

impl Kept {
    fn is_for(&self, font: &Font, data: &Arc<GlyphData>, names: Option<&[String]>) -> bool {
        let all = Reads { everything: true, ..Reads::default() };
        let reads = self.written.as_ref().map_or(&all, |written| &written.reads);
        Arc::ptr_eq(&self.data, data)
            && self.names.as_deref() == names
            && same_settings(&self.font, font)
            && same_kerning(&self.font, font)
            && same_glyphs(&self.font, font, reads)
    }
}

/// The master the variable font is built from: the one the font names as its origin, else the first.
pub fn origin(font: &Font) -> Option<&Master> {
    named_origin(font).or_else(|| font.masters.first())
}

/// Whether an export of `target` writes the automatic entries of `font` anew: not from a UFO, and not where the font,
/// the target's master or the instance turns it off.
pub fn written_anew_at(font: &Font, target: &Target) -> bool {
    let (master, instance) = match target {
        Target::Master(id) => (font.master(id).ok(), None),
        Target::Instance(i) => {
            let instance = font.instances.get(*i);
            // Away from the masters an instance has the origin's parameters.
            let master = |inst: &glyphcraft_model::Instance| Some(values_master(font, origin(font)?, &inst.location.in_order(&font.axes)));
            (instance.and_then(master), instance)
        }
    };
    let mut params = Params::default();
    for own in [Some(&font.info.params), master.map(|m| &m.params), instance.map(|i| &i.params)].into_iter().flatten() {
        let own = canonical_params(own);
        for name in [UPDATE_FEATURES, DISABLE_AUTOMATIC] {
            if let Some(value) = own.get(name) {
                params.set(name, value.clone());
            }
        }
    }
    writes_anew(&font.features, font.source.format, &params)
}

fn write(font: &Font, data: &GlyphData, names: Option<&[String]>) -> Option<Arc<Written>> {
    let cx = AutoContext::from_font(font, data, names).ok()?;
    let features = refresh(&font.features, &cx).ok()?.features;
    // The scripts that kern are read from the compiled code. A number in it changes no substitution.
    let everything = lists_language_systems(font) && entries(&features).any(|e| !e.disabled && e.code.contains("$["));
    Some(Arc::new(Written { features: Arc::new(features), reads: Reads { measured: cx.measured(), everything } }))
}

/// Whether `names` are the glyphs of `font` that export, in its order, whatever else is among them (a drawn `.notdef`).
fn are_the_exporting(font: &Font, names: &[String]) -> bool {
    let held = names.iter().map(String::as_str).filter(|name| font.glyphs.get(name).is_some());
    held.eq(font.glyphs.iter().filter(|g| g.export).map(|g| g.name.as_str()))
}

fn entries(features: &Features) -> impl Iterator<Item = &glyphcraft_model::Snippet> {
    features.prefixes.iter().chain(&features.classes).chain(&features.features)
}

fn lists_language_systems(font: &Font) -> bool {
    font.features.prefixes.iter().any(|p| p.automatic && p.name == LANGUAGE_SYSTEMS)
}

/// Whether the generators read the same glyphs in `a` and `b`, fonts of the same settings.
fn same_glyphs(a: &Font, b: &Font, reads: &Reads) -> bool {
    let first = a.masters.first().map(|m| m.id.as_str());
    let placed = |g: &Glyph| first.and_then(|m| g.layer(m)).map(|l| (l.width, l.anchors.iter().map(|a| (a.name.clone(), a.x)).collect::<Vec<_>>()));
    let same_glyph = |a: &Arc<Glyph>, b: &Arc<Glyph>| {
        Arc::ptr_eq(a, b)
            || if reads.everything {
                a == b
            } else {
                same_structure(a, b)
                    && (!reads.measured.drawings.contains(&a.name) || a.layers == b.layers)
                    && (!reads.measured.places.contains(&a.name) || placed(a) == placed(b))
            }
    };
    let (before, now) = (a.glyphs.as_arcs(), b.glyphs.as_arcs());
    before.len() == now.len() && before.iter().zip(now).all(|(a, b)| same_glyph(a, b))
}

/// Whether the same glyphs and groups kern in `a` and `b`, as far as the entries go by it.
fn same_kerning(a: &Font, b: &Font) -> bool {
    !lists_language_systems(a) || same(&a.kerning, &b.kerning) || new_pairs(&a.kerning, &b.kerning).is_some_and(|added| added.is_empty())
}

#[cfg(test)]
#[path = "automatic_tests.rs"]
mod tests;
