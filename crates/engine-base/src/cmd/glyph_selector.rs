//! The one reader of glyph lists (`cli.global.glyphSelector`): the `glyphs` and `excludeGlyphs`
//! of every whole-font command, on a compiled font and on a source.
//!
//! A list is a string or a list of strings. A string that is a glyph name as it stands is that
//! glyph; any other is split at commas and white space into items, each read in this order:
//!
//! - `*`: every glyph;
//! - `re:PATTERN`: the glyphs whose whole name matches (a comma or a space in a pattern is
//!   written `\x2c` or `\x20`, since the list is split there);
//! - a glyph name, whatever characters it holds;
//! - `U+XXXX-YYYY`: the glyphs of these code points;
//! - `/N-M`, `/N-/M`, `/N../M`, `cidN-cidM`: the glyphs of these CIDs;
//! - one glyph: `U+XXXX`, a CID (`/N`, `cidN`) or a glyph index (`N`, `gidN`). A font that is
//!   not CID-keyed is searched for the CID's usual glyph name (`cid00012`; `.notdef` for 0);
//! - `A..B`: the glyphs from A to B by index, each end written as one glyph; `N-M` with two
//!   indices, and with [`Rules::name_ranges`] `A-B` with any two glyphs.
//!
//! A range may be given from either end. An item that names one glyph, or the end of a range,
//! the font lacks is unknown: [`Unknown`] says whether that is an error. A pattern or a range
//! of code points or CIDs takes what is there, which may be nothing. A pattern that does not
//! compile, a code point that is not one and a list over the limits are always errors.
//!
//! Ranges are merged before their glyphs are looked up, so a list that repeats them costs no
//! more than its own length and the size of the font.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_model::Font;
use glyphcraft_tables::{SfntFont, WriteOptions};
use skrifa::MetadataProvider as _;

use crate::params::Params;
use crate::{EngineError, Result};

/// Most items one glyph list holds.
pub const MAX_ITEMS: usize = 1_000_000;
/// Longest item, in bytes.
pub const MAX_ITEM_BYTES: usize = 1024;
/// Most `re:` items one glyph list holds: each one is matched against every glyph name.
pub const MAX_PATTERNS: usize = 64;
/// Most memory one compiled `re:` pattern may take.
const PATTERN_SIZE_LIMIT: usize = 1 << 20;
/// Most places an item is split at to find the two ends of a range.
const MAX_SPLITS: usize = 16;
/// Most cmap entries read.
const MAX_CMAP_ENTRIES: usize = 0x11_0000;
/// Most unknown items [`unknown_warnings`] lists one by one.
const MAX_UNKNOWN_WARNINGS: usize = 20;

pub type Said<T> = std::result::Result<T, String>;

/// What an item that names no glyph of the font does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// The list is refused.
    Refuse,
    /// The item is left out and returned in [`Picked::unknown`].
    Warn,
}

/// How a command reads its glyph lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub unknown: Unknown,
    /// `A-B` is a range for any two glyphs, not only for two indices.
    pub name_ranges: bool,
    /// `/N` is glyph index N when the font has no such CID.
    pub cid_or_index: bool,
}

impl Rules {
    pub const REFUSE: Rules = Rules { unknown: Unknown::Refuse, name_ranges: false, cid_or_index: false };
    pub const WARN: Rules = Rules { unknown: Unknown::Warn, name_ranges: false, cid_or_index: false };

    pub const fn with_name_ranges(self) -> Rules {
        Rules { name_ranges: true, ..self }
    }
}

/// The glyphs a list picks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    /// Glyph indices.
    pub glyphs: BTreeSet<usize>,
    /// The items that name no glyph of the font, in the order given.
    pub unknown: Vec<String>,
}

/// The glyphs of a font as a list names them.
#[derive(Clone, Debug, Default)]
pub struct Roster {
    names: Vec<String>,
    by_name: HashMap<String, u32>,
    codes: BTreeMap<u32, u32>,
    /// The glyph of each CID; `None` when the font is not CID-keyed.
    cids: Option<BTreeMap<u32, u32>>,
}

/// Why an item picks nothing.
enum Miss {
    Unknown(String),
    Malformed(String),
}

/// The ranges the items of one list came to, both ends included.
#[derive(Default)]
struct Ranges {
    glyphs: Vec<(u32, u32)>,
    codes: Vec<(u32, u32)>,
    cids: Vec<(u32, u32)>,
    patterns: usize,
}

