//! What the screen holds: which mark stands on which base glyph, and at which anchor.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use unicode_normalization::UnicodeNormalization as _;

use super::known::Known;
use super::{for_marks, stem};
use crate::places::shared::order::Kind;
use crate::places::shared::weights::Weight;

/// What one chooses on the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    /// A mark: it shows on every base glyph.
    #[default]
    Mark,
    /// A base glyph: every mark shows on it.
    Base,
}

/// The head over a group of cells or rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    Uppercase,
    Lowercase,
    /// Letters of a script without case, and forms of letters.
    Letters,
    /// Marks that carry another mark.
    Marks,
    /// An anchor; `None` for marks that have none.
    At(Option<Arc<str>>),
}

impl Head {
    pub fn of(known: &Known, name: &str) -> Head {
        match known.order.entry(name).map(|e| e.kind.plain()) {
            Some(Kind::Upper) => Head::Uppercase,
            Some(Kind::Lower) => Head::Lowercase,
            Some(Kind::Mark) => Head::Marks,
            _ => Head::Letters,
        }
    }
}

/// One mark on one base glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub base: Arc<str>,
    /// The form of the mark that goes on this base glyph.
    pub mark: Arc<str>,
    /// The anchor of the base glyph.
    pub at: Arc<str>,
    /// The base glyph has no such anchor, though its kin do.
    pub missing: bool,
    /// It has the anchor at this weight and lacks it in another drawing.
    pub partly: bool,
}

/// The form of `mark` that goes on `base`: the one for capitals on a capital, where the font has it.
pub fn form(known: &Known, mark: &Arc<str>, base: &str) -> Arc<str> {
    let case = (Head::of(known, base) == Head::Uppercase).then(|| form_for_capitals(known, mark)).flatten();
    case.unwrap_or_else(|| Arc::clone(mark))
}

fn form_for_capitals(known: &Known, mark: &str) -> Option<Arc<str>> {
    let case = format!("{mark}.case");
    known.marks.iter().find(|m| ***m == *case).cloned()
}

/// The marks one chooses from: no accent that stands alone, and no form for capitals of a mark that is there.
pub fn listed(known: &Known) -> Vec<Arc<str>> {
    let all: HashSet<&str> = known.marks.iter().map(|m| &**m).collect();
    let case = |m: &str| m.strip_suffix(".case").is_some_and(|plain| all.contains(plain));
    known.marks.iter().filter(|m| known.typed_after(m) && !case(m)).cloned().collect()
}

/// The mark that the list has for `mark`, which may be its form for capitals.
pub fn plain(known: &Known, mark: &Arc<str>) -> Arc<str> {
    let name = mark.strip_suffix(".case").and_then(|plain| known.marks.iter().find(|m| ***m == *plain));
    name.map_or_else(|| Arc::clone(mark), Arc::clone)
}

/// The anchors of base glyphs at which `mark` sits.
pub fn sits_at(known: &Known, mark: &str) -> Vec<Arc<str>> {
    let mut out: Vec<Arc<str>> = known.places(mark).iter().filter_map(|n| n.strip_prefix('_')).filter(|at| for_marks(at)).map(Arc::from).collect();
    out.sort_by_key(|at| (rank(at), Arc::clone(at)));
    out
}

/// The names of glyphs.
type Names = Arc<HashSet<Arc<str>>>;

/// Whether the character of `name` is one that Unicode writes out as others (LJ, DŽ, Ŀ, ª, º): no accent is missing on it.
fn written_out(known: &Known, name: &str) -> bool {
    let c = known.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    c.is_some_and(|c| {
        let one = std::iter::once(c);
        one.clone().nfkd().ne(one.nfd())
    })
}

/// Where an anchor stands in a list of them: `top`, `bottom`, then the others by name. `UCtop` is the top of capitals.
pub fn rank(at: &str) -> (bool, bool) {
    let plain = at.strip_prefix("UC").unwrap_or(at);
    (plain != "top", plain != "bottom")
}

/// The base glyphs that lack an anchor, worked out once for each anchor and script.
#[derive(Default)]
pub struct Lacking(HashMap<(Arc<str>, Option<String>), Names>);

