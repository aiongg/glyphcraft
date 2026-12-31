//! The sidebar of Font View (`docs/spec/05-font-view.md` § 6.2): its entries, what each one
//! contains, how a selection of entries combines with rules and search, and the glyphs an entry
//! expects that the font lacks.
//!
//! An entry is addressed by a path whose first segment names the section: `all`,
//! `categories/Letter`, `categories/Letter/Uppercase`, `languages/latin`, `languages/latin/de`,
//! `languages/latin/latin-core` (a character set), `languages/countries/TW` (all languages of a country), `filters/Folder/My filter`, `fontFilters/Folder/My filter` (kept in the
//! font), `fileFilters/Title/My filter` (a filter file beside the source; read only). The CJK Unicode blocks are entries under
//! the Han script (`languages/han/cjk-ext-a`, [`CJK_BLOCKS`]). Entries of a `Groups*.plist` file follow the built-in ones in
//! Categories and Languages, by name. Where an entry before it on the same row, or a built-in entry
//! there, has that name, a group entry is addressed as `name 2`, `name 3`…
//!
//! Combination: entries of Categories add up (union), and so do entries of Languages; entries of
//! Filters narrow each other (intersection); sections narrow each other; a folder is the union of
//! what it holds. Rules and search narrow the result further. Results follow the glyph order,
//! except that a selected list filter shows its glyphs in list order.

mod offered;

pub use offered::{Offered, OfferedKind};

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::filter_file::{FileFilter, FileRule, FilterFile};
use crate::filters::{Filter, filter_at};
use crate::predicate::{Attr, Expr, Literal, Op, Test, parse_predicate};
use crate::rules::{CASE_GROUPS, category_expr};
use crate::search::Matcher;
use crate::{
    Env, MAX_ENTRIES, MAX_FILTER_NAME_BYTES, MAX_GROUP_ENTRIES, MAX_GROUP_NESTING, MAX_GROUPS_BYTES, MAX_LANGUAGE_CHARACTERS, MAX_LANGUAGES,
    MAX_PATH_SEGMENTS, QueryError, Subject, fail, short,
};
use glyphcraft_glyphdata::countries::{Country, country};
use glyphcraft_glyphdata::hangul::LETTERS_SET;
use glyphcraft_glyphdata::sets::{GlyphSet, SetGlyph, builtin};
use glyphcraft_glyphdata::{Block, COMPONENTS_SET, Category, GlyphData, STROKES_SET, SubCategory, block_named, parse_code_point_name};
use glyphcraft_model::{data_props, glyph_order};
use glyphcraft_plist::Value as Plist;

/// The section of the filters kept in the user settings, and the first part of the paths of those the font keeps itself.
const FILTERS: &str = "filters";
pub const FONT_FILTERS: &str = "fontFilters";

/// The scripts the Languages section lists until the user chooses others. Scripts the font has
/// glyphs for are listed as well.
pub const DEFAULT_VISIBLE_SCRIPTS: &[&str] = &["latin", "greek", "cyrillic"];

/// What stands in place of the script in the path of a country (`languages/countries/TW`).
pub const COUNTRIES: &str = "countries";

/// The CJK blocks listed under the Han script: the id in the path and the Unicode block name.
const CJK_BLOCKS: &[(&str, &str)] = &[
    ("cjk-radicals-supplement", "CJK Radicals Supplement"),
    ("kangxi-radicals", "Kangxi Radicals"),
    ("cjk-ext-a", "CJK Unified Ideographs Extension A"),
    ("cjk-unified", "CJK Unified Ideographs"),
    ("cjk-compatibility", "CJK Compatibility Ideographs"),
    ("cjk-ext-b", "CJK Unified Ideographs Extension B"),
    ("cjk-ext-c", "CJK Unified Ideographs Extension C"),
    ("cjk-ext-d", "CJK Unified Ideographs Extension D"),
    ("cjk-ext-e", "CJK Unified Ideographs Extension E"),
    ("cjk-ext-f", "CJK Unified Ideographs Extension F"),
    ("cjk-ext-i", "CJK Unified Ideographs Extension I"),
    ("cjk-compatibility-supplement", "CJK Compatibility Ideographs Supplement"),
    ("cjk-ext-g", "CJK Unified Ideographs Extension G"),
    ("cjk-ext-h", "CJK Unified Ideographs Extension H"),
    ("cjk-ext-j", "CJK Unified Ideographs Extension J"),
];

/// One entry of the Languages section below a script: a language or subset and the characters
/// it needs. The data comes from the caller (the language tables of the glyph database).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageSet {
    pub id: String,
    pub name: String,
    /// The script id it is listed under (`latin`).
    pub script: String,
    pub characters: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    All,
    Categories,
    Languages,
    Filters,
}

/// The `categories` and `languages` entries of `Groups*.plist` files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Groups {
    pub categories: Vec<GroupEntry>,
    pub languages: Vec<GroupEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupEntry {
    pub name: String,
    pub icon: Option<String>,
    pub rule: GroupRule,
    pub children: Vec<GroupEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GroupRule {
    /// Only a container: the union of its children.
    None,
    Script(String),
    Predicate(Expr),
    /// Glyph names, in order.
    List(Vec<String>),
}

/// A glyph an entry expects: its name, and the code point it stands for when the entry knows
/// one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expected {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_point: Option<u32>,
}

/// A resolved sidebar entry.
pub struct Entry {
    pub path: Vec<String>,
    pub section: Section,
    member: Member,
    expected: Option<Vec<Expected>>,
    /// A CJK block expects its assigned code points. They are named only when listed.
    block: Option<&'static Block>,
}

impl Entry {
    /// Whether the entry knows its full glyph set (and so can list missing glyphs).
    pub fn knows_set(&self) -> bool {
        self.expected.is_some() || self.block.is_some()
    }

    /// Every glyph the entry expects, present or not, when it knows its full set; `None` for a CJK block, whose
    /// count is [`Catalog::expected_count`] and whose missing glyphs [`Catalog::missing`] gives.
    pub fn expected(&self) -> Option<&[Expected]> {
        self.expected.as_deref()
    }
}

/// What an entry contains.
#[derive(Clone, Debug)]
enum Member {
    Everything,
    Pred(Expr),
    Names {
        order: Vec<String>,
        set: HashSet<String>,
    },
    Codes {
        codes: HashSet<u32>,
        names: HashSet<String>,
    },
    /// The glyphs with a code point of the block, or the name of one.
    Block {
        block: &'static Block,
        names: HashSet<String>,
    },
    Union(Vec<Member>),
    Intersect(Vec<Member>),
}

impl Member {
    fn names(order: &[String]) -> Member {
        Member::Names { order: order.to_vec(), set: order.iter().cloned().collect() }
    }

    fn of_expected(expected: &[Expected]) -> Member {
        Member::Codes { codes: expected.iter().filter_map(|e| e.code_point).collect(), names: expected.iter().map(|e| e.name.clone()).collect() }
    }

    fn contains(&self, s: &Subject, env: &Env) -> bool {
        match self {
            Member::Everything => true,
            Member::Pred(e) => e.matches(s, env),
            Member::Names { set, .. } => set.contains(&s.glyph.name),
            Member::Codes { codes, names } => s.glyph.unicodes.iter().any(|c| codes.contains(c)) || names.contains(&s.glyph.name),
            Member::Block { block, names } => s.glyph.unicodes.iter().any(|c| in_block(block, *c)) || names.contains(&s.glyph.name),
            Member::Union(v) => v.iter().any(|m| m.contains(s, env)),
            Member::Intersect(v) => v.iter().all(|m| m.contains(s, env)),
        }
    }
}

/// What a query selects: sidebar entries, ad-hoc rules (compiled), and a search term.
#[derive(Default)]
pub struct Selection {
    pub entries: Vec<Vec<String>>,
    pub rules: Option<Expr>,
    pub search: Option<Matcher>,
}

/// One row of the sidebar with its glyph count, and its badge numbers when it knows its full set.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarItem {
    pub path: Vec<String>,
    pub label: String,
    /// `all`, `section`, `category`, `subcategory`, `case`, `script`, `language`, `set`, `block`, `country`, `group`,
    /// `smart`, `list` or `folder`.
    pub kind: &'static str,
    pub count: usize,
    /// Glyphs the entry expects, when it knows its full set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<usize>,
    /// How many of those the font has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub present: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SidebarItem>,
    /// Why the entry cannot be evaluated (a stored rule that no longer reads).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Hiding it takes it off the section Glyph Sets: it was chosen itself and, for a script, the font has no glyph of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub removable: bool,
}