impl Roster {
    /// Glyphs known by name and index only. Of glyphs that share a name, it stands for the first.
    pub fn named(names: Vec<String>) -> Roster {
        let mut by_name = HashMap::with_capacity(names.len());
        for (gid, name) in (0u32..).zip(&names) {
            by_name.entry(name.clone()).or_insert(gid);
        }
        Roster { names, by_name, codes: BTreeMap::new(), cids: None }
    }

    /// The glyphs of a source or an opened font, without CIDs.
    pub fn of_font(font: &Font) -> Roster {
        let mut roster = Roster::named(font.glyphs.iter().map(|g| g.name.clone()).collect());
        for (gid, g) in (0u32..).zip(font.glyphs.iter()) {
            for &u in &g.unicodes {
                roster.codes.entry(u).or_insert(gid);
            }
        }
        roster
    }

    /// The roster with the CIDs of a CID-keyed font: `(CID, glyph index)`.
    pub fn with_cids(mut self, cids: impl IntoIterator<Item = (u32, u32)>) -> Roster {
        let mut map = BTreeMap::new();
        for (cid, gid) in cids {
            map.entry(cid).or_insert(gid);
        }
        self.cids = Some(map);
        self
    }

    /// [`Roster::of_font`], with the CIDs of a CID-keyed source when `lists` name any.
    pub fn of_source(font: &Font, lists: &[&str]) -> Said<Roster> {
        let roster = Roster::of_font(font);
        if !wants_cids(lists) {
            return Ok(roster);
        }
        let cid = glyphcraft_model::cid::CidFont::read(font).map_err(|e| format!("the font's CID-keyed data cannot be read: {e}"))?;
        let Some(cid) = cid else { return Ok(roster) };
        let cids: Vec<(u32, u32)> = cid.cids.iter().filter_map(|(name, c)| Some((*c, *roster.by_name.get(name.as_str())?))).collect();
        Ok(roster.with_cids(cids))
    }

    /// The glyphs of a compiled font under `names`, by glyph id. Its cmap and its CIDs are read
    /// when `lists` name code points or CIDs.
    pub fn of_sfnt(names: Vec<String>, font: &SfntFont, lists: &[&str]) -> Result<Roster> {
        let mut roster = Roster::named(names);
        if wants_codes(lists) {
            let bytes = glyphcraft_tables::write(font, &WriteOptions::default())?;
            let font_ref = skrifa::FontRef::new(&bytes).map_err(|e| EngineError::Input(format!("the font cannot be read: {e}")))?;
            let charmap = font_ref.charmap();
            let count = roster.names.len();
            for (code, gid) in charmap.mappings().take(MAX_CMAP_ENTRIES) {
                let gid = gid.to_u32();
                if gid == 0 || gid as usize >= count {
                    continue;
                }
                roster.codes.entry(code).or_insert(gid);
                // A symbol font's codes are also asked for without their 0xF000.
                if charmap.is_symbol() && (0xF000..=0xF0FF).contains(&code) {
                    roster.codes.entry(code - 0xF000).or_insert(gid);
                }
            }
            // The character map reads formats 4, 12 and 13; a Unicode subtable may have another.
            if let Ok(lists) = glyphcraft_tables::reorder::glyph_code_points(font) {
                for (gid, list) in (0u32..).zip(lists).take(count) {
                    for code in list {
                        roster.codes.entry(code).or_insert(gid);
                    }
                }
            }
        }
        if wants_cids(lists)
            && let Some(cids) = glyphcraft_tables::convert::glyph_cids(font)?
        {
            return Ok(roster.with_cids((0u32..).zip(cids).map(|(gid, cid)| (u32::from(cid), gid))));
        }
        Ok(roster)
    }

    /// The roster with a second name for each glyph, used where no glyph has it as its first.
    pub fn with_other_names(mut self, names: &[String]) -> Roster {
        for (gid, name) in (0u32..).zip(names).take(self.names.len()) {
            self.by_name.entry(name.clone()).or_insert(gid);
        }
        self
    }

