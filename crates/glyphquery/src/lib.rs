//! Which glyphs Font View shows (L2): the search field, smart-filter rule trees, the glyph
//! predicate language of the Custom rule and of feature-code tokens, list filters and folders,
//! the sidebar's entries and how a selection of them combines, and the glyphs an entry expects
//! that the font lacks (`docs/spec/05-font-view.md` § 6, `docs/spec/12-feature-code.md` § 3).
//!
//! Everything here reads a font and the glyph data and changes nothing. Rule trees, predicates,
//! search terms, filter trees and `Groups*.plist` files are untrusted input: each is read within
//! the limits below and fails with a [`QueryError`], never a panic.
#![forbid(unsafe_code)]

mod classes;
mod filter_file;
mod filters;
mod hints;
pub mod predicate;
mod replace;
mod rule_edit;
mod rules;
mod search;
mod sidebar;
#[cfg(test)]
mod tests;

use std::cell::OnceCell;
use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use glyphcraft_components::AnchorCache;
use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, GlyphProps, Layer, PropsCache, glyph_props, keeps_alternates, side_group};

pub use classes::{ClassMembers, ClassResolver, MAX_CLASS_BYTES, MAX_CLASS_DEPTH, MAX_CLASS_GLYPH_TESTS, MAX_CLASS_MEMBERS, feature_classes};
pub use filter_file::{FileFilter, FileRule, FilterFile, MAX_FILTER_FILE_BYTES, parse_filter_file};
pub use filters::{
    Filter, INCOMPATIBLE_MASTERS_FILTER, add_filter, check_filter_name, default_filters, filter_at, list_names, move_filter, name_list_characters,
    remove_filter, rename_filter, replace_filter, validate_filters,
};
pub use predicate::{Attr, Expr, LayerAttr, Literal, Op, Pattern, Test, ascii_classes, parse_predicate};
pub use replace::Replacement;
pub use rule_edit::{RuleEdit, apply_rule_edit};
pub use rules::{GroupKind, Property, Rule, RuleNode, RuleOp, RuleTree, RuleValue};
pub use search::{Matcher, Search, SearchField, closeness, exact_glyph, hex_code_point};
pub use sidebar::{
    COUNTRIES, Catalog, DEFAULT_VISIBLE_SCRIPTS, Entry, Expected, FONT_FILTERS, GroupEntry, GroupRule, Groups, LanguageIndex, LanguageSet, Offered,
    OfferedKind, Section, Selection, SidebarItem, character_set, check_script_id, parse_groups, parse_path,
};

/// Longest predicate text accepted, in bytes.
pub const MAX_PREDICATE_BYTES: usize = 16 * 1024;
/// Deepest nesting of parentheses and `NOT` in a predicate.
pub const MAX_PREDICATE_DEPTH: usize = 64;
/// Most tokens in one predicate.
pub const MAX_PREDICATE_TOKENS: usize = 4096;
/// Longest regular expression accepted, in bytes.
pub const MAX_PATTERN_BYTES: usize = 1024;
/// Largest compiled regular expression, in bytes (the `regex` crate's size limits).
pub const REGEX_SIZE_LIMIT: usize = 1 << 20;
/// Deepest nesting of groups and repetitions in a regular expression.
pub const MAX_REGEX_NESTING: u32 = 64;
/// Longest search term, in bytes.
pub const MAX_SEARCH_BYTES: usize = 1024;
/// Longest text value of a rule (a name, tag or script to compare with), in bytes.
pub const MAX_VALUE_BYTES: usize = 1024;
/// Most rules in one rule tree, groups included.
pub const MAX_RULES: usize = 512;
/// Deepest nesting of rule groups.
pub const MAX_GROUP_DEPTH: usize = 16;
/// Most filters and folders in the Filters section.
pub const MAX_FILTERS: usize = 1024;
/// Deepest nesting of filter folders.
pub const MAX_FOLDER_DEPTH: usize = 8;
/// Longest filter or folder name, in bytes.
pub const MAX_FILTER_NAME_BYTES: usize = 256;
/// Most names in one list filter.
pub const MAX_LIST_NAMES: usize = 20_000;
/// Most segments in a sidebar path.
pub const MAX_PATH_SEGMENTS: usize = 16;
/// Most sidebar entries one query selects.
pub const MAX_ENTRIES: usize = 256;
/// Most language entries a caller may pass in.
pub const MAX_LANGUAGES: usize = 4096;
/// Most characters one language entry may require.
pub const MAX_LANGUAGE_CHARACTERS: usize = 65_536;
/// Most scripts, languages and character sets the Languages section may list by choice.
pub const MAX_VISIBLE_SCRIPTS: usize = 256;
/// Largest `Groups*.plist` file read, in bytes.
pub const MAX_GROUPS_BYTES: usize = 4 << 20;
/// Most entries, at all levels, one `Groups*.plist` file may define.
pub const MAX_GROUP_ENTRIES: usize = 4096;
/// Deepest nesting of `subGroup` lists in a `Groups*.plist` file.
pub const MAX_GROUP_NESTING: usize = 8;