/// A sidebar path from JSON: `"filters/Folder/Name"` or `["filters", "Folder", "Name"]` (the
/// list form for names that contain `/`).
pub fn parse_path(v: &Value) -> Result<Vec<String>, QueryError> {
    let segments: Vec<String> = match v {
        Value::String(s) => s.split('/').map(str::to_string).collect(),
        Value::Array(items) if items.len() <= MAX_PATH_SEGMENTS => items
            .iter()
            .map(|i| i.as_str().map(str::to_string).ok_or_else(|| QueryError("a path is a list of names".into())))
            .collect::<Result<_, _>>()?,
        Value::Array(_) => return fail(format!("a path has at most {MAX_PATH_SEGMENTS} parts")),
        _ => return fail("a path is text such as `categories/Letter` or a list of names"),
    };
    if segments.is_empty() || segments.len() > MAX_PATH_SEGMENTS {
        return fail(format!("a path has from 1 to {MAX_PATH_SEGMENTS} parts"));
    }
    for s in &segments {
        if s.is_empty() {
            return fail("a path has an empty part");
        }
        if s.len() > MAX_FILTER_NAME_BYTES {
            return fail(format!("a path part is at most {MAX_FILTER_NAME_BYTES} bytes long"));
        }
    }
    Ok(segments)
}

/// A usable script id: one the glyph data gives a glyph (`latin`, `phaistosDisc`, `old georgian`),
/// or lowercase letters, digits, `_` or `-`, at most 64 bytes.
pub fn check_script_id(id: &str, data: &GlyphData) -> Result<String, QueryError> {
    if data.has_script(id) {
        return Ok(id.to_string());
    }
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        return fail(format!("`{}` is not a script id (lowercase letters such as latin)", short(id)));
    }
    Ok(id.to_string())
}

/// The character set `id` listed under `script`.
pub fn character_set(script: &str, id: &str) -> Option<&'static GlyphSet> {
    builtin().ok()?.glyph_set(id).filter(|set| set.script == script)
}

// ── Groups*.plist ───────────────────────────────────────────────────────────────────────────────

/// Reads a `Groups*.plist` file (an old-style or XML property list with `categories` and
/// `languages` lists). Entries that cannot be used are left out and described in the second
/// value; a file that cannot be read at all is an error.
pub fn parse_groups(text: &str, data: &GlyphData) -> Result<(Groups, Vec<String>), QueryError> {
    if text.len() > MAX_GROUPS_BYTES {
        return fail(format!("the groups file is larger than {MAX_GROUPS_BYTES} bytes"));
    }
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let root = if trimmed.starts_with('<') {
        glyphcraft_plist::xmlplist::parse(text).map(|d| d.root)
    } else {
        glyphcraft_plist::openstep::parse(text).map(|d| d.root)
    }
    .map_err(|e| QueryError(format!("the groups file cannot be read: {e}")))?;
    let Plist::Dict(dict) = root else { return fail("a groups file holds a dictionary with `categories` and `languages` lists") };
    let mut problems = Vec::new();
    let mut count = 0;
    let mut section = |key: &str, problems: &mut Vec<String>| -> Vec<GroupEntry> {
        match dict.get(key) {
            Some(Plist::Array(a)) => group_entries(&a.items, 1, &mut count, data, problems, key),
            Some(_) => {
                problems.push(format!("`{key}` is not a list"));
                Vec::new()
            }
            None => Vec::new(),
        }
    };
    let categories = section("categories", &mut problems);
    let languages = section("languages", &mut problems);
    Ok((Groups { categories, languages }, problems))
}

