//! What an edit takes from a file, brought from the numbers of the file to those of the document.
//!
//! An edit can take a part of a file and leave the others: a layer's outline without its hints, its hints without the outline, the
//! data of a glyph or the masters alone. So a number is read in the drawing it was written for, and rewritten for the drawing the
//! edit leaves. Whose it is, and with that which drawing, says the part that was taken ([`Source`]), never the number.
//!
//! | It comes from | Its numbers are read in |
//! |---|---|
//! | the document | the document's drawing before the edit, by ids, as after any other edit ([`super::follow_layers`]) |
//! | the file | the file's drawing of the same layer |
//!
//! Two things go beyond that:
//!
//! - Global guides, metric lines and stored selections lie outside of the drawing, and a program that doesn't know them leaves their
//!   numbers as they are when it changes the drawing. So where the file says what it said when it was last read or written
//!   ([`Source::base`]), the numbers are read in the drawing it had then. That is asked of a whole list: the links of all global guides
//!   of a master, those of all its metric lines, the stored selections of a glyph. A program that knows them can give one of them the
//!   numbers that the one beside it had, but where it leaves the whole list as it was, each number names the same as a rule. A node that
//!   it moved while the path got or lost another one can't be found that way. So where what a number named is gone from the file, and
//!   something new of the same kind has the number there, it is that ([`Kept::is_node_replaced`]). Two cases can't be told apart from
//!   those and are read wrongly: a program that knows the links gave one by hand to a node whose number another one had before, and one
//!   that doesn't know them drew something else in the place of what a link names.
//! - What the document has loses its node when the outline of the file takes the place of one that was drawn otherwise. Where the file
//!   has the same thing, with the same numbers, it is read as the file's. One of the file's stands for one of the document's: it is not
//!   there for that when another one of the document has become it by following its nodes.
//!
//! A drawing that is the same in both has the same numbers. A node that is not in the drawing the edit leaves is gone, with what the
//! module above says of that. Which node of two drawings is which say the rules that give the ids ([`Kept::worked_out`]).

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::sync::Arc;

use glyphcraft_model::guide_data::{self, Link, MetricLine};
use glyphcraft_model::{Font, Guide, Hint, Kept, Layer, LayerSide, Master, ShapeId};

use super::{Drawn, Next, RemapReport, Renumbered, SIDES, Step, Upkeep, Way, after_steps, changed_from, hints, place, put_layers, set_hints};
use crate::MAX_LAYER_HINTS;
use crate::remap_guides::{Holder, NODE_GONE, Went, follow, has_links, layer_links_gone, master_links_gone, metric_place, went};

/// A file an edit takes parts of, and which parts those are. The hints and guides it takes show by themselves: they have no ids.
pub struct Source<'f> {
    /// Its metrics have the ids of the document's.
    pub file: &'f Font,
    /// What the file held when it was last read or written, where it is the document's own.
    pub base: Option<&'f Font>,
    /// The ids its masters have there, by those they have in the document. Empty when they are the same in both.
    pub masters: HashMap<String, String>,
    /// The glyphs whose own data, with the stored selections, is the file's: their names after the edit.
    pub glyphs: HashSet<String>,
    /// The masters whose user data, with the links of the metric lines, is the file's: their ids in the document.
    pub lines: HashSet<String>,
}

impl Source<'_> {
    /// The id in the file of the master or layer that has the id `id` in the document; `None` when the file has that id for another one.
    fn id<'a>(&'a self, id: &'a str) -> Option<&'a str> {
        match self.masters.get(id) {
            Some(there) => Some(there.as_str()),
            None => (self.masters.is_empty() || !self.file.masters.iter().any(|master| master.id == id)).then_some(id),
        }
    }

    /// The layer `id` of the document's glyph `glyph` in `font`, which is the file or what it held before.
    fn layer<'a>(&self, font: &'a Font, glyph: &str, id: &str) -> Option<&'a Layer> {
        let id = self.id(id)?;
        font.glyph(glyph)?.layers.iter().find(|layer| layer.id == id)
    }

    fn master<'a>(&self, font: &'a Font, id: &str) -> Option<&'a Master> {
        let id = self.id(id)?;
        font.masters.iter().find(|master| master.id == id)
    }
}