/// Why a query, rule, predicate, filter or path was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryError(pub String);

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for QueryError {}

pub(crate) fn fail<T>(message: impl Into<String>) -> Result<T, QueryError> {
    Err(QueryError(message.into()))
}

/// At most 64 characters of untrusted text, for messages.
pub(crate) fn short(text: &str) -> String {
    let mut out: String = text.chars().take(64).collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

/// What a query is evaluated against: the font, the glyph data, and the master whose layers the
/// layer rules read (Font View's master). The two count rules read the first master instead.
pub struct Env<'a> {
    pub font: &'a Font,
    pub data: &'a GlyphData,
    master: Option<&'a str>,
    first_master: Option<&'a str>,
    keep_alternates: bool,
    /// The classes `name in class(X)` reads: given by the caller, or else the font's feature
    /// classes, read when a predicate first asks.
    classes: Option<ClassMembers>,
    font_classes: OnceLock<ClassMembers>,
    /// The sides of the kerning pairs, read when a predicate first asks.
    kerned: OnceLock<Kerned<'a>>,
    props: Option<&'a PropsCache>,
    out_of_sync: Option<&'a HashSet<String>>,
    invalid_keys: Option<&'a HashSet<String>>,
    incompatible: Option<&'a HashSet<String>>,
    anchors: Option<&'a ShownAnchors>,
    /// The anchors and categories that automatic alignment was asked about.
    aligning: Mutex<AnchorCache>,
}

/// The anchors of the shown master's glyphs, by glyph name: `(name, x, y)`.
pub type ShownAnchors = std::collections::HashMap<String, Vec<(String, f64, f64)>>;

/// What the horizontal kerning names: glyphs, and groups by the side of the glyph that faces the pair.
#[derive(Default)]
struct Kerned<'a> {
    glyphs: HashSet<&'a str>,
    right_groups: HashSet<&'a str>,
    left_groups: HashSet<&'a str>,
}

impl<'a> Kerned<'a> {
    fn of(font: &'a Font) -> Kerned<'a> {
        let mut out = Kerned::default();
        for (table, rtl) in [(&font.kerning.ltr, false), (&font.kerning.rtl, true)] {
            for first in table.0.iter().flat_map(|master| &master.firsts).filter(|f| !f.seconds.is_empty()) {
                // The first glyph of a right-to-left pair stands on the right, so its left side faces the pair.
                let (firsts, seconds) =
                    if rtl { (&mut out.left_groups, &mut out.right_groups) } else { (&mut out.right_groups, &mut out.left_groups) };
                match side_group(&first.first) {
                    Some(group) => firsts.insert(group),
                    None => out.glyphs.insert(first.first.as_str()),
                };
                for (second, _) in &first.seconds {
                    match side_group(second) {
                        Some(group) => seconds.insert(group),
                        None => out.glyphs.insert(second.as_str()),
                    };
                }
            }
        }
        out
    }
}

impl<'a> Env<'a> {
    /// `master` is the shown master's id; `None` means the first master.
    pub fn new(font: &'a Font, data: &'a GlyphData, master: Option<&'a str>) -> Result<Env<'a>, QueryError> {
        let first_master = font.masters.first().map(|m| m.id.as_str());
        let master = match master {
            Some(id) => match font.masters.iter().find(|m| m.id == id) {
                Some(m) => Some(m.id.as_str()),
                None => return fail(format!("there is no master `{}`", short(id))),
            },
            None => first_master,
        };
        Ok(Env {
            font,
            data,
            master,
            first_master,
            keep_alternates: keeps_alternates(font),
            classes: None,
            font_classes: OnceLock::new(),
            kerned: OnceLock::new(),
            props: None,
            out_of_sync: None,
            invalid_keys: None,
            incompatible: None,
            anchors: None,
            aligning: Mutex::new(AnchorCache::new(data)),
        })
    }

    /// Runs `ask`, a question about automatic alignment, on the anchors kept for the font.
    pub(crate) fn aligning<R>(&self, ask: impl FnOnce(&mut AnchorCache) -> R) -> R {
        ask(&mut self.aligning.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Gives `name in class(X)` these members of each class instead of the font's feature
    /// classes.
    pub fn with_classes(mut self, classes: ClassMembers) -> Self {
        self.classes = Some(classes);
        self
    }

    /// Reads effective properties from `cache` where it has them. A cache made from other glyph
    /// data or another *Keep Alternates* setting is not used.
    pub fn with_props(mut self, cache: &'a PropsCache) -> Self {
        if cache.is_for(self.data, self.keep_alternates) {
            self.props = Some(cache);
        }
        self
    }

    /// Names the glyphs whose metrics keys are out of sync, which `metricsKeysOutOfSync` reads.
    /// The caller computes the set (with `glyphcraft_spacing`, a crate beside this one); without
    /// it, no glyph is out of sync.
    pub fn with_out_of_sync(mut self, glyphs: &'a HashSet<String>) -> Self {
        self.out_of_sync = Some(glyphs);
        self
    }

    pub(crate) fn is_out_of_sync(&self, glyph: &str) -> bool {
        self.out_of_sync.is_some_and(|set| set.contains(glyph))
    }

    /// Names the glyphs with a metrics key that names a missing glyph or cannot be evaluated,
    /// which `metricsKeysInvalid` reads. The caller computes the set (with `glyphcraft_spacing`);
    /// without it, no glyph has an invalid key.
    pub fn with_invalid_keys(mut self, glyphs: &'a HashSet<String>) -> Self {
        self.invalid_keys = Some(glyphs);
        self
    }

    pub(crate) fn is_invalid_keys(&self, glyph: &str) -> bool {
        self.invalid_keys.is_some_and(|set| set.contains(glyph))
    }

    /// Names the glyphs whose layers cannot interpolate, which `masterCompatible` reads. The
    /// caller computes the set (with `glyphcraft_interp`, a crate beside this one); without it,
    /// every glyph is compatible.
    pub fn with_incompatible(mut self, glyphs: &'a HashSet<String>) -> Self {
        self.incompatible = Some(glyphs);
        self
    }

    /// Gives the anchor rules these anchors (those passed on from components) for the glyphs the
    /// map holds, instead of the stored anchors of the shown layer.
    pub fn with_anchors(mut self, anchors: &'a ShownAnchors) -> Self {
        self.anchors = Some(anchors);
        self
    }

    pub(crate) fn anchors_of(&self, glyph: &str) -> Option<&'a [(String, f64, f64)]> {
        self.anchors.and_then(|map| map.get(glyph)).map(Vec::as_slice)
    }

    pub(crate) fn is_kerned(&self, glyph: &Glyph) -> bool {
        let kerned = self.kerned.get_or_init(|| Kerned::of(self.font));
        let groups = &glyph.kern_groups;
        let has = |set: &HashSet<&str>, group: &Option<String>| group.as_deref().is_some_and(|g| set.contains(g));
        kerned.glyphs.contains(glyph.name.as_str()) || has(&kerned.right_groups, &groups.right) || has(&kerned.left_groups, &groups.left)
    }

    pub(crate) fn is_incompatible(&self, glyph: &str) -> bool {
        self.incompatible.is_some_and(|set| set.contains(glyph))
    }

    /// The master the layer rules read.
    pub fn master(&self) -> Option<&'a str> {
        self.master
    }

    pub(crate) fn shown_layer<'g>(&self, glyph: &'g Glyph) -> Option<&'g Layer> {
        self.master.and_then(|m| glyph.layer(m))
    }

