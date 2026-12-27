//! `kerning.newGroup` and `kerning.newGroups`: glyphs move to new groups, set after set, with the pairs of every master.
//! Every table is read once and written once, however many sets there are.

use glyphcraft_interp::kern_groups::GroupReading;
use glyphcraft_model::MAX_GLYPHS;
use glyphcraft_spacing::kerning::group_edits::{NewGroup, NewGroups, between_new};
use glyphcraft_spacing::kerning::{MAX_GROUP_NAME_LEN, check_group_name};
use serde_json::Map;

use super::super::autokern::group_name;
use super::*;

/// Room for `.2`, `.3`… after the name of a glyph.
const NUMBER: usize = 12;

/// Whose pairs a new group begins with.
#[derive(Clone, Copy)]
enum Begin<'a> {
    /// Those of the group that all its glyphs are in, else none.
    Shared,
    Nothing,
    Group(&'a str),
    /// The own pairs of one of its glyphs. With several sets the glyph can be in a group, and then it is that one's pairs.
    Glyph(&'a str),
}

/// One set of glyphs, as the parameters ask for it.
struct Wanted<'a> {
    glyphs: Vec<String>,
    name: Option<&'a str>,
    begin: Begin<'a>,
}

/// A group that was made.
struct Made {
    name: String,
    /// The name of its first glyph, which it gets when that is free after all sets.
    plain: Option<String>,
    glyphs: Vec<String>,
    pairs_of: Option<String>,
    emptied: Vec<String>,
    masters: Vec<Value>,
}

/// The pairs of one direction.
struct Place<'a> {
    direction: Direction,
    tables: Vec<NewGroups<'a>>,
    /// For each table its master, whether that shows these pairs, and how it reads the groups when it does so in its own way.
    masters: Vec<(&'a str, bool, Option<&'a GroupReading>)>,
    /// The groups the glyphs on the other side of the pair share in all masters.
    others: &'a HashMap<&'a str, &'a str>,
}

fn wanted<'a>(p: &Params<'a>, v: &Value, font: &Font) -> Result<Wanted<'a>> {
    let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if glyphs.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let plain = |name: &'a str| name.strip_prefix('@').unwrap_or(name);
    let name = p.opt_str("group")?.map(plain);
    if let Some(name) = name {
        check_group_name(name).map_err(|e| p.bad(format!("`group`: {e}")))?;
    }
    let pairs_of = p.opt_str("pairsOf")?.map(plain);
    let begin = match (p.opt_str("pairsOfGlyph")?, pairs_of) {
        (Some(_), Some(_)) => return Err(p.bad("give `pairsOf` or `pairsOfGlyph`, not both")),
        (Some(glyph), None) if !glyphs.iter().any(|g| g == glyph) => {
            return Err(p.bad(format!("`pairsOfGlyph`: `{glyph}` is not one of `glyphs`")));
        }
        (Some(glyph), None) => Begin::Glyph(glyph),
        (None, Some(group)) => Begin::Group(group),
        (None, None) if v.get("pairsOf").is_some() => Begin::Nothing,
        (None, None) => Begin::Shared,
    };
    Ok(Wanted { glyphs, name, begin })
}

pub(super) fn new_group(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.newGroup", v)?;
    let side = side(&p)?;
    change(s, &p, "New Kerning Group", |font| {
        let set = wanted(&p, v, font)?;
        let before = font.clone();
        let made = make(p.command(), font, side, &[set], false)?;
        let uses = rename_code::kerning_groups(p.command(), font, &before, side, None)?;
        let mut out = made.into_iter().next().map(told).unwrap_or_default();
        out.insert("side".into(), json!(side.name()));
        rename_code::tell(&mut out, &uses);
        Ok(Value::Object(out))
    })
}

pub(super) fn new_groups(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.newGroups", v)?;
    let side = side(&p)?;
    change(s, &p, "New Kerning Groups", |font| {
        let list = p.array("sets")?;
        if list.is_empty() {
            return Err(p.bad("`sets` is empty"));
        }
        if list.len() > MAX_GLYPHS {
            return Err(p.bad(format!("`sets` holds {} sets; at most {MAX_GLYPHS} are allowed", list.len())));
        }
        let mut sets = Vec::with_capacity(list.len());
        let mut named = 0usize;
        for (nth, item) in list.iter().enumerate() {
            let set = Params::new(p.command(), item).and_then(|one| wanted(&one, item, font)).map_err(|e| in_set(nth, e))?;
            named = named.saturating_add(set.glyphs.len());
            if named > MAX_REGROUPED_PAIRS {
                return Err(p.bad(format!("`sets` names more than {MAX_REGROUPED_PAIRS} glyphs")));
            }
            sets.push(set);
        }
        let before = font.clone();
        let made = make(p.command(), font, side, &sets, true)?;
        let uses = rename_code::kerning_groups(p.command(), font, &before, side, None)?;
        let groups: Vec<Value> = made.into_iter().map(|made| Value::Object(told(made))).collect();
        let mut out = Map::new();
        out.insert("side".into(), json!(side.name()));
        out.insert("groups".into(), json!(groups));
        rename_code::tell(&mut out, &uses);
        Ok(Value::Object(out))
    })
}