/// What the file says of something of the document whose node is gone.
#[derive(Clone, Debug, Default)]
pub struct InFile {
    /// Where the node of a link is, by the id of the master, the metric line after the edit and the link before it.
    pub lines: HashMap<(String, MetricLine, Link), (usize, usize)>,
    /// By glyph and name of a stored selection.
    pub selections: HashMap<(String, String), Instead>,
}

/// Where the nodes and shapes of a stored selection are, by what names them.
#[derive(Clone, Debug, Default)]
pub struct Instead {
    pub nodes: HashMap<(usize, usize), (usize, usize)>,
    pub shapes: HashMap<usize, usize>,
}

/// From one drawing of a layer to another.
struct Trail<'a> {
    from: &'a Layer,
    kept: Kept<'a>,
}

impl<'a> Trail<'a> {
    fn new(from: &'a Layer, to: &'a Layer) -> Trail<'a> {
        Trail { from, kept: Kept::worked_out(from, to) }
    }

    fn has_node(&self, side: LayerSide, (shape, node): (usize, usize)) -> bool {
        self.kept.was_there(side, shape, node)
    }

    fn has_shape(&self, side: LayerSide, shape: usize) -> bool {
        self.from.parts(side).shapes.get(shape).is_some()
    }

    /// Where it is on the same side.
    fn node(&self, side: LayerSide, (shape, node): (usize, usize)) -> Option<(usize, usize)> {
        self.kept.node(side, shape, node).filter(|(there, ..)| *there == side).map(|(_, shape, node)| (shape, node))
    }

    fn shape(&self, side: LayerSide, shape: usize) -> Option<usize> {
        self.kept.shape(side, shape).filter(|(there, _)| *there == side).map(|(_, shape)| shape)
    }
}

/// How the numbers that something outside of a layer has for it come to the layer an edit leaves. Each of the answers is `None` for a
/// number that named nothing, and `Some(None)` for one that names what is gone.
pub struct Ways<'a> {
    document: Option<Trail<'a>>,
    file: Option<Trail<'a>>,
    /// From what the file held to the document before the edit, and to the layer directly: the document may have lost what the file
    /// brings back.
    base: Option<(Option<Trail<'a>>, Trail<'a>)>,
    /// From what the file held to what it holds, worked out when it is asked for.
    since: OnceCell<Kept<'a>>,
}

impl<'a> Ways<'a> {
    /// To the layer `now` of glyph `glyph`, which was `was`.
    pub fn new(source: &Source<'a>, glyph: &str, was: Option<&'a Layer>, now: &'a Layer) -> Ways<'a> {
        let base = source.base.and_then(|base| source.layer(base, glyph, &now.id));
        Ways {
            document: was.map(|was| Trail::new(was, now)),
            file: source.layer(source.file, glyph, &now.id).map(|file| Trail::new(file, now)),
            base: base.map(|base| (was.map(|was| Trail::new(base, was)), Trail::new(base, now))),
            since: OnceCell::new(),
        }
    }

    /// The drawing whose numbers those of the file are; `unchanged` as in [`Ways::node_of_file`].
    pub fn read_in(&self, unchanged: bool) -> Option<&'a Layer> {
        let base = self.base.as_ref().filter(|_| unchanged).map(|(_, direct)| direct);
        base.or(self.file.as_ref()).map(|trail| trail.from)
    }