    /// The names of `glyphs`, in glyph order.
    pub fn names_of(&self, glyphs: &BTreeSet<usize>) -> Vec<String> {
        glyphs.iter().filter_map(|g| self.names.get(*g).cloned()).collect()
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The glyphs `lists` pick.
    pub fn pick(&self, lists: &[&str], rules: Rules) -> Said<Picked> {
        let mut ranges = Ranges::default();
        let mut unknown = Vec::new();
        let mut seen = 0usize;
        for list in lists {
            // A glyph name of a source may hold a comma or a space.
            if let Some(&gid) = self.by_name.get(list.trim()) {
                seen += 1;
                if seen > MAX_ITEMS {
                    return Err(format!("the list holds more than {MAX_ITEMS} items"));
                }
                ranges.glyphs.push((gid, gid));
                continue;
            }
            for item in items(list) {
                seen += 1;
                if seen > MAX_ITEMS {
                    return Err(format!("the list holds more than {MAX_ITEMS} items"));
                }
                match self.item(item, rules, &mut ranges) {
                    Ok(()) => {}
                    Err(Miss::Unknown(_)) if rules.unknown == Unknown::Warn => unknown.push(item.to_string()),
                    Err(Miss::Unknown(why) | Miss::Malformed(why)) => return Err(why),
                }
            }
        }
        for (first, last) in merged(ranges.codes) {
            ranges.glyphs.extend(self.codes.range(first..=last).map(|(_, &g)| (g, g)));
        }
        if let Some(cids) = &self.cids {
            for (first, last) in merged(ranges.cids) {
                ranges.glyphs.extend(cids.range(first..=last).map(|(_, &g)| (g, g)));
            }
        }
        let glyphs = merged(ranges.glyphs).into_iter().flat_map(|(first, last)| first..=last).map(|g| g as usize).collect();
        Ok(Picked { glyphs, unknown })
    }

    fn item(&self, item: &str, rules: Rules, ranges: &mut Ranges) -> std::result::Result<(), Miss> {
        if item == "*" {
            if let Some(last) = u32::try_from(self.names.len()).ok().and_then(|n| n.checked_sub(1)) {
                ranges.glyphs.push((0, last));
            }
            return Ok(());
        }
        if item.len() > MAX_ITEM_BYTES {
            let start: String = item.chars().take(32).collect();
            return Err(Miss::Malformed(format!("the item `{start}…` is longer than {MAX_ITEM_BYTES} bytes")));
        }
        if let Some(pattern) = item.strip_prefix("re:") {
            ranges.patterns += 1;
            if ranges.patterns > MAX_PATTERNS {
                return Err(Miss::Malformed(format!("the list holds more than {MAX_PATTERNS} re: items")));
            }
            let re = name_pattern(pattern).map_err(Miss::Malformed)?;
            ranges.glyphs.extend((0u32..).zip(&self.names).filter(|(_, name)| re.is_match(name)).map(|(g, _)| (g, g)));
            return Ok(());
        }
        if let Some(&gid) = self.by_name.get(item) {
            ranges.glyphs.push((gid, gid));
            return Ok(());
        }
        if let Some((first, last)) = after_u(item).and_then(|t| t.split_once('-')) {
            let ends = code_point(first).zip(code_point(after_u(last).unwrap_or(last)));
            let (first, last) = ends.ok_or_else(|| Miss::Malformed(format!("`{item}` is not a range of code points")))?;
            ranges.codes.push((first.min(last), first.max(last)));
            return Ok(());
        }
        if self.cids.is_some()
            && let Some(range) = cid_range(item)
        {
            ranges.cids.push(range);
            return Ok(());
        }
        if let Some(gid) = self.one(item, rules) {
            ranges.glyphs.push((gid, gid));
            return Ok(());
        }
        if let Some((first, last)) = self.range(item, rules) {
            ranges.glyphs.push((first.min(last), first.max(last)));
            return Ok(());
        }
        Err(self.miss(item))
    }

    /// The glyph an item or an end of a range stands for.
    fn one(&self, text: &str, rules: Rules) -> Option<u32> {
        if let Some(&gid) = self.by_name.get(text) {
            return Some(gid);
        }
        if let Some(hex) = after_u(text) {
            return self.codes.get(&code_point(hex)?).copied();
        }
        if let Some(digits) = cid_digits(text) {
            let cid: u32 = digits.parse().ok()?;
            let name = if cid == 0 { ".notdef".to_string() } else { format!("cid{cid:05}") };
            let found = self.cids.as_ref().and_then(|c| c.get(&cid)).or_else(|| self.by_name.get(&name)).copied();
            return found.or_else(|| if rules.cid_or_index { self.index(digits) } else { None });
        }
        self.index(index_digits(text)?)
    }

    fn index(&self, digits: &str) -> Option<u32> {
        digits.parse::<u32>().ok().filter(|g| (*g as usize) < self.names.len())
    }

    /// The two ends of a range, tried at every place it can be split, so that names which hold
    /// the separator still pair up.
    fn range(&self, item: &str, rules: Rules) -> Option<(u32, u32)> {
        for sep in ["..", "-"] {
            for (at, _) in item.match_indices(sep).take(MAX_SPLITS) {
                let (Some(a), Some(b)) = (item.get(..at), item.get(at + sep.len()..)) else { continue };
                let hyphen = sep == "-" && !rules.name_ranges;
                // `/1-5`: the second end of a CID range may leave out the slash.
                let slashed = cid_digits(a).and_then(|_| b.bytes().all(|c| c.is_ascii_digit()).then(|| format!("/{b}")));
                let cids = cid_digits(a).is_some() && (slashed.is_some() || cid_digits(b).is_some());
                if hyphen && !cids && (index_digits(a).is_none() || index_digits(b).is_none()) {
                    continue;
                }
                let b = slashed.as_deref().unwrap_or(b);
                if let (Some(first), Some(last)) = (self.one(a, rules), self.one(b, rules)) {
                    return Some((first, last));
                }
            }
        }
        None
    }

    /// What to say of an item that picked nothing.
    fn miss(&self, item: &str) -> Miss {
        if item.contains("..") || (item.contains('-') && cid_digits(item.split('-').next().unwrap_or_default()).is_some()) {
            return Miss::Unknown(format!("`{item}`: the font does not have both ends of the range"));
        }
        if let Some(hex) = after_u(item) {
            return match code_point(hex) {
                Some(_) => Miss::Unknown(format!("no glyph has the code point {item}")),
                None => Miss::Malformed(format!("`{item}` is not a code point")),
            };
        }
        if let Some(cid) = cid_digits(item) {
            return Miss::Unknown(match &self.cids {
                Some(_) => format!("the font has no CID {cid}"),
                None => format!("`{item}`: CID items need a CID-keyed font"),
            });
        }
        if index_digits(item).is_some() {
            return Miss::Unknown(format!("there is no glyph {item} (the font has {})", self.names.len()));
        }
        Miss::Unknown(format!("there is no glyph `{item}`"))
    }
}

/// The `glyphs` and `excludeGlyphs` parameters of a command.
#[derive(Clone, Debug)]
pub struct Lists<'a> {
    pub include: Option<Vec<&'a str>>,
    pub exclude: Option<Vec<&'a str>>,
}