impl Lacking {
    pub fn at(&mut self, known: &Known, at: &Arc<str>, script: Option<&String>) -> Names {
        let key = (Arc::clone(at), script.cloned());
        let find = || Arc::new(known.lacking(at, script).into_iter().filter(|name| !written_out(known, name)).collect());
        Arc::clone(self.0.entry(key).or_insert_with(find))
    }
}

/// How many cells of `mark` lack the anchor: the ones the grid shows when only the missing ones do.
pub fn missing(known: &Known, weight: &Weight, lacking: &mut Lacking, mark: &Arc<str>) -> usize {
    let script = known.bound(mark).cloned();
    let case = form_for_capitals(known, mark);
    let mut bases: HashSet<Arc<str>> = HashSet::new();
    for at in std::iter::once(mark).chain(case.as_ref()).flat_map(|m| sits_at(known, m)) {
        bases.extend(lacking.at(known, &at, script.as_ref()).iter().cloned());
    }
    bases
        .iter()
        .filter(|base| *base != mark && is_base(known, base) && form(known, mark, base) != **base)
        .filter(|base| cell(known, weight, lacking, base, mark).is_some_and(|c| c.missing || c.partly))
        .count()
}

/// `mark` on `base`: where the font puts it, or missing where it should go.
fn cell(known: &Known, weight: &Weight, lacking: &mut Lacking, base: &Arc<str>, mark: &Arc<str>) -> Option<Cell> {
    let used = form(known, mark, base);
    let script = known.bound(mark).cloned();
    if script.is_some() && known.script(base) != script {
        return None;
    }
    let names = [Arc::clone(base), Arc::clone(&used)];
    if let Some(on) = known.compose(weight, &names).and_then(|puts| puts.into_iter().nth(1)).and_then(|put| put.on) {
        let partly = lacking.at(known, &on.at, script.as_ref()).contains(base);
        return for_marks(&on.at).then(|| Cell { base: Arc::clone(base), mark: used, at: on.at, missing: false, partly });
    }
    let at = sits_at(known, &used).into_iter().find(|at| lacking.at(known, at, script.as_ref()).contains(base))?;
    Some(Cell { base: Arc::clone(base), mark: used, at, missing: true, partly: false })
}

/// Whether marks may stand on `name`: a letter, or a mark that carries another one.
pub fn is_base(known: &Known, name: &str) -> bool {
    known.order.entry(name).is_some_and(|e| known.letter(e) || (e.kind == Kind::Mark && known.stands_on(name)))
}

/// The cells of the screen in their groups: `chosen` on every base glyph, or every mark on `chosen`.
pub fn build(known: &Known, weight: &Weight, lacking: &mut Lacking, by: By, chosen: &Arc<str>, only_missing: bool) -> Vec<(Head, Vec<Cell>)> {
    match by {
        By::Mark => {
            let mut groups: [(Head, Vec<Cell>); 4] = [Head::Uppercase, Head::Lowercase, Head::Letters, Head::Marks].map(|head| (head, Vec::new()));
            for e in known.order.entries.iter() {
                if e.name == *chosen || !is_base(known, &e.name) || form(known, chosen, &e.name) == e.name {
                    continue;
                }
                let Some(cell) = cell(known, weight, lacking, &e.name, chosen) else { continue };
                if only_missing && !(cell.missing || cell.partly) {
                    continue;
                }
                let head = Head::of(known, &e.name);
                if let Some((_, cells)) = groups.iter_mut().find(|(h, _)| *h == head) {
                    cells.push(cell);
                }
            }
            groups.into_iter().filter(|(_, cells)| !cells.is_empty()).collect()
        }
        By::Base => {
            // The cells of each anchor, by its rank and name.
            type ByAnchor = BTreeMap<((bool, bool), Arc<str>), Vec<Cell>>;
            let mut groups: ByAnchor = BTreeMap::new();
            for mark in listed(known).iter().filter(|m| *m != chosen && stem(m) != &**chosen) {
                let Some(cell) = cell(known, weight, lacking, chosen, mark) else { continue };
                if only_missing && !(cell.missing || cell.partly) {
                    continue;
                }
                let key = (rank(&cell.at), Arc::clone(&cell.at));
                groups.entry(key).or_default().push(cell);
            }
            groups.into_iter().map(|((_, at), cells)| (Head::At(Some(at)), cells)).collect()
        }
    }
}