    /// The way from the file, where `replaced` says that what a number named when the file was last read or written is gone there and
    /// something new has the number.
    fn since(&self, replaced: impl Fn(&Kept<'a>) -> bool) -> Option<&Trail<'a>> {
        let (file, (_, base)) = (self.file.as_ref()?, self.base.as_ref()?);
        let since = self.since.get_or_init(|| Kept::worked_out(base.from, file.from));
        replaced(since).then_some(file)
    }

    /// The node that the document named by these numbers.
    pub fn node_of_document(&self, side: LayerSide, node: (usize, usize)) -> Option<Option<(usize, usize)>> {
        let document = self.document.as_ref().filter(|document| document.has_node(side, node))?;
        Some(document.node(side, node))
    }

    /// The node that the file names by these numbers; `unchanged`: the list they are in is as it was when the file was last read or
    /// written.
    pub fn node_of_file(&self, side: LayerSide, node: (usize, usize), unchanged: bool) -> Option<Option<(usize, usize)>> {
        if let Some((base, direct)) = self.base.as_ref().filter(|_| unchanged) {
            let through = || self.document.as_ref()?.node(side, base.as_ref()?.node(side, node)?);
            let moved = || self.since(|since| since.is_node_replaced(side, node.0, node.1))?.node(side, node);
            return direct.has_node(side, node).then(|| through().or_else(|| direct.node(side, node)).or_else(moved));
        }
        let file = self.file.as_ref().filter(|file| file.has_node(side, node))?;
        Some(file.node(side, node))
    }

    /// [`Ways::node_of_file`] for a shape.
    pub fn shape_of_file(&self, side: LayerSide, shape: usize, unchanged: bool) -> Option<Option<usize>> {
        if let Some((base, direct)) = self.base.as_ref().filter(|_| unchanged) {
            let through = || self.document.as_ref()?.shape(side, base.as_ref()?.shape(side, shape)?);
            let moved = || self.since(|since| since.is_shape_replaced(side, shape))?.shape(side, shape);
            return direct.has_shape(side, shape).then(|| through().or_else(|| direct.shape(side, shape)).or_else(moved));
        }
        let file = self.file.as_ref().filter(|file| file.has_shape(side, shape))?;
        Some(file.shape(side, shape))
    }
}

/// What becomes of a hint or guide in the drawing an edit leaves.
enum Fate<T> {
    /// The file's own.
    OfFile,
    /// The document's: what it says after it followed its nodes.
    Follows(T),
    /// The document's: something it names is gone.
    Loses,
}

/// Which of `now`, the hints or guides of a list, are the document's and stand for one of `theirs`, those of the file. `fates` says what
/// becomes of each of `now`, and `after` what one of the file says in the drawing the edit leaves; `None` when it loses something. Two
/// that are equal have the same `key`; the work grows with the lists alone where all with the same key are equal.
fn stand_for_theirs<T: PartialEq, K: Eq + Hash>(
    now: &[T],
    fates: &[Fate<T>],
    theirs: &[T],
    key: impl Fn(&T) -> K,
    after: impl Fn(&T) -> Option<T>,
) -> Vec<bool> {
    let mut found = vec![false; now.len()];
    if theirs.is_empty() || !fates.iter().any(|fate| matches!(fate, Fate::Loses)) {
        return found;
    }
    let says: Vec<Option<T>> = theirs.iter().map(after).collect();
    // Those of the file that keep all they name and that none of the document's stands for yet.
    let mut left: Vec<bool> = says.iter().map(Option::is_some).collect();
    let mut by_raw: HashMap<K, VecDeque<usize>> = HashMap::new();
    let mut by_after: HashMap<K, VecDeque<usize>> = HashMap::new();
    for (at, (raw, says)) in theirs.iter().zip(&says).enumerate() {
        let Some(says) = says else { continue };
        by_raw.entry(key(raw)).or_default().push_back(at);
        by_after.entry(key(says)).or_default().push_back(at);
    }
    for fate in fates {
        if let Fate::Follows(one) = fate {
            take(by_after.get_mut(&key(one)), &mut left, |at| says.get(at).and_then(Option::as_ref) == Some(one));
        }
    }
    for ((one, fate), found) in now.iter().zip(fates).zip(&mut found) {
        if matches!(fate, Fate::Loses) {
            *found = take(by_raw.get_mut(&key(one)), &mut left, |at| theirs.get(at) == Some(one));
        }
    }
    found
}

/// Takes the first of `among` that is `left` and that `is_it` says yes to, and says whether there is one. Those that are no longer left
/// go from `among`.
fn take(among: Option<&mut VecDeque<usize>>, left: &mut [bool], is_it: impl Fn(usize) -> bool) -> bool {
    let Some(among) = among else { return false };
    let mut nth = 0;
    while let Some(at) = among.get(nth).copied() {
        let is_left = left.get_mut(at).filter(|left| **left);
        if is_left.is_some() && !is_it(at) {
            nth += 1;
            continue;
        }
        among.remove(nth);
        if let Some(left) = is_left {
            *left = false;
            return true;
        }
    }
    false
}

/// Brings the hints and guides in the layers of `next`, which takes parts of `source` into `old`, to the numbers of the drawing they
/// are in: those of the file, and those of the document that stand for one of the file. These are new then and stand as they are. The
/// others follow their nodes once `next` is numbered.
pub fn settle_layers(old: &Font, next: &mut Font, source: &Source<'_>, done: &Renumbered, upkeep: &mut Upkeep) {
    let mut edits = Vec::new();
    for (i, glyph) in next.glyphs.as_arcs().iter().enumerate() {
        let Some(was) = changed_from(old, i, glyph, done) else { continue };
        let mut found = Vec::new();
        for (nth, layer) in glyph.layers.iter().enumerate() {
            if SIDES.into_iter().all(|side| hints(layer, side).is_empty()) && !has_links(layer) {
                continue;
            }
            let Some(file) = source.layer(source.file, &glyph.name, &layer.id) else { continue };
            let was = was.layers.iter().find(|was| was.id == layer.id);
            let mut report = RemapReport::default();
            if let Some(out) = settle_layer(was, file, layer, &glyph.name, &mut report) {
                found.push((nth, out));
            }
            upkeep.add(&glyph.name, &layer.id, report);
        }
        if !found.is_empty() {
            edits.push((i, found));
        }
    }
    put_layers(next, edits);
}

fn settle_layer(was: Option<&Layer>, file: &Layer, now: &Layer, glyph: &str, report: &mut RemapReport) -> Option<Layer> {
    let ids = || {
        let of = move |side| hints(now, side).iter().map(|hint| hint.id).chain(now.parts(side).guides.iter().map(|guide| guide.id));
        SIDES.into_iter().flat_map(of)
    };
    let drawn_as = |there: &Layer| SIDES.into_iter().all(|side| there.parts(side).shapes == now.parts(side).shapes);
    // Most layers are taken as a whole, or have nothing of the file's and the drawing they had.
    let theirs_stand = ids().all(|id| !id.is_none()) || drawn_as(file);
    let own_stand = ids().all(|id| id.is_none()) || was.is_some_and(|was| Kept::is_all(was, now));
    if theirs_stand && own_stand {
        return None;
    }
    let of_file = Kept::worked_out(file, now);
    let of_document = was.map(|was| (was, Kept::worked_out(was, now)));
    let mut out: Option<Layer> = None;
    let found = SIDES.map(|side| settle_hints(of_document.as_ref(), (file, &of_file), now, side, glyph, report));
    if found.iter().any(Option::is_some) {
        set_hints(out.get_or_insert_with(|| now.clone()), found);
    }
    for side in SIDES {
        let on = |kept: Option<&Kept<'_>>, link: &Link| match kept {
            Some(kept) if link.glyph.is_none() => went(kept, link, side, side),
            _ => Went::Nowhere,
        };
        let from_document = |link: &Link| on(of_document.as_ref().map(|(_, kept)| kept), link);
        let settled = settle_guides(now.parts(side).guides, file.parts(side).guides, from_document, |link| on(Some(&of_file), link));
        for one in settled {
            if !one.gone.is_empty() {
                report.removed.push(layer_links_gone(glyph, now, side, one.at, one.gone.len()));
            }
            let layer = out.get_or_insert_with(|| now.clone());
            let list = match side {
                LayerSide::Foreground => Some(&mut layer.info.guides),
                LayerSide::Background => layer.info.background.as_mut().map(|b| &mut b.guides),
            };
            one.write(list.map(Vec::as_mut_slice).unwrap_or_default());
        }
    }
    out
}

/// The hints of the side `side` of `now`; `None` when they stay as they are.
fn settle_hints(
    document: Option<&(&Layer, Kept<'_>)>,
    (file, of_file): (&Layer, &Kept<'_>),
    now: &Layer,
    side: LayerSide,
    glyph: &str,
    report: &mut RemapReport,
) -> Option<Vec<Hint>> {
    let (here, there) = (Drawn::of(now, side), Drawn::of(file, side));
    if here.hints.is_empty() || here.hints.len() > MAX_LAYER_HINTS {
        return None;
    }
    let from_file = Step { was: &there, now: &here, way: Way::Kept { kept: of_file, from: side, to: side }, created: None };
    let own = document.map(|(was, kept)| (Drawn::of(was, side), kept));
    let from_document = own.as_ref().map(|(was, kept)| Step { was, now: &here, way: Way::Kept { kept, from: side, to: side }, created: None });
    // What a hint says after it followed its nodes; `None` when one is gone.
    let after = |step: &Step<'_>, hint: &Hint| {
        let mut lost = RemapReport::default();
        let next = step.follow(hint, hint, &mut lost);
        let mut hint = hint.clone();
        match next {
            Next::Goes(_) => return None,
            Next::Becomes(value) => hint.value = value,
            Next::Stands => {}
        }
        lost.is_empty().then_some(hint)
    };
    let fate = |hint: &Hint| match &from_document {
        _ if hint.id.is_none() => Fate::OfFile,
        Some(step) => after(step, hint).map_or(Fate::Loses, Fate::Follows),
        None => Fate::Follows(hint.clone()),
    };
    let fates: Vec<Fate<Hint>> = here.hints.iter().map(fate).collect();
    let theirs: &[Hint] = if there.hints.len() > MAX_LAYER_HINTS { &[] } else { there.hints };
    let as_theirs = stand_for_theirs(here.hints, &fates, theirs, |hint| hint.family, |hint| after(&from_file, hint));

    let mut listed = here.hints.to_vec();
    for (hint, _) in listed.iter_mut().zip(&as_theirs).filter(|(_, as_theirs)| **as_theirs) {
        hint.id = ShapeId::default();
    }
    let drawn = Drawn { hints: &listed, ..Drawn::of(now, side) };
    let pairs = listed.iter().map(|hint| hint.id.is_none().then_some((&from_file, hint))).collect();
    let found = after_steps(&drawn, pairs, &place(glyph, now, side), report);
    found.or_else(|| as_theirs.contains(&true).then_some(listed))
}

/// A guide of a list whose links are those of the file, brought to the drawing the edit leaves.
struct Settled {
    at: usize,
    links: Vec<Link>,
    gone: Vec<Link>,
}

impl Settled {
    fn write(self, guides: &mut [Guide]) {
        if let Some(guide) = guides.get_mut(self.at) {
            guide.id = ShapeId::default();
            // No longer than the list it had, so storing it cannot fail.
            let _ = guide_data::set_links(guide, &self.links);
        }
    }
}

/// The guides of `now` whose links change, or that become new ones because they stand for one of `theirs`, the guides of the file.
fn settle_guides(now: &[Guide], theirs: &[Guide], from_document: impl Fn(&Link) -> Went, from_file: impl Fn(&Link) -> Went) -> Vec<Settled> {
    fn after(links: &[Link], went: impl Fn(&Link) -> Went) -> Option<Vec<Link>> {
        match follow(links, links, went) {
            None => Some(links.to_vec()),
            Some((links, gone)) => gone.is_empty().then_some(links),
        }
    }
    let named: Vec<Vec<Link>> = now.iter().map(guide_data::links).collect();
    if named.iter().all(Vec::is_empty) {
        return Vec::new();
    }
    let fate = |(guide, links): (&Guide, &Vec<Link>)| {
        if guide.id.is_none() { Fate::OfFile } else { after(links, &from_document).map_or(Fate::Loses, Fate::Follows) }
    };
    let fates: Vec<Fate<Vec<Link>>> = now.iter().zip(&named).map(fate).collect();
    let theirs = linked(theirs);
    let as_theirs = stand_for_theirs(&named, &fates, &theirs, Vec::clone, |links| after(links, &from_file));
    let mut out = Vec::new();
    for (at, ((links, fate), as_theirs)) in named.into_iter().zip(&fates).zip(as_theirs).enumerate() {
        if links.is_empty() || !(as_theirs || matches!(fate, Fate::OfFile)) {
            continue;
        }
        match follow(&links, &links, &from_file) {
            Some((links, gone)) => out.push(Settled { at, links, gone }),
            None if as_theirs => out.push(Settled { at, links, gone: Vec::new() }),
            None => {}
        }
    }
    out
}

/// The links of each of `guides` that has some.
fn linked(guides: &[Guide]) -> Vec<Vec<Link>> {
    guides.iter().map(guide_data::links).filter(|links| !links.is_empty()).collect()
}

/// The links of the metric lines of a master, or some of them.
type LineLinks = Vec<(MetricLine, Link)>;

/// What a master gets, by its index: guides, and the links of its lines where those are the file's.
type MasterEdit = (usize, Vec<Settled>, Option<LineLinks>);

/// Asks where a node is that something names ([`Ways::node_of_document`], [`Ways::node_of_file`]).
type Ask<'f> = dyn Fn(&Ways<'_>, (usize, usize)) -> Option<Option<(usize, usize)>> + 'f;

/// [`settle_layers`] for the global guides of the masters and the links of their metric lines. Of a link of the document whose node is
/// gone, `done` gets where the file has it.
pub fn settle_masters(old: &Font, next: &mut Font, source: &Source<'_>, done: &mut Renumbered, upkeep: &mut Upkeep) {
    let mut report = RemapReport::default();
    let mut edits: Vec<MasterEdit> = Vec::new();
    for (nth, master) in next.masters.iter().enumerate() {
        let lines = guide_data::line_links(master);
        let lines_of_file = source.lines.contains(&master.id);
        if lines_of_file {
            done.put_back_lines(&master.id);
        }
        let guides_of_file = master.guides.iter().any(|guide| guide.id.is_none());
        let mut names: BTreeSet<String> = master.guides.iter().flat_map(guide_data::links).filter_map(|link| link.glyph).collect();
        names.extend(lines.iter().filter_map(|(_, link)| link.glyph.clone()));
        if names.is_empty() {
            continue;
        }
        let theirs = source.master(source.file, &master.id);
        let base = source.base.and_then(|base| source.master(base, &master.id));
        let mut ways: HashMap<&str, Ways<'_>> = HashMap::new();
        for name in &names {
            let Some(now) = next.glyph(name) else { continue };
            let was = done.glyph_before(old, name);
            if !lines_of_file && !guides_of_file && was.is_some_and(|was| Arc::ptr_eq(was, now)) {
                continue;
            }
            let of_master = |layer: &&Layer| layer.id == master.id;
            let Some(layer) = now.layers.iter().find(of_master) else { continue };
            ways.insert(name, Ways::new(source, name, was.and_then(|was| was.layers.iter().find(of_master)), layer));
        }
        if ways.is_empty() && !lines_of_file {
            continue;
        }
        let find = |link: &Link, ask: &Ask<'_>| {
            let found = link.glyph.as_deref().and_then(|name| ways.get(name)).and_then(|ways| ask(ways, (link.shape, link.node)));
            // One that names nothing, or a glyph that is not there, stands.
            found.map_or(Went::Nowhere, |at| at.map_or(Went::Away, |(shape, node)| Went::To(shape, node)))
        };
        let from_document = |link: &Link| find(link, &|ways, node| ways.node_of_document(LayerSide::Foreground, node));
        let from_file = |link: &Link, unchanged: bool| find(link, &|ways, node| ways.node_of_file(LayerSide::Foreground, node, unchanged));

        let their_guides = theirs.map(|theirs| theirs.guides.as_slice()).unwrap_or_default();
        // A program that doesn't know links can add a guide of its own, which has none.
        let guides_unchanged = base.is_some_and(|base| linked(&base.guides) == linked(their_guides));
        let settled = settle_guides(&master.guides, their_guides, from_document, |link| from_file(link, guides_unchanged));
        for one in settled.iter().filter(|one| !one.gone.is_empty()) {
            master_links_gone(next, master, Holder::Guide(one.at), &one.gone, |_| NODE_GONE, &mut report);
        }

        // By the ids of the metrics: each font counts its own.
        let placed = |font: &Font, to: &Font, line: MetricLine| Some(MetricLine { metric: metric_place(font, to, line.metric)?, zone: line.zone });
        let their_lines = theirs.map(guide_data::line_links).unwrap_or_default();
        let lines_unchanged = source.base.zip(base).is_some_and(|(font, base)| {
            let before = guide_data::line_links(base);
            let is_same = |((line, link), (was, named)): (&(MetricLine, Link), &(MetricLine, Link))| {
                link == named && placed(source.file, font, *line) == Some(*was)
            };
            before.len() == their_lines.len() && their_lines.iter().zip(&before).all(is_same)
        });
        let mut settled_lines = None;
        if lines_of_file {
            let mut out: LineLinks = Vec::with_capacity(lines.len());
            let mut seen = HashSet::new();
            // By the line, in the file where the document doesn't have its metric.
            let mut gone: BTreeMap<MetricLine, Vec<Link>> = BTreeMap::new();
            let mut without_metric: BTreeMap<MetricLine, Vec<Link>> = BTreeMap::new();
            for (line, mut link) in lines {
                let Some(now) = placed(source.file, next, line) else {
                    without_metric.entry(line).or_default().push(link);
                    continue;
                };
                match from_file(&link, lines_unchanged) {
                    Went::Nowhere => {}
                    Went::To(shape, node) => (link.shape, link.node) = (shape, node),
                    Went::Away => {
                        gone.entry(now).or_default().push(link);
                        continue;
                    }
                }
                if seen.insert((now, link.clone())) {
                    out.push((now, link));
                }
            }
            for (line, links) in without_metric {
                master_links_gone(source.file, master, Holder::Line(line), &links, |_| "the metric is gone", &mut report);
            }
            for (line, links) in gone {
                master_links_gone(next, master, Holder::Line(line), &links, |_| NODE_GONE, &mut report);
            }
            settled_lines = Some(out);
        } else if !their_lines.is_empty() {
            let theirs: HashSet<(MetricLine, Link)> = their_lines.into_iter().collect();
            // What the links say after the edit that keep their nodes: one that loses its own is none of these.
            let mut says: HashSet<(MetricLine, Link)> = HashSet::new();
            let mut lost: LineLinks = Vec::new();
            for (line, link) in lines {
                let Some(now) = placed(old, next, line) else { continue };
                match from_document(&link) {
                    Went::Away => lost.push((line, link)),
                    Went::To(shape, node) => _ = says.insert((now, Link { shape, node, ..link })),
                    Went::Nowhere => _ = says.insert((now, link)),
                }
            }
            for (line, link) in lost {
                let Some((there, now)) = placed(old, source.file, line).zip(placed(old, next, line)) else { continue };
                if theirs.contains(&(there, link.clone()))
                    && let Went::To(shape, node) = from_file(&link, lines_unchanged)
                    && says.insert((now, Link { shape, node, ..link.clone() }))
                {
                    done.in_file.lines.insert((master.id.clone(), now, link), (shape, node));
                }
            }
        }
        if !settled.is_empty() || settled_lines.is_some() {
            edits.push((nth, settled, settled_lines));
        }
    }
    upkeep.add_for_masters(report);
    if edits.is_empty() {
        return;
    }
    let masters = Arc::make_mut(&mut next.masters);
    for (nth, guides, lines) in edits {
        let Some(master) = masters.get_mut(nth) else { continue };
        guides.into_iter().for_each(|one| one.write(&mut master.guides));
        if let Some(lines) = lines.filter(|lines| guide_data::line_links(master) != *lines) {
            // No longer than the list just read, so storing it cannot fail.
            let _ = guide_data::set_line_links(master, &lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guides that each have one link, to the nodes `nodes`.
    fn guides(nodes: impl Iterator<Item = usize>) -> Vec<Vec<Link>> {
        nodes.map(|node| vec![Link::global("A", 0, node)]).collect()
    }

    fn stand(now: &[Vec<Link>], theirs: &[Vec<Link>], fate: impl Fn(usize) -> Fate<Vec<Link>>) -> usize {
        let fates: Vec<Fate<Vec<Link>>> = (0..now.len()).map(fate).collect();
        stand_for_theirs(now, &fates, theirs, Vec::clone, |links| Some(links.clone())).into_iter().filter(|stands| *stands).count()
    }

    #[test]
    fn one_of_the_file_stands_for_one_of_the_document_and_quickly_in_long_lists() {
        const MANY: usize = 100_000;
        let start = std::time::Instant::now();
        let all = guides(0..MANY);
        assert_eq!(stand(&all, &all, |_| Fate::Loses), MANY);
        assert_eq!(stand(&all, &guides(MANY..2 * MANY), |_| Fate::Loses), 0);
        // All say the same, and half of them are found by following their nodes.
        let alike = guides(std::iter::repeat_n(3, MANY));
        let fate = |at: usize| if at % 2 == 0 { Fate::Follows(vec![Link::global("A", 0, 3)]) } else { Fate::Loses };
        assert_eq!(stand(&alike, &alike, fate), MANY / 2);
        assert_eq!(stand(&alike, &guides(std::iter::repeat_n(3, MANY / 2)), fate), 0);
        assert!(start.elapsed().as_secs() < 10, "the work grows with the lists, not with their square");
    }
}