    pub(crate) fn first_layer<'g>(&self, glyph: &'g Glyph) -> Option<&'g Layer> {
        self.first_master.and_then(|m| glyph.layer(m))
    }

    /// Whether `name` is a member of `class`. Without classes from the caller, the font's
    /// enabled feature classes are read once; a class that cannot be read (a reference to a
    /// missing class or to itself, a cap reached) has no members.
    pub(crate) fn in_class(&self, class: &str, name: &str) -> bool {
        let classes = match &self.classes {
            Some(classes) => classes,
            None => self.font_classes.get_or_init(|| ClassResolver::new(self.font, self.data, self.master).readable()),
        };
        classes.get(class).is_some_and(|members| members.contains(name))
    }
}

/// One glyph under evaluation. Its effective properties are read from the environment's cache,
/// or computed at most once, when a rule first needs them.
pub struct Subject<'a> {
    pub glyph: &'a Glyph,
    props: OnceCell<Arc<GlyphProps>>,
    bounds: OnceCell<Option<[f64; 4]>>,
}

impl<'a> Subject<'a> {
    pub fn new(glyph: &'a Glyph) -> Self {
        Subject { glyph, props: OnceCell::new(), bounds: OnceCell::new() }
    }

    /// The bounds of the glyph's outline on the shown master (min x, min y, max x, max y),
    /// computed at most once.
    pub(crate) fn bounds(&self, env: &Env) -> Option<[f64; 4]> {
        *self.bounds.get_or_init(|| env.master.and_then(|m| predicate::outline_bounds(env.font, self.glyph, m)))
    }

    pub(crate) fn props(&self, env: &Env) -> &GlyphProps {
        self.props.get_or_init(|| {
            env.props.and_then(|c| c.get(self.glyph)).cloned().unwrap_or_else(|| Arc::new(glyph_props(self.glyph, env.data, env.keep_alternates)))
        })
    }
}

/// Whether a global guide shows in `glyph`. `scope` is the guide's rules (built like a smart
/// filter's, compiled with [`RuleTree::compile`]); a guide without rules shows in every glyph
/// (`guides.globalScopeFilter`).
pub fn guide_in_scope(scope: Option<&Expr>, glyph: &Glyph, env: &Env) -> bool {
    scope.is_none_or(|e| e.matches(&Subject::new(glyph), env))
}