fn plist_str(v: Option<&Plist>) -> Option<&str> {
    match v {
        Some(Plist::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn group_entries(items: &[Plist], depth: usize, count: &mut usize, data: &GlyphData, problems: &mut Vec<String>, place: &str) -> Vec<GroupEntry> {
    if depth > MAX_GROUP_NESTING {
        problems.push(format!("{place}: groups are nested more than {MAX_GROUP_NESTING} levels deep"));
        return Vec::new();
    }
    let mut out = Vec::new();
    for item in items {
        *count += 1;
        if *count > MAX_GROUP_ENTRIES {
            problems.push(format!("only the first {MAX_GROUP_ENTRIES} group entries are read"));
            break;
        }
        let Plist::Dict(d) = item else {
            problems.push(format!("{place}: an entry is not a dictionary"));
            continue;
        };
        let Some(name) = plist_str(d.get("name")).map(str::trim).filter(|n| !n.is_empty() && n.len() <= MAX_FILTER_NAME_BYTES) else {
            problems.push(format!("{place}: an entry has no usable `name`"));
            continue;
        };
        let here = format!("{place}/{}", short(name));
        let rule = if let Some(script) = plist_str(d.get("script")) {
            GroupRule::Script(script.to_string())
        } else if let Some(predicate) = plist_str(d.get("predicate")) {
            match parse_predicate(predicate) {
                Ok(e) => GroupRule::Predicate(e),
                Err(e) => {
                    problems.push(format!("{here}: {e}"));
                    continue;
                }
            }
        } else if let Some(Plist::Array(list)) = d.get("list") {
            let mut names = Vec::new();
            let mut seen = HashSet::new();
            for v in &list.items {
                let Some(text) = plist_str(Some(v)) else { continue };
                let mut chars = text.chars();
                let name = match (chars.next(), chars.next()) {
                    (Some(c), None) => data.nice_name(c as u32),
                    _ => text.to_string(),
                };
                if names.len() < crate::MAX_LIST_NAMES && !name.is_empty() && seen.insert(name.clone()) {
                    names.push(name);
                }
            }
            GroupRule::List(names)
        } else {
            GroupRule::None
        };
        let children = match d.get("subGroup") {
            Some(Plist::Array(a)) => group_entries(&a.items, depth + 1, count, data, problems, &here),
            _ => Vec::new(),
        };
        out.push(GroupEntry { name: name.to_string(), icon: plist_str(d.get("icon")).map(str::to_string), rule, children });
    }
    out
}

// ── The catalog ─────────────────────────────────────────────────────────────────────────────────

/// A category, how many glyphs it has, and how many each of its child labels has.
type CategoryCount<'s> = (&'s str, usize, Vec<(&'s str, usize)>);

/// The category, subcategory and case the glyph data gives a character's glyph.
type DataClass = (Option<String>, Option<String>, Option<String>);

/// The language sets named through one glyph data: the glyphs each set and each script expects,
/// and the category, subcategory and case of each of those glyphs. None of it depends on the
/// font, so one index serves every catalog built on the same sets and glyph data. Names and
/// classes are worked out when first asked for, so scripts the sidebar does not list cost nothing.
pub struct LanguageIndex {
    /// Held so the addresses [`LanguageIndex::is_for`] compares stay unique.
    languages: Arc<Vec<LanguageSet>>,
    data: Arc<GlyphData>,
    named: Named,
}

impl LanguageIndex {
    /// Fails like [`Catalog::with_languages`] on too many sets or characters.
    pub fn new(languages: Arc<Vec<LanguageSet>>, data: Arc<GlyphData>) -> Result<LanguageIndex, QueryError> {
        check_languages(&languages)?;
        let named = Named::new(&languages);
        Ok(LanguageIndex { languages, data, named })
    }

    /// Whether the index was built from these very sets and glyph data.
    pub fn is_for(&self, languages: &Arc<Vec<LanguageSet>>, data: &GlyphData) -> bool {
        Arc::ptr_eq(&self.languages, languages) && std::ptr::eq(Arc::as_ptr(&self.data), data)
    }
}

/// The characters of the language sets, each code point once. An expected glyph is named by its
/// position in `cps`.
struct Named {
    cps: Vec<u32>,
    names: Vec<OnceLock<String>>,
    class: Vec<OnceLock<DataClass>>,
    /// Each set's characters, each once, in the order of the sets.
    sets: Vec<Vec<usize>>,
    /// Each script's characters over all its sets, each once, in the order of the sets.
    scripts: HashMap<String, Vec<usize>>,
}

impl Named {
    fn new(languages: &[LanguageSet]) -> Named {
        let mut ids: HashMap<u32, usize> = HashMap::new();
        let mut cps = Vec::new();
        let mut sets = Vec::with_capacity(languages.len());
        let mut scripts: HashMap<String, (HashSet<usize>, Vec<usize>)> = HashMap::new();
        for set in languages {
            let mut seen = HashSet::new();
            let mut list = Vec::new();
            for &cp in &set.characters {
                let id = *ids.entry(cp).or_insert_with(|| {
                    cps.push(cp);
                    cps.len() - 1
                });
                if seen.insert(id) {
                    list.push(id);
                }
            }
            let (seen, all) = scripts.entry(set.script.clone()).or_default();
            all.extend(list.iter().filter(|&&id| seen.insert(id)));
            sets.push(list);
        }
        Named {
            names: cps.iter().map(|_| OnceLock::new()).collect(),
            class: cps.iter().map(|_| OnceLock::new()).collect(),
            cps,
            sets,
            scripts: scripts.into_iter().map(|(k, (_, v))| (k, v)).collect(),
        }
    }

    fn cp(&self, id: usize) -> Option<u32> {
        self.cps.get(id).copied()
    }

    fn name(&self, id: usize, data: &GlyphData) -> &str {
        match (self.names.get(id), self.cp(id)) {
            (Some(cell), Some(cp)) => cell.get_or_init(|| data.nice_name(cp)),
            _ => "",
        }
    }

    fn class(&self, id: usize, data: &GlyphData) -> Option<&DataClass> {
        let (cell, cp) = (self.class.get(id)?, self.cp(id)?);
        Some(cell.get_or_init(|| {
            let p = data_props(self.name(id, data), &[cp], data, false);
            (p.category.value, p.sub_category.value, p.case.value)
        }))
    }

    fn expected(&self, id: usize, data: &GlyphData) -> Expected {
        Expected { name: self.name(id, data).to_string(), code_point: self.cp(id) }
    }
}

/// What a catalog's font has of one expected character: the glyphs that have its name or code
/// point, and whether one of them is drawn.
struct Hit {
    drawn: bool,
    glyphs: Vec<usize>,
}

fn check_languages(languages: &[LanguageSet]) -> Result<(), QueryError> {
    if languages.len() > MAX_LANGUAGES {
        return fail(format!("at most {MAX_LANGUAGES} language entries are allowed"));
    }
    if let Some(l) = languages.iter().find(|l| l.characters.len() > MAX_LANGUAGE_CHARACTERS) {
        return fail(format!("the language entry `{}` needs more than {MAX_LANGUAGE_CHARACTERS} characters", short(&l.id)));
    }
    Ok(())
}

/// A font's glyphs, ready to be sorted into sidebar entries. Each glyph's effective properties
/// are computed at most once for everything asked of one catalog.
pub struct Catalog<'a> {
    env: Env<'a>,
    subjects: Vec<Subject<'a>>,
    filters: &'a [Filter],
    font_filters: &'a [Filter],
    filter_files: &'a [FilterFile],
    languages: &'a [LanguageSet],
    /// The languages named through the glyph data: shared, or built when first needed.
    index: Option<&'a LanguageIndex>,
    own_index: OnceCell<Named>,
    /// By character of the index, when first asked for.
    hits: OnceCell<Vec<OnceCell<Hit>>>,
    groups: Option<&'a Groups>,
    visible_scripts: Vec<String>,
    /// The languages, character sets and countries chosen one by one: script (or [`COUNTRIES`]) and id.
    chosen: Vec<(String, String)>,
    /// Every code point of the font with the position in `font.glyphs` of the glyph that has it, in order, when first
    /// asked for. With the font's index by name, a language entry or block is counted from its own characters rather than
    /// by a pass over every glyph.
    by_code: OnceCell<Vec<(u32, usize)>>,
    /// The glyphs that count as drawn, when first asked for.
    drawn: OnceCell<HashSet<&'a str>>,
    /// Whether an expected glyph counts as present only under its own name. Off by default: a
    /// glyph with the expected code point also counts (`docs/spec/05-font-view.md` question 21).
    missing_by_name: bool,
}

/// The labels of a category's children for a glyph: its case group, then its subcategory.
fn child_labels<'s>(sub: Option<&'s str>, case: Option<&str>) -> impl Iterator<Item = &'s str> {
    let case_label: Option<&'static str> = CASE_GROUPS.iter().find(|(_, c)| Some(*c) == case).map(|(l, _)| *l);
    case_label.into_iter().chain(sub.filter(|s| Some(*s) != case_label))
}

impl<'a> Catalog<'a> {
    pub fn new(env: Env<'a>) -> Self {
        let font = env.font;
        let subjects: Vec<Subject<'a>> =
            glyph_order(font).into_iter().filter_map(|i| font.glyphs.as_arcs().get(i)).map(|g| Subject::new(g.as_ref())).collect();
        Catalog {
            env,
            subjects,
            filters: &[],
            font_filters: &[],
            filter_files: &[],
            languages: &[],
            index: None,
            own_index: OnceCell::new(),
            hits: OnceCell::new(),
            groups: None,
            visible_scripts: DEFAULT_VISIBLE_SCRIPTS.iter().map(|s| (*s).to_string()).collect(),
            chosen: Vec::new(),
            by_code: OnceCell::new(),
            drawn: OnceCell::new(),
            missing_by_name: false,
        }
    }

    /// Counts an expected glyph as present only when the font has a glyph of that name, as the
    /// reference does; a glyph with the character under another name then counts as missing.
    pub fn with_missing_by_name(mut self, by_name: bool) -> Self {
        self.missing_by_name = by_name;
        self.hits = OnceCell::new();
        self
    }

    pub fn with_filters(mut self, filters: &'a [Filter]) -> Self {
        self.filters = filters;
        self
    }

    /// The filters the font keeps itself. They follow the others in the Filters section, under paths that start with
    /// [`FONT_FILTERS`].
    pub fn with_font_filters(mut self, filters: &'a [Filter]) -> Self {
        self.font_filters = filters;
        self
    }

    /// The filters of the section a path starts with; `None` for another section.
    fn filters_in(&self, section: &str) -> Option<&'a [Filter]> {
        match section {
            FILTERS => Some(self.filters),
            FONT_FILTERS => Some(self.font_filters),
            _ => None,
        }
    }

    /// The filter files beside the document's source; each is a section of its own.
    pub fn with_filter_files(mut self, files: &'a [FilterFile]) -> Self {
        self.filter_files = files;
        self
    }

    pub fn with_languages(mut self, languages: &'a [LanguageSet]) -> Result<Self, QueryError> {
        check_languages(languages)?;
        self.languages = languages;
        self.index = None;
        self.own_index = OnceCell::new();
        self.hits = OnceCell::new();
        Ok(self)
    }

    /// The index's language sets, named as the index names them. An index built from other
    /// glyph data than the catalog's gives only its sets; their names are worked out again.
    pub fn with_language_index(mut self, index: &'a LanguageIndex) -> Self {
        self.languages = index.languages.as_slice();
        self.own_index = OnceCell::new();
        self.hits = OnceCell::new();
        self.index = std::ptr::eq(Arc::as_ptr(&index.data), self.env.data).then_some(index);
        self
    }

    /// The code points from `first` to `last` that the font has, each with the position of its glyph.
    fn coded(&self, first: u32, last: u32) -> &[(u32, usize)] {
        let all = self.by_code.get_or_init(|| {
            let glyphs = self.env.font.glyphs.iter().enumerate();
            let mut all: Vec<(u32, usize)> = glyphs.flat_map(|(i, g)| g.unicodes.iter().map(move |&c| (c, i))).collect();
            all.sort_unstable();
            all.dedup();
            all
        });
        let from = all.partition_point(|(c, _)| *c < first);
        let to = all.partition_point(|(c, _)| *c <= last);
        all.get(from..to).unwrap_or_default()
    }

    fn named(&self) -> &Named {
        match self.index {
            Some(index) => &index.named,
            None => self.own_index.get_or_init(|| Named::new(self.languages)),
        }
    }

    /// What the font has of the index's character `id`.
    fn hit(&self, id: usize) -> Option<&Hit> {
        let named = self.named();
        let cell = self.hits.get_or_init(|| named.cps.iter().map(|_| OnceCell::new()).collect()).get(id)?;
        Some(cell.get_or_init(|| {
            let name = named.name(id, self.env.data);
            let mut glyphs: Vec<usize> = named.cp(id).into_iter().flat_map(|cp| self.coded(cp, cp)).map(|(_, i)| *i).collect();
            if let Some(i) = self.env.font.glyphs.position(name)
                && !glyphs.contains(&i)
            {
                glyphs.push(i);
            }
            let drawn = if self.missing_by_name {
                self.is_drawn(name)
            } else {
                glyphs.iter().any(|&i| self.env.font.glyphs.as_arcs().get(i).is_some_and(|g| self.is_drawn(&g.name)))
            };
            Hit { drawn, glyphs }
        }))
    }

    /// How many glyphs one of the index's characters `ids` counts.
    fn count_ids(&self, ids: &[usize]) -> usize {
        let mut hit: Vec<usize> = ids.iter().filter_map(|&id| self.hit(id)).flat_map(|h| h.glyphs.iter().copied()).collect();
        hit.sort_unstable();
        hit.dedup();
        hit.len()
    }

    /// Sets the badge numbers of an entry expecting the index's characters `ids`.
    fn badge_ids(&self, item: &mut SidebarItem, ids: &[usize]) {
        if !ids.is_empty() {
            item.expected = Some(ids.len());
            item.present = Some(ids.iter().filter(|&&id| self.hit(id).is_some_and(|h| h.drawn)).count());
        }
    }

    pub fn with_groups(mut self, groups: &'a Groups) -> Self {
        self.groups = Some(groups);
        self
    }

    /// What the Languages section lists by choice: scripts (`latin`), languages and character sets (`latin/de`), and countries
    /// (`countries/TW`). A script with some languages or sets lists only them, else all its languages.
    pub fn with_visible_scripts(mut self, chosen: &[String]) -> Self {
        self.visible_scripts = chosen.iter().filter(|id| !id.contains('/')).cloned().collect();
        self.chosen = chosen.iter().filter_map(|id| id.split_once('/')).map(|(script, id)| (script.to_string(), id.to_string())).collect();
        self
    }

    /// The chosen languages and character sets there are, by script; the user can have removed a language since.
    fn chosen_by_script(&self) -> Vec<(&str, HashSet<&str>)> {
        let mut out: Vec<(&str, HashSet<&str>)> = Vec::new();
        if self.chosen.is_empty() {
            return out;
        }
        let languages: HashSet<(&str, &str)> = self.languages.iter().map(|l| (l.script.as_str(), l.id.as_str())).collect();
        for (script, id) in &self.chosen {
            if script == COUNTRIES || !languages.contains(&(script, id)) && character_set(script, id).is_none() {
                continue;
            }
            match out.iter_mut().find(|(own, _)| own == script) {
                Some((_, ids)) => {
                    ids.insert(id);
                }
                None => out.push((script, HashSet::from([id.as_str()]))),
            }
        }
        out
    }

    /// The chosen countries, in the order they were chosen in.
    fn chosen_countries(&self) -> impl Iterator<Item = &'static Country> {
        self.chosen.iter().filter(|(script, _)| script == COUNTRIES).filter_map(|(_, code)| country(code))
    }

    /// The place of each language in the list, by id.
    fn language_places(&self) -> HashMap<&'a str, usize> {
        self.languages.iter().enumerate().map(|(i, language)| (language.id.as_str(), i)).collect()
    }

    /// The characters of a country's languages, as the index's, each once. `places` is [`Catalog::language_places`].
    fn country_ids(&self, country: &Country, places: &HashMap<&str, usize>) -> Vec<usize> {
        let mut seen = HashSet::new();
        let sets = country.languages.iter().filter_map(|id| self.named().sets.get(*places.get(id.as_str())?));
        sets.flatten().copied().filter(|id| seen.insert(*id)).collect()
    }

    pub fn env(&self) -> &Env<'a> {
        &self.env
    }

    /// The scripts the Languages section lists: the chosen ones, those a chosen language or character set belongs to, then
    /// the others the font has glyphs for, alphabetically.
    pub fn shown_scripts(&self) -> Vec<String> {
        let mut out = self.visible_scripts.clone();
        for (script, _) in self.chosen_by_script() {
            if !out.iter().any(|own| own == script) {
                out.push(script.to_string());
            }
        }
        let used: BTreeSet<&str> = self.subjects.iter().filter_map(|s| s.props(&self.env).script.as_deref()).collect();
        let chosen: HashSet<String> = out.iter().cloned().collect();
        out.extend(used.into_iter().filter(|s| !chosen.contains(*s)).map(str::to_string));
        out
    }

    fn present(&self, e: &Expected) -> bool {
        self.env.font.glyph(&e.name).is_some() || (!self.missing_by_name && e.code_point.is_some_and(|c| !self.coded(c, c).is_empty()))
    }

    fn is_drawn(&self, name: &str) -> bool {
        self.drawn.get_or_init(|| glyphcraft_model::drawn::drawn_glyphs(self.env.font)).contains(name)
    }

    /// Whether the font has `e` drawn: what a *have* number counts.
    pub fn has_drawn(&self, e: &Expected) -> bool {
        let coded = || {
            let at = e.code_point.map(|c| self.coded(c, c)).unwrap_or_default();
            at.iter().any(|&(_, i)| self.env.font.glyphs.as_arcs().get(i).is_some_and(|g| self.is_drawn(&g.name)))
        };
        self.is_drawn(&e.name) || (!self.missing_by_name && coded())
    }

    /// How many of the characters an entry expects the font has drawn.
    pub fn drawn_count(&self, entry: &Entry) -> usize {
        let listed = self.listed(entry).unwrap_or_default();
        listed.iter().filter(|(expected, _)| self.has_drawn(expected)).count()
    }

    /// The font's glyphs for the characters an entry expects.
    pub fn glyphs_of(&self, entry: &Entry) -> Vec<String> {
        self.listed(entry).unwrap_or_default().into_iter().flat_map(|(_, names)| names).collect()
    }

    fn count(&self, m: &Member) -> usize {
        if let Member::Codes { codes, names } = m {
            return self.count_codes(codes.iter().copied(), names.iter().map(String::as_str));
        }
        self.subjects.iter().filter(|s| m.contains(s, &self.env)).count()
    }

    /// How many glyphs have one of `codes` or one of `names`.
    fn count_codes<'n>(&self, codes: impl Iterator<Item = u32>, names: impl Iterator<Item = &'n str>) -> usize {
        let mut hit: HashSet<usize> = HashSet::new();
        for c in codes {
            hit.extend(self.coded(c, c).iter().map(|(_, i)| *i));
        }
        hit.extend(names.filter_map(|n| self.env.font.glyphs.position(n)));
        hit.len()
    }

    /// The glyphs an entry expects that the font lacks; `None` when the entry does not know its
    /// full set.
    pub fn missing(&self, entry: &Entry) -> Option<Vec<Expected>> {
        if let Some(block) = entry.block {
            let have = self.block_present(block, &self.named_code_points());
            return Some(
                self.assigned(block)
                    .filter(|cp| !have.contains(cp))
                    .map(|cp| Expected { name: self.env.data.nice_name(cp), code_point: Some(cp) })
                    .collect(),
            );
        }
        entry.expected.as_ref().map(|v| v.iter().filter(|e| !self.present(e)).cloned().collect())
    }

    /// The characters an entry expects in their order, each with the names of the font's glyphs for it, which is none where
    /// the font lacks it; `None` when the entry does not know its full set.
    pub fn listed(&self, entry: &Entry) -> Option<Vec<(Expected, Vec<String>)>> {
        let expected: Vec<Expected> = match entry.block {
            Some(block) => self.assigned(block).map(|cp| Expected { name: self.env.data.nice_name(cp), code_point: Some(cp) }).collect(),
            None => entry.expected.clone()?,
        };
        let with_glyphs = |expected: Expected| {
            let mut at: Vec<usize> = self.env.font.glyphs.position(&expected.name).into_iter().collect();
            if !self.missing_by_name
                && let Some(cp) = expected.code_point
            {
                at.extend(self.coded(cp, cp).iter().map(|(_, i)| *i).filter(|i| !at.contains(i)).collect::<Vec<_>>());
            }
            let names = at.iter().filter_map(|&i| self.subjects.get(i)).map(|s| s.glyph.name.clone()).collect();
            (expected, names)
        };
        Some(expected.into_iter().map(with_glyphs).collect())
    }

    /// How many glyphs an entry expects; 0 when it does not know its full set.
    pub fn expected_count(&self, entry: &Entry) -> usize {
        match entry.block {
            Some(block) => self.assigned(block).count(),
            None => entry.expected.as_ref().map_or(0, Vec::len),
        }
    }

    // ── CJK blocks ──

    /// The block's assigned code points.
    fn assigned(&self, block: &'static Block) -> impl Iterator<Item = u32> {
        let data = self.env.data;
        (block.first..=block.last).filter(move |cp| data.is_assigned(*cp))
    }

    /// The code points the font has a glyph for that is named as the glyph data names them, each with the position of the
    /// glyph. It looks at the font's names, so no name is made for the code points of a block.
    fn named_code_points(&self) -> Vec<(u32, usize)> {
        let data = self.env.data;
        self.env
            .font
            .glyphs
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let name = g.name.as_str();
                let cp = parse_code_point_name(name).or_else(|| data.record(name).and_then(|r| r.unicode))?;
                (data.nice_name(cp) == name).then_some((cp, i))
            })
            .collect()
    }

    /// The block's assigned code points the font has a glyph for, by name or (unless missing is by name) code.
    fn block_present(&self, block: &'static Block, named: &[(u32, usize)]) -> HashSet<u32> {
        let by_code = self.coded(block.first, block.last).iter().map(|(cp, _)| *cp).filter(|_| !self.missing_by_name);
        named.iter().map(|(cp, _)| *cp).chain(by_code).filter(|cp| in_block(block, *cp) && self.env.data.is_assigned(*cp)).collect()
    }

    /// How many characters of the block the font has drawn.
    fn block_drawn(&self, block: &'static Block, named: &[(u32, usize)]) -> usize {
        let have = self.block_present(block, named);
        have.iter().filter(|&&cp| self.has_drawn(&Expected { name: self.env.data.nice_name(cp), code_point: Some(cp) })).count()
    }

    fn block_member(&self, block: &'static Block, named: &[(u32, usize)]) -> Member {
        let glyphs = named.iter().filter(|(cp, _)| in_block(block, *cp)).filter_map(|(_, i)| self.env.font.glyphs.as_arcs().get(*i));
        Member::Block { block, names: glyphs.map(|g| g.name.clone()).collect() }
    }

    /// How many glyphs [`Catalog::block_member`] contains.
    fn block_count(&self, block: &'static Block, named: &[(u32, usize)]) -> usize {
        let named = named.iter().filter(|(cp, _)| in_block(block, *cp));
        let mut hit: Vec<usize> = named.chain(self.coded(block.first, block.last)).map(|(_, i)| *i).collect();
        hit.sort_unstable();
        hit.dedup();
        hit.len()
    }

    fn block_items(&self) -> Vec<SidebarItem> {
        let named = self.named_code_points();
        CJK_BLOCKS
            .iter()
            .filter_map(|(id, name)| {
                let block = block_named(name)?;
                let expected = self.assigned(block).count();
                (expected > 0).then(|| SidebarItem {
                    path: vec!["languages".into(), "han".into(), (*id).into()],
                    label: block.name.into(),
                    kind: "block",
                    count: self.block_count(block, &named),
                    expected: Some(expected),
                    present: Some(self.block_drawn(block, &named)),
                    children: Vec::new(),
                    problem: None,
                    removable: false,
                })
            })
            .collect()
    }

    /// The names of the glyphs an entry contains, in glyph order.
    pub fn members(&self, entry: &Entry) -> Vec<String> {
        self.subjects.iter().filter(|s| entry.member.contains(s, &self.env)).map(|s| s.glyph.name.clone()).collect()
    }

    // ── Resolving paths ──

    pub fn resolve(&self, path: &[String]) -> Result<Entry, QueryError> {
        let Some((section, rest)) = path.split_first() else { return fail("the sidebar path is empty") };
        let entry = |section, member, expected| Entry { path: path.to_vec(), section, member, expected, block: None };
        match section.as_str() {
            "all" if rest.is_empty() => Ok(entry(Section::All, Member::Everything, None)),
            "categories" => {
                let (member, expected) = self.category(rest)?;
                Ok(entry(Section::Categories, member, expected))
            }
            "languages" => {
                if let [script, id] = rest
                    && script == "han"
                    && let Some(block) = CJK_BLOCKS.iter().find(|(b, _)| b == id).and_then(|(_, name)| block_named(name))
                {
                    let member = self.block_member(block, &self.named_code_points());
                    return Ok(Entry { block: Some(block), ..entry(Section::Languages, member, None) });
                }
                let (member, expected) = self.language(rest)?;
                Ok(entry(Section::Languages, member, expected))
            }
            FILTERS | FONT_FILTERS => {
                let f = filter_at(self.filters_in(section).unwrap_or_default(), rest)?;
                let expected = match f {
                    Filter::List { glyphs, .. } => Some(glyphs.iter().map(|n| Expected { name: n.clone(), code_point: None }).collect()),
                    _ => None,
                };
                Ok(entry(Section::Filters, filter_member(f)?, expected))
            }
            "fileFilters" => {
                let (member, expected) = self.file_filter(rest)?;
                Ok(entry(Section::Filters, member, expected))
            }
            _ => fail(format!(
                "`{}`: a sidebar path starts with all, categories, languages, filters, fontFilters or fileFilters",
                short(&path.join("/"))
            )),
        }
    }

    /// A file's title stands for the union of its filters.
    fn file_filter(&self, rest: &[String]) -> Result<(Member, Option<Vec<Expected>>), QueryError> {
        let missing = || QueryError(format!("there is no filter `fileFilters/{}`", short(&rest.join("/"))));
        let (title, rest_of) = rest.split_first().ok_or_else(missing)?;
        let file = self.filter_files.iter().find(|f| &f.title == title).ok_or_else(missing)?;
        match rest_of {
            [] => Ok((Member::Union(file.filters.iter().map(file_member).collect()), None)),
            [name] => {
                let filter = file.filters.iter().find(|f| &f.name == name).ok_or_else(missing)?;
                Ok((file_member(filter), file_expected(filter)))
            }
            _ => Err(missing()),
        }
    }

    fn category(&self, rest: &[String]) -> Result<(Member, Option<Vec<Expected>>), QueryError> {
        let (cat, child) = match rest {
            [cat] => (cat.as_str(), None),
            [cat, child] => (cat.as_str(), Some(child.as_str())),
            _ => ("", None),
        };
        if Category::parse(cat).is_some() && rest.len() <= 2 {
            if let Some(child) = child
                && SubCategory::parse(child).is_none()
                && !CASE_GROUPS.iter().any(|(l, _)| *l == child)
            {
                return fail(format!("`{}` is not a subcategory or case group of `{cat}`", short(child)));
            }
            let value = match child {
                Some(c) => format!("{cat}/{c}"),
                None => cat.to_string(),
            };
            return Ok((Member::Pred(category_expr(&value)?), self.category_expected(cat, child)));
        }
        match self.groups {
            Some(g) => group_lookup(&g.categories, rest, |n| Category::parse(n).is_some()),
            None => fail(format!("there is no category `{}`", short(&rest.join("/")))),
        }
    }

    fn language(&self, rest: &[String]) -> Result<(Member, Option<Vec<Expected>>), QueryError> {
        if let Some(g) = self.groups
            && !g.languages.is_empty()
        {
            let shown = self.shown_scripts();
            let built_in = |n: &str| shown.iter().any(|s| s == n);
            if rest.first().is_some_and(|n| path_names(&g.languages, built_in).contains(n)) {
                return group_lookup(&g.languages, rest, built_in);
            }
        }
        match rest {
            [script] => {
                // A glyph may store any text as its script, and the sidebar lists it.
                let used = self.subjects.iter().any(|s| s.props(&self.env).script.as_deref() == Some(script.as_str()));
                let script = if used { script.clone() } else { check_script_id(script, self.env.data)? };
                let of_script = Member::Pred(Expr::Test(Test::new(Attr::Script, Op::Eq, Literal::Str(script.clone()))?));
                let expected = self.script_expected(&script);
                // What the badge counts is listed too: a script's characters take in ones other scripts share.
                let member = match &expected {
                    Some(expected) => Member::Union(vec![of_script, Member::of_expected(expected)]),
                    None => of_script,
                };
                Ok((member, expected))
            }
            [script, code] if script == COUNTRIES => {
                let Some(country) = country(code) else { return fail(format!("there is no country `{}`", short(code))) };
                let ids = self.country_ids(country, &self.language_places());
                let expected: Vec<Expected> = ids.into_iter().map(|id| self.named().expected(id, self.env.data)).collect();
                Ok((Member::of_expected(&expected), Some(expected)))
            }
            [script, id] => {
                let found = self.languages.iter().enumerate().find(|(_, l)| &l.script == script && &l.id == id);
                let Some((i, set)) = found else {
                    if let Some(set) = character_set(script, id) {
                        let expected = self.set_expected(set);
                        return Ok((Member::of_expected(&expected), Some(expected)));
                    }
                    return fail(format!("there is no language `{}` under `{}`", short(id), short(script)));
                };
                let named = self.named();
                let expected: Vec<Expected> =
                    named.sets.get(i).map(|ids| ids.iter().map(|&id| named.expected(id, self.env.data)).collect()).unwrap_or_default();
                let codes = set.characters.iter().copied().collect();
                let names = expected.iter().map(|e| e.name.clone()).collect();
                Ok((Member::Codes { codes, names }, Some(expected)))
            }
            _ => fail(format!("there is no language entry `{}`", short(&rest.join("/")))),
        }
    }

    /// The glyphs a character set holds, named as the glyph data names their characters.
    fn set_expected(&self, set: &GlyphSet) -> Vec<Expected> {
        let name = |glyph: &SetGlyph| glyph.code_point.map_or_else(|| glyph.name.clone(), |cp| self.env.data.nice_name(cp));
        let mut seen = HashSet::new();
        let glyphs = set.glyphs.iter().map(|glyph| Expected { name: name(glyph), code_point: glyph.code_point });
        glyphs.filter(|expected| seen.insert(expected.name.clone())).collect()
    }

    fn script_expected(&self, script: &str) -> Option<Vec<Expected>> {
        let named = self.named();
        let chosen = self.chosen_by_script().into_iter().find(|(own, _)| *own == script);
        let (ids, sets) = match chosen {
            Some((_, chosen)) => self.wanted(script, &chosen),
            None => (named.scripts.get(script)?.clone(), Vec::new()),
        };
        let mut out: Vec<Expected> = ids.iter().map(|&id| named.expected(id, self.env.data)).collect();
        out.extend(sets);
        Some(out)
    }

    /// What the chosen languages and character sets of `script` need: the languages' characters, as the index's, and the
    /// glyphs the sets add to those.
    fn wanted(&self, script: &str, chosen: &HashSet<&str>) -> (Vec<usize>, Vec<Expected>) {
        let named = self.named();
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        for (set, own) in self.languages.iter().zip(&named.sets) {
            if set.script == script && chosen.contains(set.id.as_str()) {
                ids.extend(own.iter().copied().filter(|&id| seen.insert(id)));
            }
        }
        let sets = builtin().map(|data| data.glyph_sets.as_slice()).unwrap_or_default();
        let mut sets = sets.iter().filter(|set| set.script == script && chosen.contains(set.id.as_str())).peekable();
        let mut extra = Vec::new();
        if sets.peek().is_some() {
            let mut names: HashSet<String> = ids.iter().map(|&id| named.name(id, self.env.data).to_string()).collect();
            for set in sets {
                extra.extend(self.set_expected(set).into_iter().filter(|expected| names.insert(expected.name.clone())));
            }
        }
        (ids, extra)
    }

    /// What the languages of the font need, each once: of the listed scripts, the chosen languages and sets, or all languages
    /// of a script none is chosen for; and the languages of the chosen countries.
    fn counted(&self) -> (Vec<usize>, Vec<Expected>) {
        let shown = self.shown_scripts();
        let chosen: HashMap<&str, HashSet<&str>> = self.chosen_by_script().into_iter().collect();
        let named = self.named();
        let mut seen = vec![false; named.cps.len()];
        let (mut ids, mut extra) = (Vec::new(), Vec::new());
        let mut add = |own: Vec<usize>| {
            for id in own {
                if let Some(s) = seen.get_mut(id)
                    && !*s
                {
                    *s = true;
                    ids.push(id);
                }
            }
        };
        for script in &shown {
            let (own, sets) = match chosen.get(script.as_str()) {
                Some(chosen) => self.wanted(script, chosen),
                None => (named.scripts.get(script).cloned().unwrap_or_default(), Vec::new()),
            };
            add(own);
            extra.extend(sets);
        }
        let mut countries = self.chosen_countries().peekable();
        if countries.peek().is_some() {
            let places = self.language_places();
            countries.for_each(|country| add(self.country_ids(country, &places)));
        }
        let mut names: HashSet<String> = HashSet::new();
        if !extra.is_empty() {
            names.extend(ids.iter().map(|&id| named.name(id, self.env.data).to_string()));
            extra.retain(|expected| names.insert(expected.name.clone()));
        }
        (ids, extra)
    }

    /// The category, subcategory and case the glyph data gives the glyph of a set.
    fn class_of(&self, expected: &Expected) -> DataClass {
        let codes: Vec<u32> = expected.code_point.into_iter().collect();
        let p = data_props(&expected.name, &codes, self.env.data, false);
        (p.category.value, p.sub_category.value, p.case.value)
    }

    /// A category entry's expected glyphs: those the languages of the font need that belong to it. `None` without
    /// language data.
    fn category_expected(&self, cat: &str, child: Option<&str>) -> Option<Vec<Expected>> {
        let named = self.named();
        let belongs = |(c, sub, case): &DataClass| {
            c.as_deref() == Some(cat) && child.is_none_or(|ch| child_labels(sub.as_deref(), case.as_deref()).any(|l| l == ch))
        };
        let (ids, extra) = self.counted();
        let mut out: Vec<Expected> =
            ids.into_iter().filter(|&id| named.class(id, self.env.data).is_some_and(belongs)).map(|id| named.expected(id, self.env.data)).collect();
        out.extend(extra.into_iter().filter(|expected| belongs(&self.class_of(expected))));
        if out.is_empty() { None } else { Some(out) }
    }

    // ── Selecting ──

    /// Whether [`Catalog::select`] gives these entries in a list filter's order instead of glyph order.
    pub fn keeps_list_order(&self, entries: &[Vec<String>]) -> bool {
        entries.iter().any(|path| match path.split_first() {
            Some((section, _)) if section == "fileFilters" => matches!(self.resolve(path), Ok(Entry { member: Member::Names { .. }, .. })),
            Some((section, rest)) => self.filters_in(section).is_some_and(|own| matches!(filter_at(own, rest), Ok(Filter::List { .. }))),
            None => false,
        })
    }

    /// The names of the glyphs a selection shows, in glyph order, or in list order when a list
    /// filter is selected.
    pub fn select(&self, selection: &Selection) -> Result<Vec<String>, QueryError> {
        if selection.entries.len() > MAX_ENTRIES {
            return fail(format!("at most {MAX_ENTRIES} sidebar entries can be selected at once"));
        }
        let (mut categories, mut languages, mut filters) = (Vec::new(), Vec::new(), Vec::new());
        let mut order: Option<Vec<String>> = None;
        for path in &selection.entries {
            let entry = self.resolve(path)?;
            match entry.section {
                Section::All => {}
                Section::Categories => categories.push(entry.member),
                Section::Languages => languages.push(entry.member),
                Section::Filters => {
                    if order.is_none()
                        && let Member::Names { order: list, .. } = &entry.member
                    {
                        order = Some(list.clone());
                    }
                    filters.push(entry.member);
                }
            }
        }
        let mut parts = Vec::new();
        if !categories.is_empty() {
            parts.push(Member::Union(categories));
        }
        if !languages.is_empty() {
            parts.push(Member::Union(languages));
        }
        if !filters.is_empty() {
            parts.push(Member::Intersect(filters));
        }
        if let Some(rules) = &selection.rules {
            parts.push(Member::Pred(rules.clone()));
        }
        let all = Member::Intersect(parts);
        let shown: Vec<&Subject> = self
            .subjects
            .iter()
            .filter(|s| all.contains(s, &self.env) && selection.search.as_ref().is_none_or(|m| m.matches_in(s.glyph, self.env.font)))
            .collect();
        Ok(match order {
            Some(list) => {
                let names: HashSet<&str> = shown.iter().map(|s| s.glyph.name.as_str()).collect();
                list.into_iter().filter(|n| names.contains(n.as_str())).collect()
            }
            None => shown.iter().map(|s| s.glyph.name.clone()).collect(),
        })
    }

    // ── Listing ──

    /// Every sidebar entry with its count and badge numbers: All, then the Categories, Languages
    /// and Filters sections.
    pub fn sidebar(&self) -> Vec<SidebarItem> {
        let item = |path: Vec<String>, label: String, kind: &'static str, count: usize| SidebarItem {
            path,
            label,
            kind,
            count,
            expected: None,
            present: None,
            children: Vec::new(),
            problem: None,
            removable: false,
        };
        let total = self.subjects.len();
        let mut categories = item(vec!["categories".into()], "Categories".into(), "section", total);
        categories.children = self.category_items();
        if let Some(g) = self.groups {
            let names = path_names(&g.categories, |n| Category::parse(n).is_some());
            categories.children.extend(g.categories.iter().zip(names).map(|(e, n)| self.group_item(e, n, vec!["categories".into()])));
        }
        let mut languages = item(vec!["languages".into()], "Glyph Sets".into(), "section", total);
        languages.children = self.script_items();
        languages.children.extend(self.country_items());
        if let Some(g) = self.groups {
            let shown = self.shown_scripts();
            let names = path_names(&g.languages, |n| shown.iter().any(|s| s == n));
            languages.children.extend(g.languages.iter().zip(names).map(|(e, n)| self.group_item(e, n, vec!["languages".into()])));
        }
        let mut filters = item(vec![FILTERS.into()], "Filters".into(), "section", total);
        let kept = [(FILTERS, self.filters), (FONT_FILTERS, self.font_filters)];
        filters.children = kept.iter().flat_map(|(at, own)| own.iter().map(|f| self.filter_item(f, vec![(*at).into()]))).collect();
        let mut out = vec![item(vec!["all".into()], "All".into(), "all", total), categories, languages, filters];
        out.extend(self.filter_files.iter().map(|f| {
            let path = vec!["fileFilters".to_string(), f.title.clone()];
            let mut section = item(path.clone(), f.title.clone(), "section", total);
            section.children = f.filters.iter().map(|c| self.file_item(c, path.clone())).collect();
            section
        }));
        out
    }

    fn file_item(&self, f: &FileFilter, parent: Vec<String>) -> SidebarItem {
        let mut path = parent;
        path.push(f.name.clone());
        let (kind, problem) = match &f.rule {
            FileRule::Predicate(_) => ("smart", None),
            FileRule::List(_) => ("list", None),
            FileRule::Unreadable(e) => ("smart", Some(e.clone())),
        };
        let mut it = SidebarItem {
            path,
            label: f.name.clone(),
            kind,
            count: self.count(&file_member(f)),
            expected: None,
            present: None,
            children: Vec::new(),
            problem,
            removable: false,
        };
        self.badge(&mut it, file_expected(f).iter().flatten());
        it
    }

    fn badge<'e>(&self, item: &mut SidebarItem, expected: impl IntoIterator<Item = &'e Expected>) {
        let (mut all, mut present) = (0, 0);
        for e in expected {
            all += 1;
            if self.has_drawn(e) {
                present += 1;
            }
        }
        if all > 0 {
            item.expected = Some(all);
            item.present = Some(present);
        }
    }

    fn category_items(&self) -> Vec<SidebarItem> {
        // A font has a handful of categories and labels: short lists beat hashing every glyph's.
        // A glyph may store any text for either; only the ones listed below are counted, so the
        // lists stay short.
        let mut counts: Vec<CategoryCount> = Vec::new();
        for s in &self.subjects {
            let p = s.props(&self.env);
            let cat = p.category.as_deref().filter(|c| Category::parse(c).is_some()).unwrap_or(Category::Other.as_str());
            let at = match counts.iter().position(|(c, ..)| *c == cat) {
                Some(at) => at,
                None => {
                    counts.push((cat, 0, Vec::new()));
                    counts.len() - 1
                }
            };
            let Some((_, n, children)) = counts.get_mut(at) else { continue };
            *n += 1;
            let sub = p.sub_category.as_deref().filter(|s| SubCategory::parse(s).is_some() || CASE_GROUPS.iter().any(|(l, _)| l == s));
            for label in child_labels(sub, p.case.as_deref()) {
                match children.iter_mut().find(|(l, _)| *l == label) {
                    Some((_, n)) => *n += 1,
                    None => children.push((label, 1)),
                }
            }
        }
        let count_of = |cat: &str, label: Option<&str>| -> usize {
            let Some((_, n, children)) = counts.iter().find(|(c, ..)| *c == cat) else { return 0 };
            match label {
                None => *n,
                Some(label) => children.iter().find(|(l, _)| *l == label).map_or(0, |(_, n)| *n),
            }
        };
        let named = self.named();
        let (ids, extra) = self.counted();
        let classes: Vec<DataClass> = extra.iter().map(|e| self.class_of(e)).collect();
        let pool = ids.iter().filter_map(|&id| Some((named.expected(id, self.env.data), named.class(id, self.env.data)?)));
        let pool: Vec<(Expected, &DataClass)> = pool.chain(extra.into_iter().zip(&classes)).collect();
        let mut expected: HashMap<&str, Vec<&Expected>> = HashMap::new();
        let mut child_expected: HashMap<(&str, &str), Vec<&Expected>> = HashMap::new();
        for (glyph, (cat, sub, case)) in &pool {
            let Some(cat) = cat.as_deref() else { continue };
            expected.entry(cat).or_default().push(glyph);
            for label in child_labels(sub.as_deref(), case.as_deref()) {
                child_expected.entry((cat, label)).or_default().push(glyph);
            }
        }
        let labels: Vec<&str> = CASE_GROUPS
            .iter()
            .map(|(l, _)| *l)
            .chain(SubCategory::ALL.iter().map(|s| s.as_str()).filter(|s| !CASE_GROUPS.iter().any(|(l, _)| l == s)))
            .collect();
        let mut out = Vec::new();
        for cat in Category::ALL.iter().map(|c| c.as_str()) {
            let n = count_of(cat, None);
            let exp = expected.get(cat);
            if n == 0 && exp.is_none() {
                continue;
            }
            let mut it = SidebarItem {
                path: vec!["categories".into(), cat.into()],
                label: cat.into(),
                kind: "category",
                count: n,
                expected: None,
                present: None,
                children: Vec::new(),
                problem: None,
                removable: false,
            };
            self.badge(&mut it, exp.into_iter().flatten().copied());
            for label in &labels {
                let key = (cat, *label);
                let n = count_of(cat, Some(*label));
                let exp = child_expected.get(&key);
                if n == 0 && exp.is_none() {
                    continue;
                }
                let kind = if CASE_GROUPS.iter().any(|(l, _)| l == label) { "case" } else { "subcategory" };
                let mut child = SidebarItem {
                    path: vec!["categories".into(), cat.into(), (*label).into()],
                    label: (*label).into(),
                    kind,
                    count: n,
                    expected: None,
                    present: None,
                    children: Vec::new(),
                    problem: None,
                    removable: false,
                };
                self.badge(&mut child, exp.into_iter().flatten().copied());
                it.children.push(child);
            }
            out.push(it);
        }
        out
    }

    fn script_items(&self) -> Vec<SidebarItem> {
        let mut count: HashMap<&str, usize> = HashMap::new();
        for s in &self.subjects {
            if let Some(script) = s.props(&self.env).script.as_deref() {
                *count.entry(script).or_default() += 1;
            }
        }
        let chosen: HashMap<&str, HashSet<&str>> = self.chosen_by_script().into_iter().collect();
        self.shown_scripts()
            .into_iter()
            .map(|script| {
                let chosen = chosen.get(script.as_str());
                let count = count.get(script.as_str()).copied().unwrap_or(0);
                let mut it = SidebarItem {
                    path: vec!["languages".into(), script.clone()],
                    label: self.env.data.script_display_name(&script),
                    kind: "script",
                    count,
                    expected: None,
                    present: None,
                    children: Vec::new(),
                    problem: None,
                    removable: count == 0 && chosen.is_none() && self.visible_scripts.contains(&script),
                };
                let named = self.named();
                match chosen {
                    Some(_) => self.badge(&mut it, &self.script_expected(&script).unwrap_or_default()),
                    None => self.badge_ids(&mut it, named.scripts.get(&script).map_or(&[], Vec::as_slice)),
                }
                for (set, ids) in self.languages.iter().zip(&named.sets).filter(|(l, _)| l.script == script) {
                    if chosen.is_some_and(|ids| !ids.contains(set.id.as_str())) {
                        continue;
                    }
                    let mut child = SidebarItem {
                        path: vec!["languages".into(), script.clone(), set.id.clone()],
                        label: set.name.clone(),
                        kind: "language",
                        count: self.count_ids(ids),
                        expected: None,
                        present: None,
                        children: Vec::new(),
                        problem: None,
                        removable: chosen.is_some(),
                    };
                    self.badge_ids(&mut child, ids);
                    it.children.push(child);
                }
                let sets = builtin().map(|data| data.glyph_sets.as_slice()).unwrap_or_default();
                // The strokes and the components stand first, chosen or not.
                let parts = |id: &str| [STROKES_SET, COMPONENTS_SET, LETTERS_SET].iter().position(|own| *own == id);
                let mut first = 0;
                for set in sets
                    .iter()
                    .filter(|set| set.script == script && (parts(&set.id).is_some() || chosen.is_some_and(|ids| ids.contains(set.id.as_str()))))
                {
                    let expected = self.set_expected(set);
                    let mut child = SidebarItem {
                        path: vec!["languages".into(), script.clone(), set.id.clone()],
                        label: set.name.clone(),
                        kind: "set",
                        count: self.count(&Member::of_expected(&expected)),
                        expected: None,
                        present: None,
                        children: Vec::new(),
                        problem: None,
                        removable: chosen.is_some() && parts(&set.id).is_none(),
                    };
                    self.badge(&mut child, &expected);
                    if parts(&set.id).is_some() {
                        it.children.insert(first, child);
                        first += 1;
                    } else {
                        it.children.push(child);
                    }
                }
                if script == "han" {
                    it.children.extend(self.block_items());
                }
                it
            })
            .collect()
    }

    fn country_items(&self) -> Vec<SidebarItem> {
        let mut countries = self.chosen_countries().peekable();
        if countries.peek().is_none() {
            return Vec::new();
        }
        let places = self.language_places();
        countries
            .map(|country| {
                let ids = self.country_ids(country, &places);
                let mut item = SidebarItem {
                    path: vec!["languages".into(), COUNTRIES.into(), country.code.into()],
                    label: country.name.into(),
                    kind: "country",
                    count: self.count_ids(&ids),
                    expected: None,
                    present: None,
                    children: Vec::new(),
                    problem: None,
                    removable: true,
                };
                self.badge_ids(&mut item, &ids);
                item
            })
            .collect()
    }

    fn group_item(&self, e: &GroupEntry, segment: String, parent: Vec<String>) -> SidebarItem {
        let mut path = parent;
        path.push(segment);
        let (member, expected) = group_member(e);
        let mut it = SidebarItem {
            path: path.clone(),
            label: e.name.clone(),
            kind: "group",
            count: self.count(&member),
            expected: None,
            present: None,
            children: Vec::new(),
            problem: None,
            removable: false,
        };
        self.badge(&mut it, expected.iter().flatten());
        let names = path_names(&e.children, |_| false);
        it.children = e.children.iter().zip(names).map(|(c, n)| self.group_item(c, n, path.clone())).collect();
        it
    }

    fn filter_item(&self, f: &Filter, parent: Vec<String>) -> SidebarItem {
        let mut path = parent;
        path.push(f.name().to_string());
        let mut it = SidebarItem {
            path: path.clone(),
            label: f.name().to_string(),
            kind: f.kind(),
            count: 0,
            expected: None,
            present: None,
            children: Vec::new(),
            problem: None,
            removable: false,
        };
        match filter_member(f) {
            Ok(m) => it.count = self.count(&m),
            Err(e) => it.problem = Some(e.0),
        }
        match f {
            Filter::List { glyphs, .. } => {
                let expected: Vec<Expected> = glyphs.iter().map(|n| Expected { name: n.clone(), code_point: None }).collect();
                self.badge(&mut it, &expected);
            }
            Filter::Folder { children, .. } => it.children = children.iter().map(|c| self.filter_item(c, path.clone())).collect(),
            Filter::Smart { .. } => {}
        }
        it
    }
}