fn told(made: Made) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("group".into(), json!(made.name));
    out.insert("glyphs".into(), json!(made.glyphs));
    out.insert("pairsOf".into(), json!(made.pairs_of));
    out.insert("emptied".into(), json!(made.emptied));
    out.insert("masters".into(), Value::Array(made.masters));
    out
}

fn in_set(nth: usize, error: EngineError) -> EngineError {
    match error {
        EngineError::BadParams { command, message } => EngineError::BadParams { command, message: format!("`sets[{nth}]`: {message}") },
        other => other,
    }
}

/// Which groups of one side there are, among the glyphs and in the pairs.
struct Names {
    sizes: HashMap<String, usize>,
    /// The first number not tried yet for a name, while no group went.
    next: HashMap<String, usize>,
}

impl Names {
    fn used(&self, places: &[Place<'_>], name: &str) -> bool {
        self.sizes.contains_key(name) || places.iter().flat_map(|p| &p.tables).any(|table| table.names(name))
    }

    /// A name for a group that begins with `glyph`: the glyph's, or the first of `.2`, `.3`… that is free.
    fn free(&mut self, places: &[Place<'_>], glyph: &str) -> String {
        let plain = group_name(glyph);
        if !self.used(places, &plain) {
            return plain;
        }
        let stem: String = plain.chars().take(MAX_GROUP_NAME_LEN.saturating_sub(NUMBER)).collect();
        let mut number = self.next.get(&stem).copied().unwrap_or(2);
        // There are only so many groups, so this ends.
        let name = loop {
            let name = format!("{stem}.{number}");
            number = number.saturating_add(1);
            if !self.used(places, &name) {
                break name;
            }
        };
        self.next.insert(stem, number);
        name
    }
}

/// Makes a group of each set in turn. `many` is for `kerning.newGroups`.
fn make(command: &'static str, font: &mut Font, side: GroupSide, sets: &[Wanted<'_>], many: bool) -> Result<Vec<Made>> {
    let before = font.clone();
    let glyphs: Vec<&str> = before.glyphs.iter().map(|g| g.name.as_str()).collect();
    let order: HashMap<&str, usize> = glyphs.iter().enumerate().map(|(i, name)| (*name, i)).collect();
    let faces = |direction: Direction| {
        let position = [Position::First, Position::Second].into_iter().find(|p| facing(direction, *p) == side)?;
        Some((direction, position))
    };
    let facing_side: Vec<(Direction, Position)> = Direction::ALL.into_iter().filter_map(faces).collect();
    let tables = |direction: Direction| direction.table(&before.kerning).0.iter();

    let mut own: HashMap<&str, (Option<KernGroups>, Option<GroupReading>)> = HashMap::new();
    for entry in facing_side.iter().flat_map(|(direction, _)| tables(*direction)) {
        crate::work::check()?;
        let read = || (own_kern_groups(&before, &entry.master), GroupReading::of(&before, &entry.master));
        own.entry(&entry.master).or_insert_with(read);
    }
    // Vertical pairs have the groups of the glyphs in every master.
    let own_of = |direction: Direction, master: &str| own.get(master).filter(|_| direction != Direction::Vertical);
    let groups: Vec<(SideGroups<'_>, Vec<SideGroups<'_>>)> = facing_side
        .iter()
        .map(|(direction, _)| {
            let of = |entry: &MasterKerning| side_groups(&before, own_of(*direction, &entry.master).and_then(|(own, _)| own.as_ref()), *direction);
            (side_groups(&before, None, *direction), tables(*direction).map(of).collect())
        })
        .collect();
    let mut places: Vec<Place<'_>> = Vec::with_capacity(facing_side.len());
    for ((direction, position), (shared, groups)) in facing_side.iter().copied().zip(&groups) {
        let mut place = Place {
            direction,
            tables: Vec::new(),
            masters: Vec::new(),
            others: if position == Position::First { &shared.second } else { &shared.first },
        };
        for (entry, groups) in tables(direction).zip(groups) {
            crate::work::check()?;
            let reading = own_of(direction, &entry.master).and_then(|(_, reading)| reading.as_ref());
            let shown = metrics_source(&before, &entry.master).is_some_and(|m| m.id == entry.master);
            let start = Regrouping { direction, position, before: groups, after: groups, glyphs: &glyphs };
            place.tables.push(NewGroups::read(entry, start, reading.is_some()));
            place.masters.push((entry.master.as_str(), shown, reading));
        }
        places.push(place);
    }

    let mut now: HashMap<&str, String> = HashMap::new();
    let mut names = Names { sizes: HashMap::new(), next: HashMap::new() };
    for glyph in before.glyphs.iter() {
        if let Some(group) = side.of(&glyph.kern_groups) {
            now.insert(&glyph.name, group.to_string());
            *names.sizes.entry(group.to_string()).or_default() += 1;
        }
    }
    let mut out: Vec<Made> = Vec::with_capacity(sets.len());
    for (nth, set) in sets.iter().enumerate() {
        crate::work::check()?;
        let refused = |message: String| if many { in_set(nth, bad(command, message)) } else { bad(command, message) };
        let made = next_group(&mut places, &mut names, &mut now, &order, side, set, many, &refused)?;
        out.push(made);
    }

    let better = if many { plain_names(&mut out, &mut names, &places, &now, side) } else { HashMap::new() };
    for glyph in sets.iter().flat_map(|set| &set.glyphs).map(String::as_str).collect::<HashSet<_>>() {
        let Some(group) = now.get(glyph) else { continue };
        let mut g = font.glyph_mut(glyph)?;
        *group_slot(&mut g.kern_groups, side) = Some(better.get(group).unwrap_or(group).clone());
    }
    let mut kerning = Kerning::clone(&before.kerning);
    let mut changes = false;
    for place in &places {
        let table = place.direction.table_mut(&mut kerning);
        for (entry, new) in table.0.iter_mut().zip(&place.tables) {
            crate::work::check()?;
            let edited = new.finish(&better);
            changes |= *entry != edited;
            *entry = edited;
        }
        let tables = table.0.len();
        table.0.retain(|m| !m.firsts.is_empty());
        changes |= table.0.len() != tables;
    }
    // Kerning that stays the same is not stored again.
    if changes {
        font.kerning = Arc::new(kerning);
    }
    Ok(out)
}

/// Makes the group of one set in every table. `now` has the group of each glyph, `order` its place in the font.
#[allow(clippy::too_many_arguments)]
fn next_group<'s>(
    places: &mut [Place<'_>],
    names: &mut Names,
    now: &mut HashMap<&'s str, String>,
    order: &HashMap<&str, usize>,
    side: GroupSide,
    set: &'s Wanted<'_>,
    many: bool,
    refused: &dyn Fn(String) -> EngineError,
) -> Result<Made> {
    let Some(first) = set.glyphs.first() else { return Err(refused("`glyphs` is empty".into())) };
    let name = match set.name {
        Some(name) if names.used(places, name) => {
            return Err(refused(format!("`group`: the {} group `{name}` exists already", side.name())));
        }
        Some(name) => name.to_string(),
        None => {
            let name = names.free(places, first);
            check_group_name(&name).map_err(|_| refused(format!("no usable group name could be made from `{first}`; give `group`")))?;
            name
        }
    };
    let of = |glyph: &str| now.get(glyph).map(String::as_str);
    let pairs_of: Option<String> = match set.begin {
        Begin::Shared => of(first).filter(|group| set.glyphs.iter().all(|g| of(g) == Some(*group))),
        Begin::Nothing => None,
        Begin::Group(group) if !names.used(places, group) => {
            return Err(refused(format!("`pairsOf`: no glyph and no pair uses the {} group `{group}`", side.name())));
        }
        Begin::Group(group) => Some(group),
        Begin::Glyph(glyph) => match of(glyph) {
            Some(group) if !many => {
                return Err(refused(format!("`pairsOfGlyph`: `{glyph}` is in the {} group `{group}`; give that as `pairsOf`", side.name())));
            }
            group => group,
        },
    }
    .map(str::to_string);
    let source = match (&pairs_of, set.begin) {
        (Some(group), _) => Some(Side::Group(group.clone())),
        (None, Begin::Glyph(glyph)) => Some(Side::Glyph(glyph.to_string())),
        (None, _) => None,
    };
    let stays = |glyph: &str| match &source {
        Some(Side::Group(group)) => of(glyph) == Some(group.as_str()),
        Some(Side::Glyph(head)) => glyph == head,
        None => false,
    };
    let stay: HashSet<&str> = set.glyphs.iter().map(String::as_str).filter(|glyph| stays(glyph)).collect();

    let mut moved: Vec<&'s str> = set.glyphs.iter().map(String::as_str).collect();
    moved.sort_by_key(|glyph| order.get(glyph).copied().unwrap_or(usize::MAX));
    let mut left: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for glyph in &moved {
        let Some(was) = now.insert(*glyph, name.clone()) else { continue };
        if let Some(size) = names.sizes.get_mut(&was) {
            *size = size.saturating_sub(1);
        }
        if seen.insert(was.clone()) {
            left.push(was);
        }
    }
    names.sizes.insert(name.clone(), moved.len());
    left.retain(|group| names.sizes.get(group) == Some(&0));
    for group in &left {
        names.sizes.remove(group);
    }
    if !left.is_empty() {
        names.next.clear();
    }

    let mut masters: Vec<Value> = Vec::new();
    for place in places {
        let mut made: Vec<Option<group_edits::Made>> = Vec::with_capacity(place.tables.len());
        for (table, (_, _, reading)) in place.tables.iter_mut().zip(&place.masters) {
            // A table that lost its last pair has none for a group to take on.
            if table.is_empty() {
                made.push(None);
                continue;
            }
            let read = |glyph: &str| reading.map_or(Some(name.as_str()), |r| r.group(glyph, side == GroupSide::Right, Some(name.as_str())));
            let glyphs: Vec<(&str, Option<&str>)> = moved.iter().map(|glyph| (*glyph, read(glyph))).collect();
            let new = NewGroup { to: &name, of: source.as_ref(), stay: &stay, glyphs: &glyphs };
            made.push(Some(table.enter(&new).map_err(|why| refused(why.to_string()))?));
        }
        let between = between_new(&mut place.tables, place.others, &name, &moved).map_err(|why| refused(why.to_string()))?;
        for ((made, between), (master, shown, _)) in made.into_iter().zip(between).zip(&place.masters) {
            if let Some(made) = made.filter(|_| *shown) {
                let exceptions = made.exceptions + between;
                masters.push(json!({"master": master, "direction": place.direction.name(), "pairs": made.pairs, "exceptions": exceptions}));
            }
        }
    }
    let plain = set.name.is_none().then(|| group_name(first)).filter(|plain| *plain != name);
    Ok(Made { name, plain, glyphs: set.glyphs.clone(), pairs_of, emptied: left, masters })
}

/// Gives groups with a number the name of their first glyph where the group that had it lost its glyphs to a later set,
/// in `made` and `names`; returns the new names by the old ones.
fn plain_names(made: &mut [Made], names: &mut Names, places: &[Place<'_>], now: &HashMap<&str, String>, side: GroupSide) -> HashMap<String, String> {
    // A name can have been given again after its group went; the last one counts.
    let last: HashMap<String, usize> = made.iter().enumerate().map(|(i, made)| (made.name.clone(), i)).collect();
    let mut better: HashMap<String, String> = HashMap::new();
    for (i, group) in made.iter_mut().enumerate() {
        if let Some(name) = group.pairs_of.as_ref().and_then(|name| better.get(name)) {
            group.pairs_of = Some(name.clone());
        }
        let Some(plain) = group.plain.take().filter(|plain| check_group_name(plain).is_ok()) else { continue };
        let there = last.get(&group.name) == Some(&i) && names.sizes.contains_key(&group.name);
        // A UFO master reads a glyph that has the group of its file again as its file has it.
        let read_so = |glyph: &str| {
            let mut readings = places.iter().flat_map(|p| &p.masters).filter_map(|(_, _, reading)| *reading);
            readings.all(|r| r.group(glyph, side == GroupSide::Right, Some(plain.as_str())) == Some(plain.as_str()))
        };
        let in_it = group.glyphs.iter().filter(|glyph| now.get(glyph.as_str()) == Some(&group.name));
        if !there || names.used(places, &plain) || !in_it.map(String::as_str).all(read_so) {
            continue;
        }
        if let Some(size) = names.sizes.remove(&group.name) {
            names.sizes.insert(plain.clone(), size);
        }
        better.insert(std::mem::replace(&mut group.name, plain.clone()), plain);
    }
    better
}
