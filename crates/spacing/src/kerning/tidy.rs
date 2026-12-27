//! Clean Up, over several tables of a font at once: pairs that name nothing, pairs whose groups give the same value, and very
//! small values. Only the last changes what applies between two glyphs.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::Font;

use super::maintain::{Entry, master_entries, obsolete, used_groups, write_back, remove_obsolete_contexts};
use super::{Direction, KernIndex, MaintainError, Obsolete, Pair, Position, Side, Step, Table, check_editable, facing};

/// Most combinations of two glyphs looked at in one call.
const MOST_COMPARED: usize = 5_000_000;
/// Two values nearer than this are the same.
const SAME: f64 = 1e-6;

/// What goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tidy {
    /// Pairs that name a glyph the font lacks or a group without glyphs.
    pub missing: bool,
    /// Pairs without which the same value applies to each of their glyphs. Pairs of letters that share a value first become
    /// a pair of their groups, where that changes nothing.
    pub covered: bool,
    /// Pairs no larger than this, where nothing larger applies in their place.
    pub up_to: Option<f64>,
}

/// Why a pair goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    Obsolete(Obsolete),
    /// The pair that applies in its place, to the first of its glyphs.
    Covered(Side, Side),
    Small,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tidied {
    pub direction: Direction,
    pub master: String,
    pub gone: Vec<(Pair, Why)>,
    /// The pairs of groups that came in place of pairs of their glyphs.
    pub made: Vec<Pair>,
    /// Pairs that stay because too many glyphs would have to be compared.
    pub unread: usize,
}

type Key = (Side, Side);

fn key(entry: &Entry) -> Key {
    (entry.first.clone(), entry.second.clone())
}

/// The steps of the lookup that find a pair with these sides, and those after it.
fn steps(first: &Side, second: &Side) -> (Step, &'static [Step]) {
    match (first.is_group(), second.is_group()) {
        (false, false) => (Step::GlyphGlyph, &[Step::GlyphGroup, Step::GroupGlyph, Step::GroupGroup]),
        (false, true) => (Step::GlyphGroup, &[Step::GroupGlyph, Step::GroupGroup]),
        (true, false) => (Step::GroupGlyph, &[Step::GroupGroup]),
        (true, true) => (Step::GroupGroup, &[]),
    }
}

/// The steps before the one of these sides.
fn before(first: &Side, second: &Side) -> &'static [Step] {
    match steps(first, second).0 {
        Step::GlyphGlyph => &[],
        Step::GlyphGroup => &[Step::GlyphGlyph],
        Step::GroupGlyph => &[Step::GlyphGlyph, Step::GlyphGroup],
        Step::GroupGroup => &[Step::GlyphGlyph, Step::GlyphGroup, Step::GroupGlyph],
    }
}

/// One table being read, and how much more may be compared.
struct Reading<'a> {
    index: &'a KernIndex,
    table: Table<'a>,
    direction: Direction,
    left: &'a mut usize,
}

/// Too much to compare.
struct TooMuch;