impl<'a> Lists<'a> {
    pub fn read(p: &Params<'a>) -> Result<Lists<'a>> {
        Ok(Lists { include: p.opt_strings("glyphs")?, exclude: p.opt_strings("excludeGlyphs")? })
    }

    /// The lists, one without an item taken as not given.
    pub fn without_empty(self) -> Lists<'a> {
        let some = |list: Option<Vec<&'a str>>| list.filter(|l| l.iter().any(|s| items(s).next().is_some()));
        Lists { include: some(self.include), exclude: some(self.exclude) }
    }

    /// Neither is given.
    pub fn is_none(&self) -> bool {
        self.include.is_none() && self.exclude.is_none()
    }

    /// Every string of both, for the constructors of [`Roster`].
    pub fn all(&self) -> Vec<&'a str> {
        self.include.iter().chain(&self.exclude).flatten().copied().collect()
    }

    /// The glyphs `glyphs` picks (every glyph without it) less those `excludeGlyphs` picks, a
    /// glyph `kept` is true for staying. `None` when neither is given.
    pub fn choose(&self, p: &Params<'_>, roster: &Roster, rules: Rules, kept: impl Fn(usize) -> bool) -> Result<Option<Picked>> {
        if self.is_none() {
            return Ok(None);
        }
        let mut picked = match &self.include {
            Some(list) => pick(p, "glyphs", roster, list, rules)?,
            None => Picked { glyphs: (0..roster.len()).collect(), unknown: Vec::new() },
        };
        if let Some(list) = &self.exclude {
            let out = pick(p, "excludeGlyphs", roster, list, rules)?;
            picked.glyphs.retain(|g| kept(*g) || !out.glyphs.contains(g));
            picked.unknown.extend(out.unknown);
        }
        Ok(Some(picked))
    }
}