fn in_block(block: &Block, cp: u32) -> bool {
    (block.first..=block.last).contains(&cp)
}

fn filter_member(f: &Filter) -> Result<Member, QueryError> {
    Ok(match f {
        Filter::Smart { rules, .. } => Member::Pred(rules.compile()?),
        Filter::List { glyphs, .. } => Member::names(glyphs),
        Filter::Folder { children, .. } => Member::Union(children.iter().map(filter_member).collect::<Result<_, _>>()?),
    })
}

fn file_member(f: &FileFilter) -> Member {
    match &f.rule {
        FileRule::Predicate(e) => Member::Pred(e.clone()),
        FileRule::List(names) => Member::names(names),
        FileRule::Unreadable(_) => Member::Union(Vec::new()),
    }
}

fn file_expected(f: &FileFilter) -> Option<Vec<Expected>> {
    match &f.rule {
        FileRule::List(names) => Some(names.iter().map(|n| Expected { name: n.clone(), code_point: None }).collect()),
        _ => None,
    }
}

fn group_member(e: &GroupEntry) -> (Member, Option<Vec<Expected>>) {
    match &e.rule {
        GroupRule::Script(s) => match Test::new(Attr::Script, Op::Eq, Literal::Str(s.clone())) {
            Ok(t) => (Member::Pred(Expr::Test(t)), None),
            Err(_) => (Member::Pred(Expr::Any(Vec::new())), None),
        },
        GroupRule::Predicate(p) => (Member::Pred(p.clone()), None),
        GroupRule::List(names) => (Member::names(names), Some(names.iter().map(|n| Expected { name: n.clone(), code_point: None }).collect())),
        GroupRule::None => (Member::Union(e.children.iter().map(|c| group_member(c).0).collect()), None),
    }
}