impl Reading<'_> {
    fn glyphs(&self, side: &Side, position: Position) -> Vec<usize> {
        match side {
            Side::Glyph(name) => self.index.glyph_id(name).into_iter().collect(),
            Side::Group(group) => {
                let members = self.index.members(facing(self.direction, position), group);
                members.filter_map(|name| self.index.glyph_id(name)).collect()
            }
        }
    }

    /// Whether `test` holds for each two glyphs of the sides. False for sides without glyphs.
    fn each(&mut self, first: &Side, second: &Side, mut test: impl FnMut(&Table<'_>, usize, usize) -> bool) -> Result<bool, TooMuch> {
        let (firsts, seconds) = (self.glyphs(first, Position::First), self.glyphs(second, Position::Second));
        for one in &firsts {
            for other in &seconds {
                *self.left = self.left.checked_sub(1).ok_or(TooMuch)?;
                if !test(&self.table, *one, *other) {
                    return Ok(false);
                }
            }
        }
        Ok(!firsts.is_empty() && !seconds.is_empty())
    }

    /// Why `entry` goes, if it does.
    fn judge(&mut self, entry: &Entry, wanted: &Tidy) -> Result<Option<Why>, TooMuch> {
        let (_, after) = steps(&entry.first, &entry.second);
        if wanted.covered && !after.is_empty() {
            let mut by = None;
            let same = self.each(&entry.first, &entry.second, |table, one, other| {
                let Some(next) = after.iter().find_map(|step| table.at_step(one, other, *step)) else { return false };
                by.get_or_insert_with(|| (Side::from_stored(next.first), Side::from_stored(next.second)));
                (next.value - entry.value).abs() < SAME
            })?;
            if let Some((first, second)) = by.filter(|_| same) {
                return Ok(Some(Why::Covered(first, second)));
            }
        }
        if let Some(limit) = wanted.up_to.filter(|limit| entry.value.abs() <= *limit) {
            let small = self.each(&entry.first, &entry.second, |table, one, other| {
                after.iter().find_map(|step| table.at_step(one, other, *step)).is_none_or(|next| next.value.abs() <= limit)
            })?;
            return Ok(small.then_some(Why::Small));
        }
        Ok(None)
    }

    /// The value a pair of the groups `key` gets: the one most of the pairs share that it stands for. `None` where two of
    /// their glyphs have no value yet, or no two pairs share one.
    fn shared(&mut self, key: &Key) -> Result<Option<f64>, TooMuch> {
        let earlier = before(&key.0, &key.1);
        let whole = matches!(steps(&key.0, &key.1).0, Step::GroupGroup);
        let mut stored: HashMap<(String, String), f64> = HashMap::new();
        let all = self.each(&key.0, &key.1, |table, one, other| {
            let found: Vec<_> = earlier.iter().filter_map(|step| table.at_step(one, other, *step)).collect();
            for (at, pair) in found.iter().enumerate() {
                // A pair of one glyph with a group reaches beyond a pair that names a glyph there.
                let within = whole || pair.step == Step::GlyphGlyph;
                if within && found.iter().skip(at + 1).all(|next| (next.value - pair.value).abs() < SAME) {
                    stored.insert((pair.first.to_owned(), pair.second.to_owned()), pair.value);
                }
            }
            !found.is_empty()
        })?;
        let mut counts: HashMap<u64, usize> = HashMap::new();
        for value in stored.values() {
            *counts.entry(value.to_bits()).or_default() += 1;
        }
        // Of two as frequent ones the larger, so that the answer is the same each time.
        let most = counts.into_iter().map(|(bits, count)| (count, f64::from_bits(bits)));
        let most =
            most.max_by(|one, other| one.0.cmp(&other.0).then_with(|| one.1.abs().total_cmp(&other.1.abs())).then_with(|| one.1.total_cmp(&other.1)));
        Ok(most.filter(|(count, _)| all && *count > 1).map(|(_, value)| value))
    }
}

/// One table with what becomes of it.
struct Job {
    list: Vec<Entry>,
    done: Tidied,
}

/// The pairs of groups that can stand for pairs of their glyphs without a change for any glyph.
fn lifted(reading: &mut Reading<'_>, list: &[Entry]) -> Vec<Entry> {
    let mut known: HashSet<Key> = list.iter().map(key).collect();
    let mut made: Vec<Entry> = Vec::new();
    let mut added: HashSet<Key> = HashSet::new();
    for entry in list.iter().filter(|entry| entry.alive) {
        let group = |side: &Side, position: Position| match side {
            Side::Glyph(name) => reading.index.group(name, facing(reading.direction, position)).map(|group| Side::Group(group.to_owned())),
            Side::Group(_) => None,
        };
        let (first, second) = (group(&entry.first, Position::First), group(&entry.second, Position::Second));
        let ways =
            [first.clone().zip(second.clone()), first.map(|first| (first, entry.second.clone())), second.map(|second| (entry.first.clone(), second))];
        for way in ways.into_iter().flatten() {
            if added.contains(&way) {
                break;
            }
            if !known.insert(way.clone()) {
                continue;
            }
            if let Ok(Some(value)) = reading.shared(&way) {
                added.insert(way.clone());
                let (first, second) = way;
                made.push(Entry {
                    first_stored: first.stored(reading.direction, Position::First),
                    second_stored: second.stored(reading.direction, Position::Second),
                    value,
                    first,
                    second,
                    alive: true,
                });
                break;
            }
        }
    }
    made
}