/// The glyphs the list of the parameter `key` picks; an error names the parameter.
pub fn pick(p: &Params<'_>, key: &str, roster: &Roster, lists: &[&str], rules: Rules) -> Result<Picked> {
    roster.pick(lists, rules).map_err(|why| p.bad(format!("`{key}`: {why}")))
}

/// The glyph ids `glyphs` and `excludeGlyphs` select in a compiled font whose glyphs have the
/// names the font reader gives them; `None` when neither is given.
pub fn sfnt_selection(p: &Params<'_>, font: &SfntFont) -> Result<Option<BTreeSet<u16>>> {
    let lists = Lists::read(p)?;
    if lists.is_none() {
        return Ok(None);
    }
    let roster = Roster::of_sfnt(sfnt_names(font)?, font, &lists.all())?;
    let picked = lists.choose(p, &roster, Rules::REFUSE, |_| false)?;
    Ok(picked.map(|picked| glyph_ids(&picked.glyphs)))
}

/// Glyph indices as the glyph ids of a compiled font.
pub(crate) fn glyph_ids(glyphs: &BTreeSet<usize>) -> BTreeSet<u16> {
    glyphs.iter().filter_map(|g| u16::try_from(*g).ok()).collect()
}

/// The name of every glyph of a compiled font, by glyph id: `post`, else the CFF charset, else
/// `gidN`.
pub fn sfnt_names(font: &SfntFont) -> Result<Vec<String>> {
    // A WOFF, WOFF2 or collection input is looked at as the plain font of the chosen face.
    let bytes = glyphcraft_tables::write(font, &WriteOptions::default())?;
    let font = skrifa::FontRef::new(&bytes).map_err(|e| EngineError::Input(format!("the font cannot be read: {e}")))?;
    let names = skrifa::GlyphNames::new(&font);
    let mut out: Vec<String> = (0..names.num_glyphs()).map(|g| format!("gid{g}")).collect();
    for (gid, name) in names.iter() {
        if let Some(slot) = out.get_mut(gid.to_u32() as usize) {
            *slot = name.as_str().to_string();
        }
    }
    Ok(out)
}

/// The names of the glyphs `lists` pick in `font`, in glyph order, and the items that name none.
pub fn names_in(font: &Font, lists: &[&str], rules: Rules) -> Said<(Vec<String>, Vec<String>)> {
    if let Some(names) = plain_names(font, lists) {
        return Ok((names, Vec::new()));
    }
    let roster = Roster::of_source(font, lists)?;
    let picked = roster.pick(lists, rules)?;
    Ok((roster.names_of(&picked.glyphs), picked.unknown))
}

/// [`names_in`] when each of a few `lists` is the name of one glyph: no roster of the whole font is made for it.
fn plain_names(font: &Font, lists: &[&str]) -> Option<Vec<String>> {
    const FEW: usize = 1000;
    if lists.len() > FEW || wants_cids(lists) {
        return None;
    }
    let places: BTreeSet<usize> = lists.iter().map(|list| font.glyphs.position(list.trim())).collect::<Option<_>>()?;
    places.into_iter().map(|at| font.glyphs.as_arcs().get(at).map(|glyph| glyph.name.clone())).collect()
}

/// A warning for each unknown item, the first [`MAX_UNKNOWN_WARNINGS`] of them one by one.
pub fn unknown_warnings(unknown: &[String]) -> Vec<String> {
    let mut out: Vec<String> = unknown.iter().take(MAX_UNKNOWN_WARNINGS).map(|item| format!("`{item}` matches no glyph and was skipped")).collect();
    let more = unknown.len().saturating_sub(MAX_UNKNOWN_WARNINGS);
    if more > 0 {
        out.push(format!("{more} {items} no glyph", items = glyphcraft_model::noun(more, "more item matches", "more items match")));
    }
    out
}

/// The items of a glyph list file: separated by commas or white space, `#` starting a comment
/// that ends with its line.
pub fn file_items(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines().flat_map(|line| items(line.split('#').next().unwrap_or_default())).map(str::to_string).collect()
}

fn items(list: &str) -> impl Iterator<Item = &str> {
    list.split(|c: char| c == ',' || c.is_whitespace()).filter(|item| !item.is_empty())
}