/// The path segment of each group entry of one row, unique on the row: its name, or `name 2`,
/// `name 3`… when an entry before it, or a built-in one, answers to the name. The name is cut
/// short where the number would not fit a path part.
fn path_names(entries: &[GroupEntry], built_in: impl Fn(&str) -> bool) -> Vec<String> {
    // A name some entry has is never given to another as its numbered form.
    let mut used: HashSet<String> = entries.iter().map(|e| e.name.clone()).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut next: HashMap<&str, usize> = HashMap::new();
    entries
        .iter()
        .map(|e| {
            let name = e.name.as_str();
            if seen.insert(name) && !built_in(name) {
                return e.name.clone();
            }
            let number = next.entry(name).or_insert(2);
            loop {
                let suffix = format!(" {number}");
                *number += 1;
                let mut end = name.len().min(MAX_FILTER_NAME_BYTES.saturating_sub(suffix.len()));
                while !name.is_char_boundary(end) {
                    end -= 1;
                }
                let segment = format!("{}{suffix}", name.get(..end).unwrap_or_default());
                if !built_in(&segment) && used.insert(segment.clone()) {
                    return segment;
                }
            }
        })
        .collect()
}

fn group_lookup(entries: &[GroupEntry], path: &[String], built_in: impl Fn(&str) -> bool) -> Result<(Member, Option<Vec<Expected>>), QueryError> {
    let mut level = entries;
    let mut found = None;
    for (depth, segment) in path.iter().enumerate() {
        // Built-in entries stand only beside the top row of groups.
        let names = path_names(level, |n| depth == 0 && built_in(n));
        let Some(e) = names.iter().position(|n| n == segment).and_then(|i| level.get(i)) else {
            return fail(format!("there is no sidebar entry `{}`", short(&path.join("/"))));
        };
        level = &e.children;
        found = Some(e);
    }
    match found {
        Some(e) => Ok(group_member(e)),
        None => fail("the sidebar path is empty"),
    }
}