/// Judges the pairs of `job` with `made` added, as `index` has them.
fn judged(job: &mut Job, index: &KernIndex, wanted: &Tidy, left: &mut usize) {
    let direction = job.done.direction;
    let Ok(table) = index.table(direction, &job.done.master) else { return };
    let mut reading = Reading { index, table, direction, left };
    // A later pair with the same sides never applies, and would once the first is gone.
    let mut fates: HashMap<Key, Option<Why>> = HashMap::new();
    for entry in job.list.iter_mut().filter(|entry| entry.alive) {
        let fate = match fates.get(&key(entry)) {
            Some(fate) => fate.clone(),
            None => {
                let fate = reading.judge(entry, wanted).unwrap_or_else(|TooMuch| {
                    job.done.unread += 1;
                    None
                });
                fates.insert(key(entry), fate.clone());
                fate
            }
        };
        if let Some(why) = fate {
            entry.alive = false;
            job.done.gone.push((entry.pair(), why));
        }
    }
}

/// Clean Up over the tables of `masters` in `directions`. A master that shows the kerning of another is refused.
pub fn tidy(font: &mut Font, masters: &[String], directions: &[Direction], wanted: &Tidy) -> Result<Vec<Tidied>, MaintainError> {
    let mut jobs = Vec::new();
    let used = used_groups(font);
    for master in masters {
        check_editable(font, master)?;
        for direction in directions {
            let mut list = master_entries(font, *direction, master);
            let mut done = Tidied { direction: *direction, master: master.clone(), gone: Vec::new(), made: Vec::new(), unread: 0 };
            for entry in &mut list {
                // They can't be compared, so the other two leave them alone.
                let Some(reason) = obsolete(font, &used, *direction, entry).filter(|_| wanted.missing) else { continue };
                entry.alive = false;
                done.gone.push((entry.pair(), Why::Obsolete(reason)));
            }
            if !list.is_empty() {
                jobs.push(Job { list, done });
            }
        }
    }
    drop(used);
    let mut left = MOST_COMPARED;
    let mut index = KernIndex::new(font);
    if wanted.covered {
        for job in &mut jobs {
            let direction = job.done.direction;
            let Ok(table) = index.table(direction, &job.done.master) else { continue };
            let made = lifted(&mut Reading { index: &index, table, direction, left: &mut left }, &job.list);
            job.done.made = made.iter().map(Entry::pair).collect();
            job.list.extend(made);
        }
        if jobs.iter().any(|job| !job.done.made.is_empty()) {
            let mut with = font.clone();
            for job in jobs.iter().filter(|job| !job.done.made.is_empty()) {
                write_back(&mut with, job.done.direction, &job.done.master, &job.list);
            }
            index = KernIndex::new(&with);
        }
    }
    for job in &mut jobs {
        judged(job, &index, wanted, &mut left);
        // A new one can be small itself: then it neither came nor went.
        let made: HashSet<Key> = job.done.made.iter().map(|pair| (pair.first.clone(), pair.second.clone())).collect();
        let is_made = |pair: &Pair| made.contains(&(pair.first.clone(), pair.second.clone()));
        let lost: HashSet<Key> =
            job.done.gone.iter().filter(|(pair, _)| is_made(pair)).map(|(pair, _)| (pair.first.clone(), pair.second.clone())).collect();
        job.done.gone.retain(|(pair, _)| !is_made(pair));
        for (_, why) in &mut job.done.gone {
            if matches!(why, Why::Covered(first, second) if lost.contains(&(first.clone(), second.clone()))) {
                *why = Why::Small;
            }
        }
        job.done.made.retain(|pair| !lost.contains(&(pair.first.clone(), pair.second.clone())));
        if !job.done.gone.is_empty() || !job.done.made.is_empty() {
            write_back(font, job.done.direction, &job.done.master, &job.list);
        }
    }
    let mut done: Vec<Tidied> = jobs.into_iter().map(|job| job.done).collect();
    if wanted.missing && directions.contains(&Direction::Ltr) {
        for master in masters {
            let gone: Vec<_> = remove_obsolete_contexts(font, master).into_iter().map(|r| (r.pair, Why::Obsolete(r.reason))).collect();
            if gone.is_empty() {
                continue;
            }
            match done.iter_mut().find(|table| table.direction == Direction::Ltr && &table.master == master) {
                Some(table) => table.gone.extend(gone),
                None => done.push(Tidied { direction: Direction::Ltr, master: master.clone(), gone, made: Vec::new(), unread: 0 }),
            }
        }
    }
    Ok(done)
}