/// Whether `lists` may name code points.
pub fn wants_codes(lists: &[&str]) -> bool {
    lists.iter().any(|list| list.contains("U+") || list.contains("u+"))
}

/// Whether `lists` may name CIDs.
pub fn wants_cids(lists: &[&str]) -> bool {
    lists.iter().any(|list| list.contains('/') || list.contains("cid"))
}

/// The regular expression of a `re:PATTERN` item, matched against whole glyph names.
fn name_pattern(pattern: &str) -> Said<regex::Regex> {
    let build = |text: &str| {
        regex::RegexBuilder::new(text)
            .size_limit(PATTERN_SIZE_LIMIT)
            .dfa_size_limit(PATTERN_SIZE_LIMIT)
            .nest_limit(64)
            .build()
            .map_err(|e| format!("`re:{pattern}` is not a usable regular expression: {e}"))
    };
    // `a)|(b` would close the group it is wrapped in: it has to be an expression by itself.
    build(pattern)?;
    build(&format!("^(?:{pattern})$"))
}

/// The hexadecimal digits of a `U+XXXX` item.
fn after_u(text: &str) -> Option<&str> {
    text.strip_prefix("U+").or_else(|| text.strip_prefix("u+"))
}

fn code_point(hex: &str) -> Option<u32> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().filter(|c| *c <= 0x10_FFFF)
}

fn digits(text: &str) -> Option<&str> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then_some(text)
}

/// The number of a glyph index item: `12` or `gid12`.
fn index_digits(text: &str) -> Option<&str> {
    digits(text.strip_prefix("gid").unwrap_or(text))
}

/// The number of a CID item: `/12` or `cid12`.
fn cid_digits(text: &str) -> Option<&str> {
    digits(text.strip_prefix('/').or_else(|| text.strip_prefix("cid"))?)
}

/// The CIDs of a CID range; the second end may be a plain number.
fn cid_range(item: &str) -> Option<(u32, u32)> {
    let (a, b) = item.split_once("..").or_else(|| item.split_once('-'))?;
    let first: u32 = cid_digits(a)?.parse().ok()?;
    let last: u32 = cid_digits(b).or_else(|| digits(b))?.parse().ok()?;
    Some((first.min(last), first.max(last)))
}

/// The inclusive `ranges` sorted, with those that meet or overlap joined.
fn merged(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (first, last) in ranges {
        match out.last_mut() {
            Some(open) if first <= open.1.saturating_add(1) => open.1 = open.1.max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// `.notdef a b c a-b f.alt cid00012 my,glyph`, with code points on a, b and c.
    fn roster() -> Roster {
        let mut r = Roster::named([".notdef", "a", "b", "c", "a-b", "f.alt", "cid00012", "my,glyph"].map(String::from).to_vec());
        r.codes.extend([(0x61, 1), (0x62, 2), (0x63, 3), (0x1F600, 3)]);
        r
    }

    fn glyphs(r: &Roster, list: &str, rules: Rules) -> Said<Vec<usize>> {
        r.pick(&[list], rules).map(|p| p.glyphs.into_iter().collect())
    }

    #[test]
    fn every_form_of_an_item() {
        let r = roster();
        let keyed = roster().with_cids([(0, 0), (5, 1), (9, 2), (700, 3), (12, 5)]);
        for (list, want) in [
            ("*", vec![0, 1, 2, 3, 4, 5, 6, 7]),
            ("c a,b\ta", vec![1, 2, 3]),
            ("my,glyph", vec![7]),
            ("3", vec![3]),
            ("gid3", vec![3]),
            ("1-3", vec![1, 2, 3]),
            ("gid1..3", vec![1, 2, 3]),
            ("gid1-gid2", vec![1, 2]),
            ("3-1", vec![1, 2, 3]),
            ("a..c", vec![1, 2, 3]),
            ("a-b..f.alt", vec![4, 5]),
            ("a-b", vec![4]),
            ("U+0061", vec![1]),
            ("u+61..U+0063", vec![1, 2, 3]),
            ("U+0062-1F600", vec![2, 3]),
            ("U+0062-U+0063", vec![2, 3]),
            ("U+4E00-9FFF", vec![]),
            ("re:[ab]", vec![1, 2]),
            ("re:nothing.*", vec![]),
            ("/12", vec![6]),
            ("/0", vec![0]),
        ] {
            assert_eq!(glyphs(&r, list, Rules::REFUSE), Ok(want), "{list}");
        }
        for (list, want) in [
            ("/5", vec![1]),
            ("cid9", vec![2]),
            // The name wins over the CID it looks like.
            ("cid00012", vec![6]),
            ("/12", vec![5]),
            ("/5-12", vec![1, 2, 5]),
            ("/700-/6", vec![2, 3, 5]),
            ("cid5..cid9", vec![1, 2]),
            ("/800-900", vec![]),
        ] {
            assert_eq!(glyphs(&keyed, list, Rules::REFUSE), Ok(want), "{list} in a CID-keyed font");
        }
        assert_eq!(r.pick(&["a", "b..c", "a"], Rules::REFUSE).unwrap().glyphs.len(), 3, "several strings are one list");
        assert!(r.pick(&[], Rules::REFUSE).unwrap().glyphs.is_empty());
        assert!(glyphs(&Roster::default(), "*", Rules::REFUSE).unwrap().is_empty());
    }

    #[test]
    fn code_points_are_read_from_a_trimmed_table_cmap() {
        // One Unicode subtable of format 6: U+0041 is glyph 1 and U+0042 glyph 2.
        let words: [u16; 13] = [0, 1, 0, 3, 0, 12, 6, 14, 0, 0x41, 2, 1, 2];
        let cmap: Vec<u8> = words.iter().flat_map(|w| w.to_be_bytes()).collect();
        let tables = [(*b"cmap", cmap), (*b"maxp", vec![0, 0, 0x50, 0, 0, 3])].into_iter().collect();
        let font = SfntFont { flavour: glyphcraft_tables::Flavour::Cff, tables, order: Vec::new() };
        let r = Roster::of_sfnt([".notdef", "x", "y"].map(String::from).to_vec(), &font, &["U+0042"]).unwrap();
        assert_eq!(glyphs(&r, "U+0042", Rules::REFUSE), Ok(vec![2]));
        assert_eq!(glyphs(&r, "U+0041-0042", Rules::REFUSE), Ok(vec![1, 2]));
    }

    #[test]
    fn unreadable_items_are_errors_under_either_rule() {
        let r = roster();
        assert_eq!(unknown_warnings(&vec!["x".to_string(); 22]).last().unwrap(), "2 more items match no glyph");
        // What cannot be read is an error under either rule.
        let long = "x".repeat(MAX_ITEM_BYTES + 1);
        let many = "re:a ".repeat(MAX_PATTERNS + 1);
        for bad in ["re:(", "re:a)|(b", "re:a{100000}{100000}", "U+", "U+XYZ", "U+110000", "U+61-zz", long.as_str(), many.as_str()] {
            assert!(glyphs(&r, bad, Rules::WARN).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_name_with_a_hyphen_wins_over_a_range() {
        let r = roster();
        let ranges = Rules::REFUSE.with_name_ranges();
        assert_eq!(glyphs(&r, "a-b", ranges), Ok(vec![4]));
        assert_eq!(glyphs(&r, "a-c", ranges), Ok(vec![1, 2, 3]));
        assert_eq!(glyphs(&r, "c-a-b", ranges), Ok(vec![3, 4]), "from c to the glyph a-b");
        assert!(glyphs(&r, "a-c", Rules::REFUSE).is_err(), "only where the command reads name ranges");
        let index = Rules { cid_or_index: true, ..Rules::WARN };
        assert_eq!(glyphs(&r, "/7 /12", index), Ok(vec![6, 7]), "an index only where no glyph has the CID's name");
    }

    #[test]
    fn repeated_ranges_cost_no_more_than_the_font() {
        let mut r = Roster::named((0..60_000).map(|g| format!("g{g}")).collect());
        r.codes.extend((0..60_000).map(|g| (g + 0x100, g)));
        let r = r.with_cids((0..60_000).map(|g| (g, g)));
        let list = "* 0-59999 g0..g59999 U+0-10FFFF /0-65535 ".repeat(20_000);
        assert_eq!(r.pick(&[&list], Rules::REFUSE).unwrap().glyphs.len(), 60_000);
        assert!(r.pick(&[&"0 ".repeat(MAX_ITEMS + 1)], Rules::WARN).is_err());
    }

    #[test]
    fn a_file_has_comments() {
        assert_eq!(file_items("\u{feff}# heading\na, b # and\r\n\n  U+0061-7A\t/12#x\n"), ["a", "b", "U+0061-7A", "/12"]);
    }
}
