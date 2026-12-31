//! Font View's filtering, headless (`docs/spec/05-font-view.md` § 6): which glyphs the sidebar
//! entries, smart-filter rules and search show (`fontView.queryGlyphs`), the Filters section and
//! the Languages list (kept in the user settings, so they change no document and make no undo
//! step; a filter whose path starts with `fontFilters` is kept in the font, as an edit), and the
//! glyphs a sidebar entry expects that the font lacks.
//!
//! The evaluation is `glyphcraft_glyphquery`'s. It is given the built-in language sets (CLDR
//! exemplar characters grouped by script, [`crate::glyph_data::language_sets`]) and the entries of
//! the user's `Groups*.plist` files ([`crate::Session::user_groups`]).

pub use glyphcraft_engine_base::cmd::font_view::*;

use glyphcraft_model::drawn::{drawn_glyphs, to_draw};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::describe::any_smart;
use glyphcraft_glyphquery::{self as gq, Env, Expected, Filter, Matcher, RuleTree, Search, Selection};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::glyphdata::countries::country;
use glyphcraft_model::glyphdata::hangul::{self, LETTERS_SET};
use glyphcraft_model::glyphdata::{COMPONENTS_SET, STROKES_SET, han_parts};
use glyphcraft_model::{Font, Glyph, LayerSide, MAX_GLYPHS, PropsCache, data_props, glyph_order_sections};
use serde_json::{Map, Value, json};

use super::common::{report_locked, skip_locked};
use super::font_view_rows::{self as rows, Cell, Column, Lister, Props};
use super::new_parts::forecast;
use super::status;
use super::*;
use crate::EngineError;
use crate::font_record as record;
use crate::params::Params;
use crate::prelude::*;
use crate::settings::{COLOR_LABELS, Reserved};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "fontView.queryGlyphs",
            "Query Glyphs",
            [],
            None,
            "{withMissing?: bool (default false; with one entry of Glyph Sets and no rules or search: the reply has `showMissing`, and while that is on, `glyphs` follows the set and names among them those the font lacks, given in `missing`; the set Components also gives `components`), entries?: [path], rules?: ruleTree, search?: {query, fields?, matchCase?, regex?}, master?: id, sidebar?: bool, headings?: bool, knownCompatibility?: bool, work?: number} the glyphs that sidebar entries, ad-hoc smart-filter rules and a search term show together. A path is text such as categories/Letter/Uppercase, languages/latin or filters/Folder/Name (fontFilters/Name for a filter the font keeps itself), or a list of names. Categories add up, scripts add up, filters narrow each other; sections, rules and search narrow each other. A rule tree is {all|any|none: [rule or group]} with rule {property, op, value}; the Custom rule takes predicate text. `search` may also be plain text, which then also finds an ideograph by its reading, such as `yong`; fields are name, unicode and note. Layer rules read `master` (default: the first master); the count rules always read the first master. sidebar: true adds every entry with its count and its present/expected badge → {glyphs: [names] in glyph order (list order while a list filter is selected), count, total, sections?: [{title, at}], sidebar?, compatibilityPending?}. `sections` are the `**Title**` lines of the `glyphOrder` parameter with the position among `glyphs` where each starts; empty sections are left out, and there is no `sections` while a list filter is selected. headings: true puts the glyphs of a font without such lines into groups, each with its section: the letters of each script, numbers, punctuation, separators, symbols, the marks of each script and the rest; inside a group they keep the glyph order. knownCompatibility: true answers the Master Compatible rule from the glyphs already checked (the others count as compatible, and `compatibilityPending` says how many they are) instead of checking every glyph first; with `work` it checks some more of them before, until about so many nodes were compared (at most 10,000,000)",
            has_doc,
            query_glyphs
        ),
        cmd!(
            "fontView.addSmartFilter",
            "Add Smart Filter",
            [],
            None,
            "{name: string, rules?: ruleTree, folder?: path} add a smart filter to the Filters section (in `folder`, a path inside the section such as `Work`, or the sidebar's `filters/Work`; else at the top). Without rules it has one rule every glyph matches. Kept in the user settings, or in the font as for fontView.addListFilter → {filter: path}",
            always,
            add_smart_filter
        ),
        cmd!(
            "fontView.addReadyFilters",
            "Add Ready Filters",
            [],
            None,
            "{} put the filters a new installation has (Exporting glyphs, Incompatible masters, Metrics out of sync, Paths and components, Paths only) back at the end of the Filters section, those left out whose name a filter there has already. Kept in the user settings → {added: [path]}",
            always,
            add_ready_filters
        ),
        cmd!(
            "fontView.addListFilter",
            "Add List Filter",
            [],
            None,
            "{name: string, glyphs?: [names], folder?: path} add a list filter: glyph names in the order the filter shows them (each string may hold several names separated by spaces or line breaks; names the font lacks are allowed; a single character other than an ASCII letter that names no glyph of the font becomes the glyph data's name for it, é → eacute). Kept in the user settings, or with a folder that starts with `fontFilters` in the font, as one undo step; the other filter commands take the path of such a filter too → {filter: path}",
            always,
            add_list_filter
        ),
        cmd!(
            "fontView.addFilterFolder",
            "Add Folder",
            [],
            None,
            "{name: string, parent?: path} add a folder to the Filters section; selecting it shows the union of what it holds → {filter: path}",
            always,
            add_filter_folder
        ),
        cmd!(
            "fontView.editFilter",
            "Edit Filter",
            [],
            None,
            "{filter: path, name?: string, rules?: ruleTree, glyphs?: [names]} change a filter: its name, a smart filter's rules or a list filter's names (single characters as in fontView.addListFilter) → {filter: path}",
            always,
            edit_filter
        ),
        cmd!(
            "fontView.renameFilter",
            "Rename Filter",
            [],
            Some("Return"),
            "{filter: path, name: string} rename a filter or folder; names are unique within their folder → {filter: path}",
            always,
            rename_filter
        )
        .when("panel:fontView.sidebar.filters"),
        cmd!(
            "fontView.removeFilter",
            "Remove Filter",
            [],
            None,
            "{filter: path} delete a filter, or a folder with everything inside it → {removed: path, kind}",
            always,
            remove_filter
        ),
        cmd!(
            "fontView.moveFilter",
            "Move Filter",
            [],
            None,
            "{filter: path, parent?: path, index: number} move a filter or folder into the folder `parent` (the top level without it), at `index` among the entries there → {filter: path}",
            always,
            move_filter
        ),
        cmd!(
            "fontView.setVisibleScripts",
            "Edit Languages List",
            [],
            None,
            "{show?: [id], hide?: [id]} choose what the Languages section lists: scripts (ids such as latin), single languages and character sets, each after its script (latin/de, latin/latin-core), and countries (countries/TW); fontView.listGlyphSets names them all. With a font open, the languages, sets and countries are kept in the font, as one step of Undo, and the scripts in the user settings. A script with some of these lists only them, else all its languages; it is listed with them. An id in both is listed, and scripts the font has glyphs for are listed anyway → {scripts: [ids]}",
            always,
            set_visible_scripts
        ),
        cmd!(
            query "fontView.listMissingGlyphs",
            "Show Missing Glyphs",
            [],
            None,
            "{entry: path} the glyphs a sidebar entry expects that the font lacks, for entries that know their full set (list filters, scripts, languages and countries with language data, character sets, and the CJK blocks under languages/han) → {entry: path, missing: [names], composed: [those of `missing` that fontView.generateMissingGlyphs builds from components], present: how many of them are drawn, expected, toDraw: [glyphs of the font that still have to be drawn for the others: the empty ones, and the empty parts of composites]}",
            has_doc,
            list_missing_glyphs
        ),
        cmd!(
            query "fontView.cellEditor",
            "Describe List View Cell Editor",
            [],
            None,
            "{column, glyphs: [names], master?: id|name|index} how List View edits the cell of `column` for these glyphs (an edit in a selected row changes every selected glyph): kind \"text\" (a field), \"choice\" (a pop-up: Category, Case, Direction, Color, Status), \"toggle\" (Exports) or \"none\" (ID, Char, Last Changed; Name with several glyphs; Note when a note has several lines: it is edited in Info for Selection). `current` is the common text, for a choice the value of the entry shown (empty: Automatic, No Color or No Status); `mixed` says the glyphs differ. A choice lists `choices: [{value, label}]`; a stored value outside the list keeps an entry of its own → {column, kind, current, mixed, choices?}",
            has_doc,
            cell_editor
        ),
        cmd!(
            "fontView.setCell",
            "Set List View Cell",
            [],
            None,
            "{glyphs: [names], column, text, master?: id|name|index} sets the cell of `column` to `text` on every glyph named, with the command the List View cell runs: Unicode → glyph.setUnicodes (values split on spaces and commas), Production Name, Script, Category, Subcategory, Case, Direction, Sort Name → their glyph.set* command (empty text or Automatic returns to the glyph data's value; Case and Direction take values or labels such as Uppercase), Note → glyph.setNote, Tags → glyph.setTags (split on commas), Components → glyph.setComponents on each glyph's layer in `master` (names split on commas and spaces), LSB, RSB, Width, TSB, BSB, Vertical Width, Vertical Origin → spacing.set* in `master` (a number, else a metrics key; empty text sets nothing), groups → kerning.setLeftGroup/RightGroup/TopGroup/BottomGroup, Color → glyph.setColorLabel (index, label name or empty), Exports → glyph.setExport (yes/no), Status → glyph.setStatus (code, name or empty), Name → glyph.rename (one glyph). One undo step → {column, command: id|null (null when the text sets nothing), changed: bool, result}",
            has_doc,
            set_cell
        ),
        cmd!(
            query "fontView.nextCell",
            "Next List View Cell",
            [],
            None,
            "{column, glyph, direction: \"tab\"|\"backtab\"|\"return\", columns?: [column] (the columns shown, in order; default all), order?: [names] (the glyphs shown, in order; default glyph order), selected?: [names]} the cell that takes the keyboard after a List View edit: Tab and Shift+Tab move to the next or previous text cell of the row among `columns`; Return moves to the same column one row down in `order`, unless several glyphs are selected → {glyph, column}|null",
            has_doc,
            next_cell
        ),
        cmd!(
            query "fontView.selectEntries",
            "Plan Sidebar Selection",
            [],
            None,
            "{current?: [path], clicked: path, mode?: \"replace\" (default) | \"toggle\" | \"range\", selected?: [names], search?: (as fontView.queryGlyphs), master?: id} the sidebar selection a click makes, without changing anything: replace selects the clicked entry alone; toggle (Cmd-click) adds it or removes it; range (Shift-click) selects every entry of its section from the last one selected there to it, in sidebar order, keeping the other sections' entries and putting that last-selected entry last (without one in the section, the clicked entry is added). Clicking All clears the selection; repeats are dropped; at most 1,024 entries. `selected` (the selected glyphs) comes back pruned to the glyphs the new selection and `search` show → {entries: [path], glyphs: [names], count: glyphs shown}",
            has_doc,
            select_entries
        ),
        cmd!(
            query "selection.infoCommand",
            "Describe Info for Selection",
            [],
            None,
            "{front?: \"fontView\" (default) | \"editView\" | \"text\", glyph?, layer?: id (default the first master's), side?: \"foreground\"|\"background\", guides?: [{scope: \"global\"|\"local\", index}], shapes?: [index], nodes?: n} what Edit › Info for Selection does for this selection: in Edit View's edit mode (`editView`, which needs `glyph`), one global guide selected alone opens its scope rules (`guideScope`: guide.setProperties with the guide's address and stored filter), a selected smart component opens smartComponent.showSettings, nothing selected in a smart glyph (one with properties, one named `_smart.` or `_part.`, a CJK radical or a Hangul Jamo) opens smartGlyph.showSettings; otherwise the Selection Info panel shows. `nodes` counts the selected nodes, anchors and other items besides guides and shapes → {action: \"guideScope\"|\"command\"|\"panel\", command?: id, params?: {glyph, layer, side?, guide, filter}, panel?: \"selectionInfo\"}",
            has_doc,
            info_command
        ),
        cmd!(
            query "selection.morePanels",
            "List More Info Panels",
            [],
            None,
            "{front?: \"fontView\" (default) | \"editView\" | \"text\", selection?: {points?: [any], segments?: [any], shapes?: [any] (paths), components?: [any], anchors?: [any], guides?: [any]} (only whether each list is empty counts; read in `editView` alone), tool?: string (a tool id, such as select or trueTypeInstructor)} the panels Edit › More Info walks, the most relevant first: pressing it again shows the next. From Font View: the Font Info font tab, the inspector, Selection Info. In Edit View: the tool's own panel (TrueType hinting, Dimensions for measurement), then the panels of what is selected, nodes before guides before anchors before components, then the info box and Selection Info. In text mode: the info box and Selection Info. The ids are those of spec/panels.toml → {panels: [id]}",
            has_doc,
            more_panels
        ),
        cmd!(
            query "fontView.showMissing",
            "Show Missing",
            [],
            None,
            "{entry: path} whether fontView.queryGlyphs with `withMissing` lists what the font lacks for the sidebar entry → {on: bool}; on for the sets Strokes and Components until it is chosen otherwise",
            always,
            show_missing
        ),
        cmd!(
            "fontView.setShowMissing",
            "Show Missing",
            [],
            None,
            "{entry: path, on: bool} chooses whether the glyphs the font lacks for the sidebar entry are listed among its own; kept in the user settings for each entry → {on: bool}",
            always,
            set_show_missing
        ),
        cmd!(
            "fontView.generateMissingGlyphs",
            "Generate",
            [],
            None,
            "{entry: path, glyphs?: [names]} add the missing glyphs of a sidebar entry (all of them, or the ones named), placed by the default sort order, in one undo step; composites are built, the parts the font lacks added and marks given their anchors as glyph.addGlyphs does → {added: [names], composed: [names], notComposed: [{glyph, reason}], parts: [names], warnings?: [string]}",
            has_doc,
            generate_missing_glyphs
        ),
    ]
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

fn bad(p: &Params, key: &str, e: gq::QueryError) -> EngineError {
    p.bad(format!("`{key}`: {e}"))
}

fn opt_path(p: &Params, key: &str) -> Result<Option<Vec<String>>> {
    match p.get(key) {
        None => Ok(None),
        Some(v) => gq::parse_path(v).map(Some).map_err(|e| bad(p, key, e)),
    }
}

fn path(p: &Params, key: &str) -> Result<Vec<String>> {
    opt_path(p, key)?.ok_or_else(|| p.bad(format!("`{key}` is required")))
}

/// The section's name at the head of a sidebar path (`filters/Folder/Name`).
const FILTERS_SECTION: &str = "filters";

/// Whether a sidebar path that starts with `section` needs what filters ask about the font.
fn is_filter_section(section: &str) -> bool {
    [FILTERS_SECTION, FONT_FILTERS, "fileFilters"].contains(&section)
}

/// Where a filter is kept, and its path there ([`Shelf::split`]).
fn opt_filter_path(p: &Params, key: &str) -> Result<Option<(Shelf, Vec<String>)>> {
    Ok(opt_path(p, key)?.map(Shelf::split))
}

fn filter_path(p: &Params, key: &str) -> Result<(Shelf, Vec<String>)> {
    opt_filter_path(p, key)?.ok_or_else(|| p.bad(format!("`{key}` is required")))
}

fn opt_rules(p: &Params) -> Result<Option<RuleTree>> {
    match p.get("rules") {
        None => Ok(None),
        Some(v) => RuleTree::from_json(v).map(Some).map_err(|e| bad(p, "rules", e)),
    }
}

fn opt_search(s: &mut Session, p: &Params) -> Result<Option<Matcher>> {
    let search = match p.get("search") {
        None => return Ok(None),
        Some(Value::String(query)) => Search { query: query.clone(), ..Search::default() },
        Some(v) => serde_json::from_value::<Search>(v.clone()).map_err(|e| p.bad(format!("`search`: {e}")))?,
    };
    let mut matcher = Matcher::new(&search).map_err(|e| bad(p, "search", e))?;
    if !matcher.is_everything() && (search.fields.is_empty() || search.fields.contains(&gq::SearchField::Name)) {
        matcher = matcher.produced(production_names(s)?);
    }
    if search.regex || search.match_case || !search.fields.is_empty() {
        return Ok(Some(matcher));
    }
    // One word can be how an ideograph is read. Several can describe a glyph, or name several.
    if search.query.split_whitespace().nth(1).is_none() {
        return Ok(Some(matcher.or(super::glyph_find::read_in_font(s.font()?, &search.query))));
    }
    let data = s.glyph_data()?;
    Ok(Some(matcher.or(super::glyph_find::in_font(s.font()?, &data, &search.query))))
}

/// The production name of every glyph that is built under a name other than its own.
fn production_names(s: &mut Session) -> Result<HashMap<String, String>> {
    let font = s.font()?.clone();
    let props = Props::of(s, &font)?;
    let made = |glyph: &glyphcraft_model::Glyph| props.get(glyph).production_name.value.clone().filter(|made| *made != glyph.name.as_str());
    Ok(font.glyphs.iter().filter_map(|glyph| Some((glyph.name.to_string(), made(glyph)?))).collect())
}

fn filter_name(p: &Params) -> Result<String> {
    gq::check_filter_name(p.str("name")?).map_err(|e| bad(p, "name", e))
}

/// A folder's name; an empty one is refused in the words the folder's dialog shows.
fn folder_name(p: &Params, name: &str) -> Result<String> {
    if name.trim().is_empty() {
        return Err(p.bad("type a name for the folder"));
    }
    gq::check_filter_name(name).map_err(|e| bad(p, "name", e))
}

/// The names of `glyphs`, a single character typed for a glyph replaced by its name.
fn opt_list_names(s: &mut Session, p: &Params) -> Result<Option<Vec<String>>> {
    let Some(texts) = p.opt_strings("glyphs")? else { return Ok(None) };
    let names = gq::list_names(texts).map_err(|e| bad(p, "glyphs", e))?;
    let data = s.glyph_data()?;
    let font = s.font().ok();
    Ok(Some(gq::name_list_characters(names, &data, |n| font.is_some_and(|f| f.glyph(n).is_some()))))
}

/// The most nodes one query compares in glyphs whose masters were not checked yet.
const MAX_COMPAT_WORK: i64 = 10_000_000;

/// Where a filter is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shelf {
    /// The user settings.
    Settings,
    /// The active document's font ([`crate::font_record`]).
    Font,
}

impl Shelf {
    /// The shelf a path names, and the path inside it. The sidebar's form, which names the Filters section first, is
    /// taken too, so the paths `fontView.state` lists work unchanged; it also reaches a folder of the settings that is
    /// called like the font's section.
    fn split(mut path: Vec<String>) -> (Shelf, Vec<String>) {
        if path.first().is_some_and(|s| s == FONT_FILTERS) {
            path.remove(0);
            return (Shelf::Font, path);
        }
        if path.len() > 1 && path.first().is_some_and(|s| s == FILTERS_SECTION) {
            path.remove(0);
        }
        (Shelf::Settings, path)
    }

    /// The path of a filter for a reply.
    fn path(self, mut inside: Vec<String>) -> Vec<String> {
        if self == Shelf::Font {
            inside.insert(0, FONT_FILTERS.to_string());
        }
        inside
    }

    fn read(self, s: &Session) -> Result<Vec<Filter>> {
        match self {
            Shelf::Settings => stored_filters(s),
            Shelf::Font => Ok(font_filters(s.font()?)),
        }
    }

    /// Checks the whole tree and stores it, in the font as one undo step.
    fn store(self, s: &mut Session, p: &Params, items: &[Filter]) -> Result<()> {
        if self == Shelf::Settings {
            return store_filters(s, p, items);
        }
        gq::validate_filters(items).map_err(|e| p.bad(e.to_string()))?;
        let label = registry::find(p.command()).map_or("Filters", |c| c.label);
        s.edit(label, |font| {
            let data = &mut Arc::make_mut(&mut font.info).user_data;
            if items.is_empty() {
                record::remove(data, FONT_FILTERS_RECORD);
                return Ok(());
            }
            let value = serde_json::to_value(items).map_err(|e| p.bad(e.to_string()))?;
            record::put(data, record::Kind::Made, FONT_FILTERS_RECORD, &value).map_err(|e| p.bad(e))?;
            Ok(())
        })
    }
}

/// The filter at `path` as the sidebar and the replies of the filter commands write it: in the settings or in the font.
pub fn filter_named(s: &Session, path: &[String]) -> Option<Filter> {
    let (shelf, path) = Shelf::split(Vec::from(path));
    let items = shelf.read(s).ok()?;
    gq::filter_at(&items, &path).ok().cloned()
}

fn query_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.queryGlyphs", v)?;
    let entries = match p.opt_array("entries")? {
        None => Vec::new(),
        Some(list) if list.len() > gq::MAX_ENTRIES => {
            return Err(p.bad(format!("`entries` holds {} paths; at most {} are allowed", list.len(), gq::MAX_ENTRIES)));
        }
        Some(list) => list.iter().map(|e| gq::parse_path(e).map_err(|e| bad(&p, "entries", e))).collect::<Result<Vec<_>>>()?,
    };
    let rules = match opt_rules(&p)? {
        Some(tree) => Some(tree.compile().map_err(|e| bad(&p, "rules", e))?),
        None => None,
    };
    let search = opt_search(s, &p)?;
    let master = p.opt_str("master")?;
    let with_sidebar = p.bool_or("sidebar", false)?;
    let wants_filters = with_sidebar || entries.iter().any(|e| e.first().is_some_and(|s| is_filter_section(s)));
    let sources = Sources::read(s, wants_filters)?;
    // Rules, ours or a smart filter's, may ask for out-of-sync metrics keys.
    let (stale, invalid) = if rules.is_some() || wants_filters { key_problems(s)? } else { (HashSet::new(), HashSet::new()) };
    let known_only = p.bool_or("knownCompatibility", false)?;
    let work = p.opt_int("work", 0, MAX_COMPAT_WORK)?.and_then(|work| usize::try_from(work).ok()).unwrap_or(0);
    if work > 0 && known_only && (rules.is_some() || wants_filters) {
        s.check_some_compat(&[], true, work);
    }
    let (incompatible, pending) = match (rules.is_some() || wants_filters, known_only) {
        (false, _) => (HashSet::new(), 0),
        (true, true) => s.known_incompatible(),
        (true, false) => (s.incompatible_glyphs(), 0),
    };
    let kept = s.settings().reserved::<BTreeMap<String, bool>>(Reserved::ShowMissing)?;
    let props = s.effective_props()?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let env = Env::new(font, &data, master)
        .map_err(|e| bad(&p, "master", e))?
        .with_props(&props)
        .with_out_of_sync(&stale)
        .with_invalid_keys(&invalid)
        .with_incompatible(&incompatible);
    let catalog = sources.catalog(env)?;
    let list_order = catalog.keeps_list_order(&entries);
    // One entry of Glyph Sets alone, which can list what the font lacks.
    let set = match entries.as_slice() {
        [entry] if p.bool_or("withMissing", false)? && rules.is_none() && search.is_none() => catalog
            .resolve(entry)
            .ok()
            .filter(|resolved| resolved.section == gq::Section::Languages)
            .and_then(|resolved| Some((entry.clone(), catalog.listed(&resolved)?))),
        _ => None,
    };
    let mut glyphs = catalog.select(&Selection { entries, rules, search }).map_err(|e| p.bad(e.to_string()))?;
    let mut out = Map::new();
    let mut in_set_order = false;
    if let Some((entry, listed)) = set {
        let on = show_missing_of(kept, &entry);
        let letters = entry.last().is_some_and(|id| id == LETTERS_SET);
        let components = letters || entry.last().is_some_and(|id| id == COMPONENTS_SET);
        out.insert("showMissing".into(), json!(on));
        let strokes = entry.last().is_some_and(|id| id == STROKES_SET);
        if strokes {
            let counted = drawn_glyphs(font);
            let drawn = listed.iter().flat_map(|(_, own)| own).filter(|name| counted.contains(name.as_str())).count();
            out.insert("strokes".into(), json!({ "drawn": drawn, "total": han_parts::STROKES }));
        }
        // Strokes and components stand in their order whether or not the missing ones are listed.
        if on || components || strokes {
            in_set_order = true;
            glyphs = in_order(&listed, &glyphs, on, &mut out);
        }
        if letters {
            letter_counts(font, &listed, &mut out);
        } else if components {
            component_counts(font, &listed, &mut out);
        }
    }
    out.insert("count".into(), json!(glyphs.len()));
    if !list_order && !in_set_order {
        let grouped = p.bool_or("headings", false)? && glyph_order_sections(font).is_empty();
        let sections = if grouped { group_by_kind(font, &data, &props, &mut glyphs) } else { rows::sections(font, &glyphs) };
        out.insert("sections".into(), sections);
    }
    out.insert("glyphs".into(), Value::Array(glyphs.into_iter().map(Value::String).collect()));
    out.insert("total".into(), json!(font.glyphs.len()));
    if known_only {
        out.insert("compatibilityPending".into(), json!(pending));
    }
    if with_sidebar {
        let sidebar = serde_json::to_value(catalog.sidebar()).map_err(|e| EngineError::Internal(e.to_string()))?;
        out.insert("sidebar".into(), sidebar);
    }
    Ok(Value::Object(out))
}

/// The names to show in the order of the set: of the `shown` glyphs, and with `missing` those the font lacks, which are
/// named in `out` as well.
fn in_order(listed: &[(Expected, Vec<String>)], shown: &[String], missing: bool, out: &mut Map<String, Value>) -> Vec<String> {
    let shown: HashSet<&str> = shown.iter().map(String::as_str).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let (mut names, mut lacking) = (Vec::new(), Vec::new());
    for (expected, own) in listed {
        if own.is_empty() {
            if missing {
                names.push(expected.name.clone());
                lacking.push(json!({ "glyph": expected.name, "codePoint": expected.code_point }));
            }
        } else {
            names.extend(own.iter().filter(|name| shown.contains(name.as_str()) && seen.insert(name.as_str())).cloned());
        }
    }
    out.insert("missing".into(), Value::Array(lacking));
    names
}

/// For the set Components: how many are drawn, for how many characters those are enough, and how many characters each
/// is in.
fn component_counts(font: &Font, listed: &[(Expected, Vec<String>)], out: &mut Map<String, Value>) {
    let list = han_parts::parts();
    let mut drawn = vec![false; list.components.len()];
    let mut uses = Map::new();
    let counted = drawn_glyphs(font);
    for (expected, own) in listed {
        let Some(at) = list.of(&expected.name, expected.code_point) else { continue };
        if let Some(drawn) = drawn.get_mut(at) {
            *drawn = own.iter().any(|name| counted.contains(name.as_str()));
        }
        let count = list.uses.get(at).copied().unwrap_or(0);
        for name in own.iter().chain(own.is_empty().then_some(&expected.name)) {
            uses.insert(name.clone(), json!(count));
        }
    }
    let enough = list.enough_for(|at| drawn.get(at) == Some(&true));
    let count = drawn.iter().filter(|drawn| **drawn).count();
    out.insert("components".into(), json!({ "drawn": count, "total": list.used, "enoughFor": enough, "characters": list.common(), "uses": uses }));
}

/// [`component_counts`] for the 24 Korean letters, over all syllables.
fn letter_counts(font: &Font, listed: &[(Expected, Vec<String>)], out: &mut Map<String, Value>) {
    let counted = drawn_glyphs(font);
    let place = |expected: &Expected| hangul::BASIC.iter().position(|letter| Some(*letter) == expected.code_point);
    let drawn: HashSet<usize> =
        listed.iter().filter(|(_, own)| own.iter().any(|name| counted.contains(name.as_str()))).filter_map(|(expected, _)| place(expected)).collect();
    let (each, enough) = hangul::counts(|at| drawn.contains(&at));
    let mut uses = Map::new();
    for (expected, own) in listed {
        let count = place(expected).and_then(|at| each.get(at)).copied().unwrap_or(0);
        for name in own.iter().chain(own.is_empty().then_some(&expected.name)) {
            uses.insert(name.clone(), json!(count));
        }
    }
    let of = json!({
        "drawn": drawn.len(), "total": hangul::BASIC.len(), "enoughFor": enough, "characters": hangul::SYLLABLES, "syllables": true, "uses": uses
    });
    out.insert("components".into(), of);
}

/// The entries whose missing glyphs are listed until it is chosen otherwise.
fn shows_missing_at_first(entry: &[String]) -> bool {
    matches!(entry, [languages, _, id] if languages == "languages" && [STROKES_SET, COMPONENTS_SET, LETTERS_SET].contains(&id.as_str()))
}

fn show_missing_of(chosen: Option<BTreeMap<String, bool>>, entry: &[String]) -> bool {
    chosen.and_then(|chosen| chosen.get(&entry.join("/")).copied()).unwrap_or_else(|| shows_missing_at_first(entry))
}

fn show_missing(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.showMissing", v)?;
    let entry = path(&p, "entry")?;
    let chosen = s.settings().reserved::<BTreeMap<String, bool>>(Reserved::ShowMissing)?;
    Ok(json!({ "on": show_missing_of(chosen, &entry) }))
}

fn set_show_missing(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.setShowMissing", v)?;
    let entry = path(&p, "entry")?;
    let on = p.bool_or("on", true)?;
    let mut chosen = s.settings().reserved::<BTreeMap<String, bool>>(Reserved::ShowMissing)?.unwrap_or_default();
    let key = entry.join("/");
    if !chosen.contains_key(&key) && chosen.len() >= MAX_SHOW_MISSING {
        return Err(p.bad(format!("the choice is kept for at most {MAX_SHOW_MISSING} entries")));
    }
    chosen.insert(key, on);
    s.settings_mut().set_reserved(Reserved::ShowMissing, &chosen)?;
    Ok(json!({ "on": on }))
}

/// The most entries of the sidebar the choice Show Missing is kept for.
const MAX_SHOW_MISSING: usize = 1_000;

/// Orders `glyphs`, names in glyph order, by category, letters and marks by script too, and gives the sections. Scripts
/// come in the order of their first glyph.
fn group_by_kind(font: &Font, data: &GlyphData, props: &PropsCache, glyphs: &mut Vec<String>) -> Value {
    let mut scripts: Vec<String> = Vec::new();
    let mut keyed: Vec<((usize, usize), String)> = std::mem::take(glyphs)
        .into_iter()
        .map(|name| {
            let of = font.glyph(&name).and_then(|glyph| props.get(glyph));
            let category = of.as_ref().and_then(|of| of.category.value.as_deref());
            let kind = match category {
                _ if name == ".notdef" => SEPARATOR,
                Some("Space") => SEPARATOR,
                Some(category) => KINDS.iter().position(|kind| *kind == category).unwrap_or(KINDS.len()),
                None => KINDS.len(),
            };
            let script = of.as_ref().and_then(|of| of.script.value.as_deref()).filter(|_| matches!(category, Some("Letter" | "Mark")));
            let script = script.map_or(0, |script| {
                let at = scripts.iter().position(|known| known == script).unwrap_or_else(|| {
                    scripts.push(script.to_string());
                    scripts.len().saturating_sub(1)
                });
                at.saturating_add(1)
            });
            ((kind, script), name)
        })
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    let mut sections = Vec::new();
    let mut last = None;
    for (at, (key, _)) in keyed.iter().enumerate() {
        if last.replace(*key) == Some(*key) {
            continue;
        }
        let kind = KINDS.get(key.0).copied().unwrap_or("Other");
        let title = match key.1.checked_sub(1).and_then(|i| scripts.get(i)) {
            Some(script) => format!("{kind}, {}", data.script_display_name(script)),
            None => kind.to_string(),
        };
        sections.push(json!({ "title": title, "at": at }));
    }
    glyphs.extend(keyed.into_iter().map(|(_, name)| name));
    Value::Array(sections)
}

/// The categories in the order the headings of the glyphs come in; whatever has another category or none comes last.
const KINDS: [&str; 6] = ["Letter", "Number", "Punctuation", "Separator", "Symbol", "Mark"];
/// The place of separators in [`KINDS`], where `.notdef` stands too.
const SEPARATOR: usize = 3;

/// What the font has of an entry.
struct Standing {
    /// The glyphs it expects that the font lacks.
    missing: Vec<Expected>,
    /// How many it expects in all.
    expected: usize,
    /// How many of those are drawn.
    drawn: usize,
    /// What still has to be drawn of the glyphs the font has for it.
    to_draw: Vec<String>,
}

fn missing_of(s: &mut Session, p: &Params, entry: &[String]) -> Result<Standing> {
    let sources = Sources::read(s, entry.first().is_some_and(|s| is_filter_section(s)))?;
    let props = s.effective_props()?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let env = Env::new(font, &data, None).map_err(|e| p.bad(e.to_string()))?.with_props(&props);
    let catalog = sources.catalog(env)?;
    let resolved = catalog.resolve(entry).map_err(|e| bad(p, "entry", e))?;
    let expected = catalog.expected_count(&resolved);
    match catalog.missing(&resolved) {
        Some(missing) => {
            let glyphs = catalog.glyphs_of(&resolved);
            let to_draw = to_draw(font, glyphs.iter().map(String::as_str)).into_iter().map(str::to_owned).collect();
            Ok(Standing { missing, expected, drawn: catalog.drawn_count(&resolved), to_draw })
        }
        None => Err(p.bad(format!("`{}` does not know its full glyph set", entry.join("/")))),
    }
}

fn list_missing_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.listMissingGlyphs", v)?;
    let entry = path(&p, "entry")?;
    let Standing { missing, expected, drawn, to_draw } = missing_of(s, &p, &entry)?;
    let names: Vec<&str> = missing.iter().map(|e| e.name.as_str()).collect();
    let data = s.glyph_data()?;
    let composed = forecast(s.font()?, &data, &names).built;
    Ok(json!({ "entry": entry, "missing": names, "composed": composed, "present": drawn, "expected": expected, "toDraw": to_draw }))
}

fn generate_missing_glyphs(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.generateMissingGlyphs", v)?;
    let entry = path(&p, "entry")?;
    let missing = missing_of(s, &p, &entry)?.missing;
    let chosen: Vec<Expected> = match p.opt_strings("glyphs")? {
        None => missing,
        Some(names) => {
            // A CJK block misses tens of thousands of glyphs: look names up, don't search for them.
            let by_name: HashMap<&str, &Expected> = missing.iter().map(|e| (e.name.as_str(), e)).collect();
            let mut seen = HashSet::new();
            let mut out: Vec<Expected> = Vec::new();
            for name in names {
                let Some(&e) = by_name.get(name) else {
                    return Err(p.bad(format!("`glyphs`: `{name}` is not missing from `{}`", entry.join("/"))));
                };
                if seen.insert(name) {
                    out.push(e.clone());
                }
            }
            out
        }
    };
    if chosen.len() > MAX_GLYPHS {
        return Err(p.bad(format!("{} glyphs are missing; at most {MAX_GLYPHS} can be added at once", chosen.len())));
    }
    if chosen.is_empty() {
        return Ok(json!({ "added": [], "composed": [], "notComposed": [], "parts": [] }));
    }
    let data = s.glyph_data()?;
    let font = s.font()?;
    let glyphs = chosen.iter().map(|e| expected_glyph(font, &data, e)).collect();
    super::glyph_set::store_new(s, "Generate Missing Glyphs", &data, glyphs)
}

/// The empty glyph for what an entry expects.
pub(super) fn expected_glyph(font: &Font, data: &GlyphData, expected: &Expected) -> Glyph {
    let codes = match expected.code_point {
        Some(cp) => vec![cp],
        None => data_props(&expected.name, &[], data, false).data_unicode.into_iter().collect(),
    };
    super::glyph_set::fresh_glyph(font, data, &expected.name, &codes)
}

// ── The Filters section ─────────────────────────────────────────────────────────────────────────

fn add(s: &mut Session, p: &Params, parent_key: &str, filter: Filter) -> Result<Value> {
    let (shelf, parent) = opt_filter_path(p, parent_key)?.unwrap_or((Shelf::Settings, Vec::new()));
    let mut items = shelf.read(s)?;
    let path = gq::add_filter(&mut items, &parent, filter).map_err(|e| p.bad(e.to_string()))?;
    shelf.store(s, p, &items)?;
    Ok(json!({ "filter": shelf.path(path) }))
}

fn add_smart_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.addSmartFilter", v)?;
    let name = filter_name(&p)?;
    let rules = opt_rules(&p)?.unwrap_or_else(RuleTree::starter);
    add(s, &p, "folder", Filter::Smart { name, rules })
}

fn add_ready_filters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.addReadyFilters", v)?;
    let shelf = Shelf::Settings;
    let mut items = shelf.read(s)?;
    let mut added = Vec::new();
    for filter in gq::default_filters() {
        if items.iter().any(|item| item.name() == filter.name()) {
            continue;
        }
        let path = gq::add_filter(&mut items, &[], filter).map_err(|e| p.bad(e.to_string()))?;
        added.push(shelf.path(path));
    }
    if !added.is_empty() {
        shelf.store(s, &p, &items)?;
    }
    Ok(json!({ "added": added }))
}

fn add_list_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.addListFilter", v)?;
    let name = filter_name(&p)?;
    let glyphs = opt_list_names(s, &p)?.unwrap_or_default();
    add(s, &p, "folder", Filter::List { name, glyphs })
}

fn add_filter_folder(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.addFilterFolder", v)?;
    let name = folder_name(&p, p.str("name")?)?;
    add(s, &p, "parent", Filter::Folder { name, children: Vec::new() })
}

fn edit_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.editFilter", v)?;
    let (shelf, at) = filter_path(&p, "filter")?;
    let mut items = shelf.read(s)?;
    let current = gq::filter_at(&items, &at).map_err(|e| bad(&p, "filter", e))?.clone();
    let name = match p.opt_str("name")? {
        Some(n) if matches!(current, Filter::Folder { .. }) => Some(folder_name(&p, n)?),
        Some(n) => Some(gq::check_filter_name(n).map_err(|e| bad(&p, "name", e))?),
        None => None,
    };
    let rules = opt_rules(&p)?;
    let glyphs = opt_list_names(s, &p)?;
    if name.is_none() && rules.is_none() && glyphs.is_none() {
        return Err(p.bad("give `name`, `rules` or `glyphs`"));
    }
    let name = name.unwrap_or_else(|| current.name().to_string());
    let changed = match current {
        Filter::Smart { rules: old, .. } => {
            if glyphs.is_some() {
                return Err(p.bad("`glyphs` belongs to list filters; this is a smart filter"));
            }
            Filter::Smart { name, rules: rules.unwrap_or(old) }
        }
        Filter::List { glyphs: old, .. } => {
            if rules.is_some() {
                return Err(p.bad("`rules` belongs to smart filters; this is a list filter"));
            }
            Filter::List { name, glyphs: glyphs.unwrap_or(old) }
        }
        Filter::Folder { children, .. } => {
            if rules.is_some() || glyphs.is_some() {
                return Err(p.bad("a folder has only a name"));
            }
            Filter::Folder { name, children }
        }
    };
    let new_path = gq::replace_filter(&mut items, &at, changed).map_err(|e| p.bad(e.to_string()))?;
    shelf.store(s, &p, &items)?;
    Ok(json!({ "filter": shelf.path(new_path) }))
}

fn rename_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.renameFilter", v)?;
    let (shelf, at) = filter_path(&p, "filter")?;
    let name = p.str("name")?;
    let mut items = shelf.read(s)?;
    let new_path = gq::rename_filter(&mut items, &at, name).map_err(|e| p.bad(e.to_string()))?;
    shelf.store(s, &p, &items)?;
    Ok(json!({ "filter": shelf.path(new_path) }))
}

fn remove_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.removeFilter", v)?;
    let (shelf, at) = filter_path(&p, "filter")?;
    let mut items = shelf.read(s)?;
    let removed = gq::remove_filter(&mut items, &at).map_err(|e| p.bad(e.to_string()))?;
    shelf.store(s, &p, &items)?;
    Ok(json!({ "removed": shelf.path(at), "kind": removed.kind() }))
}

fn move_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.moveFilter", v)?;
    let (shelf, at) = filter_path(&p, "filter")?;
    let parent = match opt_filter_path(&p, "parent")? {
        Some((other, _)) if other != shelf => return Err(p.bad("a filter does not move between the settings and the font: add it there")),
        Some((_, parent)) => parent,
        None => Vec::new(),
    };
    let index = p.opt_int("index", 0, gq::MAX_FILTERS as i64)?.ok_or_else(|| p.bad("`index` is required"))?;
    let index = usize::try_from(index).unwrap_or(0);
    let mut items = shelf.read(s)?;
    let new_path = gq::move_filter(&mut items, &at, &parent, index).map_err(|e| p.bad(e.to_string()))?;
    shelf.store(s, &p, &items)?;
    Ok(json!({ "filter": shelf.path(new_path) }))
}

fn set_visible_scripts(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.setVisibleScripts", v)?;
    let show = p.opt_strings("show")?;
    let hide = p.opt_strings("hide")?;
    if show.is_none() && hide.is_none() {
        return Err(p.bad("give `show` or `hide`"));
    }
    let show = checked_entries(s, &p, "show", show.unwrap_or_default())?;
    // A script that is only to be hidden needs no checking: the dialog sends all it offers, whatever data names them.
    let hide: Vec<String> = hide.unwrap_or_default().into_iter().map(str::to_string).collect();
    let mut listing = Listing::read(s)?;
    listing.hide(&hide, &show);
    listing.show(&p, show)?;
    // The font first: it is what can refuse.
    if listing.changes_font(s) {
        let label = registry::find(p.command()).map_or("Edit Languages List", |c| c.label);
        s.edit(label, |font| listing.put_in(&p, font))?;
    }
    listing.store_scripts(s)?;
    Ok(json!({ "scripts": visible_scripts(s)? }))
}

/// The ids of parameter `key` as the Languages section takes them: scripts, `latin/de` for a language or character set,
/// `countries/TW` for a country. One that names nothing is refused.
pub(super) fn checked_entries(s: &mut Session, p: &Params, key: &str, ids: Vec<&str>) -> Result<Vec<String>> {
    let data = s.glyph_data()?;
    let languages = s.languages()?;
    let checked = |id: &str| match id.split_once('/') {
        Some((gq::COUNTRIES, code)) if country(code).is_some() => Ok(id.to_string()),
        Some((script, own)) if languages.iter().any(|l| l.script == script && l.id == own) || gq::character_set(script, own).is_some() => {
            Ok(id.to_string())
        }
        Some(_) => Err(p.bad(format!("`{key}`: no such language, country or character set; fontView.listGlyphSets names them"))),
        None => gq::check_script_id(id, &data).map_err(|e| bad(p, key, e)),
    };
    ids.into_iter().map(checked).collect()
}

/// What the Languages section lists by choice, where it is kept: the scripts in the user settings; the languages, character
/// sets and countries in the font, or in the settings too without one.
pub(super) struct Listing {
    scripts: Vec<String>,
    kept: Option<Vec<String>>,
}

impl Listing {
    pub(super) fn read(s: &Session) -> Result<Listing> {
        Ok(Listing { scripts: set_scripts(s)?, kept: s.font().map(font_languages).ok() })
    }

    fn hide(&mut self, hide: &[String], show: &[String]) {
        for list in [Some(&mut self.scripts), self.kept.as_mut()].into_iter().flatten() {
            list.retain(|id| !hide.contains(id) || show.contains(id));
        }
    }

    /// Lists `ids` and returns those that were not listed.
    pub(super) fn show(&mut self, p: &Params, ids: Vec<String>) -> Result<Vec<String>> {
        let mut new = Vec::new();
        for id in ids {
            if self.scripts.contains(&id) || self.kept.as_ref().is_some_and(|kept| kept.contains(&id)) {
                continue;
            }
            let (list, whose) = match &mut self.kept {
                Some(kept) if id.contains('/') => (kept, "a font keeps at most"),
                _ => (&mut self.scripts, "the Languages section lists by choice at most"),
            };
            if list.len() >= gq::MAX_VISIBLE_SCRIPTS {
                return Err(p.bad(format!("{whose} {} entries", gq::MAX_VISIBLE_SCRIPTS)));
            }
            list.push(id.clone());
            new.push(id);
        }
        Ok(new)
    }

    pub(super) fn changes_font(&self, s: &Session) -> bool {
        self.kept.as_ref().is_some_and(|kept| s.font().is_ok_and(|font| *kept != font_languages(font)))
    }

    /// Keeps the font's part in `font`.
    pub(super) fn put_in(&self, p: &Params, font: &mut Font) -> Result<()> {
        keep_languages(font, self.kept.as_deref().unwrap_or_default()).map_err(|e| p.bad(e))
    }

    pub(super) fn store_scripts(&self, s: &mut Session) -> Result<()> {
        s.settings_mut().set_reserved(Reserved::VisibleScripts, &self.scripts)?;
        Ok(())
    }
}

// ── List View cells (H11.fv.2) ──────────────────────────────────────────────────────────────────

/// Longest text a cell takes, in characters.
pub const MAX_CELL_CHARS: usize = 4096;

const CATEGORIES: [&str; 8] = ["Letter", "Mark", "Number", "Punctuation", "Separator", "Symbol", "Space", "Other"];
const CASES: [(&str, &str); 5] =
    [("upper", "Uppercase"), ("lower", "Lowercase"), ("smallCaps", "Small Caps"), ("minor", "Minor"), ("noCase", "No Case")];
const DIRECTIONS: [&str; 5] = ["LTR", "RTL", "BIDI", "VTR", "VTL"];

/// How a List View cell is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorKind {
    Text,
    Choice,
    Toggle,
    None,
}

impl EditorKind {
    fn id(self) -> &'static str {
        match self {
            EditorKind::Text => "text",
            EditorKind::Choice => "choice",
            EditorKind::Toggle => "toggle",
            EditorKind::None => "none",
        }
    }
}

/// How the cell of `column` is edited for `glyphs`.
fn editor_kind(font: &Font, column: Column, glyphs: &[String]) -> EditorKind {
    match column {
        // The cell holds one line; a longer note is edited in Info for Selection.
        Column::Note => {
            let long = glyphs.iter().any(|g| font.glyph(g).is_some_and(|g| g.info.note.trim_end().lines().nth(1).is_some()));
            if long { EditorKind::None } else { EditorKind::Text }
        }
        Column::Name => {
            if glyphs.len() == 1 {
                EditorKind::Text
            } else {
                EditorKind::None
            }
        }
        Column::Unicode
        | Column::ProductionName
        | Column::Script
        | Column::SubCategory
        | Column::Tags
        | Column::SortName
        | Column::Components
        | Column::Lsb
        | Column::Rsb
        | Column::Width
        | Column::LeftGroup
        | Column::RightGroup
        | Column::TopGroup
        | Column::BottomGroup
        | Column::Tsb
        | Column::Bsb
        | Column::VertWidth
        | Column::VertOrigin => EditorKind::Text,
        Column::Category | Column::Case | Column::Direction | Column::Color | Column::Status => EditorKind::Choice,
        Column::Export => EditorKind::Toggle,
        Column::Id | Column::Char | Column::LastChanged => EditorKind::None,
    }
}

/// The glyphs an edit changes: at least one, all in the font.
fn edited_glyphs(p: &Params, font: &Font) -> Result<Vec<String>> {
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` names no glyph"));
    }
    Ok(names)
}

/// What a glyph's cell of `column` stands for in the editor: for a choice, the value of the entry it shows.
fn editor_value(font: &Font, cell: &Cell<'_>, column: Column) -> String {
    match column {
        Column::Category | Column::Case | Column::Direction if cell.is_derived(column) => String::new(),
        // A stored noCase shows as an empty cell; the pop-up shows its No Case entry.
        Column::Case if cell.text(column).is_empty() => "noCase".to_string(),
        Column::Color => match cell.glyph.info.color {
            Some(glyphcraft_model::ColorLabel::Index(i)) => i.to_string(),
            _ => cell.text(column),
        },
        Column::Status => status::stored_status(font, &cell.glyph.name).map(|c| c.to_string()).unwrap_or_default(),
        _ => cell.text(column),
    }
}

/// The entries of the pop-up of `column`. `automatic` is the glyph data's value the Automatic entry names; a
/// `current` value outside the list keeps an entry of its own.
fn choices(font: &Font, column: Column, current: &str, automatic: Option<&str>, labels: &[String; 12]) -> Vec<Value> {
    let entry = |value: &str, label: &str| json!({"value": value, "label": label});
    let mut out: Vec<Value> = Vec::new();
    match column {
        Column::Color => {
            out.push(entry("", "No Color"));
            out.extend(labels.iter().enumerate().map(|(i, n)| entry(&i.to_string(), n)));
        }
        Column::Status => {
            out.push(entry("", "No Status"));
            out.extend(status::definitions(font).iter().map(|d| entry(&d.code.to_string(), &d.name)));
        }
        _ => {
            let list: Vec<(&str, &str)> = match column {
                Column::Case => CASES.to_vec(),
                Column::Direction => DIRECTIONS.iter().map(|d| (*d, *d)).collect(),
                _ => CATEGORIES.iter().map(|c| (*c, *c)).collect(),
            };
            let name = |value: &str| list.iter().find(|(v, _)| *v == value).map_or(value, |(_, n)| *n).to_string();
            let label = match automatic.filter(|t| !t.is_empty()) {
                Some(text) => format!("Automatic ({})", name(text)),
                None => "Automatic".to_string(),
            };
            out.push(entry("", &label));
            out.extend(list.iter().map(|(v, n)| entry(v, n)));
        }
    }
    if !out.iter().any(|e| e.get("value").and_then(Value::as_str) == Some(current)) {
        out.push(entry(current, current));
    }
    out
}

fn cell_editor(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.cellEditor", v)?;
    let font = s.font()?.clone();
    let column = rows::column(&p, "column", p.str("column")?)?;
    let glyphs = edited_glyphs(&p, &font)?;
    let master = rows::master_id(&p, &font)?;
    let props = Props::of(s, &font)?;
    let lister = Lister::new(&font, &master, &props);
    let cells: Vec<Cell<'_>> = glyphs.iter().filter_map(|g| lister.cell(g)).collect();
    let values: Vec<String> = cells.iter().map(|c| editor_value(&font, c, column)).collect();
    let first = values.first().cloned().unwrap_or_default();
    let mixed = values.iter().any(|v| *v != first);
    let current = if mixed { String::new() } else { first };
    let kind = editor_kind(&font, column, &glyphs);
    let mut out = Map::new();
    out.insert("column".into(), json!(column.id()));
    out.insert("kind".into(), json!(kind.id()));
    out.insert("current".into(), json!(current));
    out.insert("mixed".into(), json!(mixed));
    if kind == EditorKind::Choice {
        // Automatic names the glyph data's value when every glyph takes the same one from it.
        let derived: Vec<String> = cells.iter().filter(|c| c.is_derived(column)).map(|c| c.text(column)).collect();
        let automatic = derived.first().filter(|t| derived.len() == cells.len() && derived.iter().all(|d| d == *t)).map(String::as_str);
        out.insert("choices".into(), json!(choices(&font, column, &current, automatic, &props.labels)));
    }
    Ok(Value::Object(out))
}

/// Null for an empty text, else the text.
fn or_null(text: &str) -> Value {
    if text.is_empty() { Value::Null } else { json!(text) }
}

/// The value a choice column's text picks: empty or Automatic returns to the glyph data's value; a label picks its
/// value.
fn choice_param(column: Column, text: &str) -> Value {
    if text.is_empty() || text.eq_ignore_ascii_case("automatic") {
        return Value::Null;
    }
    let found = match column {
        Column::Case => CASES.iter().find(|(v, n)| v.eq_ignore_ascii_case(text) || n.eq_ignore_ascii_case(text)).map(|(v, _)| *v),
        Column::Direction => DIRECTIONS.iter().find(|d| d.eq_ignore_ascii_case(text)).copied(),
        _ => CATEGORIES.iter().find(|c| c.eq_ignore_ascii_case(text)).copied(),
    };
    json!(found.unwrap_or(text))
}

/// The `color` parameter a Color cell's text gives: the label index, or null for none. A label goes by the person's name
/// for it (`labels`) and by its color's.
fn color_param(text: &str, labels: &[String; 12]) -> Value {
    if text.is_empty() || text.eq_ignore_ascii_case("no color") {
        return Value::Null;
    }
    let same = |name: &str| name.eq_ignore_ascii_case(text);
    if let Some(i) = labels.iter().position(|name| same(name)).or_else(|| COLOR_LABELS.iter().position(|name| same(name))) {
        return json!(i);
    }
    match text.parse::<u64>() {
        Ok(i) => json!(i),
        Err(_) => json!(text),
    }
}

/// The commands an edit of `column` to `text` runs on `glyphs`, in order; none when the text sets nothing.
fn cell_commands(
    p: &Params,
    column: Column,
    glyphs: &[String],
    master: &str,
    text: &str,
    labels: &[String; 12],
) -> Result<Vec<(&'static str, Value)>> {
    let list = |t: &str| t.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let one = |id: &'static str, params: Value| Ok(vec![(id, params)]);
    let metric = |id: &'static str| {
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let value = match text.parse::<f64>() {
            Ok(n) if n.is_finite() => json!(n),
            _ => json!(text),
        };
        one(id, json!({"glyphs": glyphs, "layer": master, "value": value}))
    };
    match column {
        Column::Unicode => one("glyph.setUnicodes", json!({"glyphs": glyphs, "unicodes": list(text)})),
        Column::ProductionName => one("glyph.setProductionName", json!({"glyphs": glyphs, "productionName": or_null(text)})),
        Column::Script => one("glyph.setScript", json!({"glyphs": glyphs, "script": or_null(text)})),
        Column::Category => one("glyph.setCategory", json!({"glyphs": glyphs, "category": choice_param(column, text)})),
        Column::SubCategory => one("glyph.setCategory", json!({"glyphs": glyphs, "subCategory": or_null(text)})),
        Column::Case => one("glyph.setCase", json!({"glyphs": glyphs, "case": choice_param(column, text)})),
        Column::Direction => one("glyph.setDirection", json!({"glyphs": glyphs, "direction": choice_param(column, text)})),
        Column::SortName => one("glyph.setSortName", json!({"glyphs": glyphs, "sortName": or_null(text)})),
        Column::Note => one("glyph.setNote", json!({"glyphs": glyphs, "note": text})),
        Column::LeftGroup => one("kerning.setLeftGroup", json!({"glyphs": glyphs, "group": or_null(text)})),
        Column::RightGroup => one("kerning.setRightGroup", json!({"glyphs": glyphs, "group": or_null(text)})),
        Column::Color => one("glyph.setColorLabel", json!({"glyphs": glyphs, "color": color_param(text, labels)})),
        Column::TopGroup => one("kerning.setTopGroup", json!({"glyphs": glyphs, "group": or_null(text)})),
        Column::BottomGroup => one("kerning.setBottomGroup", json!({"glyphs": glyphs, "group": or_null(text)})),
        Column::Tsb => metric("spacing.setTopSidebearing"),
        Column::Bsb => metric("spacing.setBottomSidebearing"),
        Column::VertWidth => metric("spacing.setVerticalWidth"),
        Column::VertOrigin => metric("spacing.setVerticalOrigin"),
        Column::Lsb => metric("spacing.setLeftSidebearing"),
        Column::Rsb => metric("spacing.setRightSidebearing"),
        Column::Width => metric("spacing.setWidth"),
        Column::Tags => {
            let tags: Vec<&str> = text.split(',').map(str::trim).filter(|t| !t.is_empty()).collect();
            one("glyph.setTags", json!({"glyphs": glyphs, "tags": tags}))
        }
        Column::Components => {
            let names = list(text);
            Ok(glyphs.iter().map(|g| ("glyph.setComponents", json!({"glyph": g, "layer": master, "components": names}))).collect())
        }
        Column::Export => {
            let on = match text.to_ascii_lowercase().as_str() {
                "yes" | "true" | "on" | "1" => true,
                "no" | "false" | "off" | "0" => false,
                _ => return Err(p.bad("the Exports cell takes yes or no")),
            };
            one("glyph.setExport", json!({"glyphs": glyphs, "export": on}))
        }
        Column::Status => {
            let status = if text.is_empty() || text.eq_ignore_ascii_case("no status") {
                Value::Null
            } else {
                text.parse::<i64>().map_or_else(|_| json!(text), |code| json!(code))
            };
            one("glyph.setStatus", json!({"glyphs": glyphs, "status": status}))
        }
        Column::Name => {
            let [glyph] = glyphs else { return Err(p.bad("the Name cell renames one glyph at a time")) };
            if text.is_empty() || text == glyph {
                return Ok(Vec::new());
            }
            one("glyph.rename", json!({"glyph": glyph, "newName": text}))
        }
        Column::Id | Column::Char | Column::LastChanged => Err(p.bad(format!("the {} column cannot be edited", column.label()))),
    }
}

fn set_cell(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.setCell", v)?;
    let font = s.font()?.clone();
    let column = rows::column(&p, "column", p.str("column")?)?;
    let glyphs = edited_glyphs(&p, &font)?;
    let master = rows::master_id(&p, &font)?;
    let text = p.str("text")?;
    if text.chars().count() > MAX_CELL_CHARS {
        return Err(p.bad(format!("`text` is longer than {MAX_CELL_CHARS} characters")));
    }
    // Components runs one command per `glyph`, which would refuse the whole cell for a locked one.
    let mut glyphs = glyphs.to_vec();
    let locked = if matches!(column, Column::Components) { skip_locked(&font, &mut glyphs) } else { Vec::new() };
    let calls = cell_commands(&p, column, &glyphs, &master, text.trim(), &s.settings().label_names())?;
    let Some(&(command, _)) = calls.first() else {
        let mut reply = json!({"column": column.id(), "command": null, "changed": false, "result": null});
        report_locked(&mut reply, locked);
        return Ok(reply);
    };
    let before = s.doc()?.font.clone();
    let run = |s: &mut Session| calls.iter().map(|(id, params)| s.execute(id, params)).collect::<Result<Vec<Value>>>();
    // Components takes one command per glyph: together they are one undo step.
    let mut results = if calls.len() > 1 {
        let label = registry::find(command).map_or("Set List View Cell", |c| c.label);
        s.one_step(label, run)?
    } else {
        run(s)?
    };
    let changed = !Arc::ptr_eq(&before, &s.doc()?.font);
    let result = match results.len() {
        1 => results.pop().unwrap_or(Value::Null),
        _ => json!(results),
    };
    // What the command skipped is listed beside `result` too, where notices read it.
    let mut skipped = locked;
    skipped.extend(result.get("skipped").and_then(Value::as_array).into_iter().flatten().cloned());
    let mut reply = json!({"column": column.id(), "command": command, "changed": changed, "result": result});
    report_locked(&mut reply, skipped);
    Ok(reply)
}

fn next_cell(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.nextCell", v)?;
    let font = s.font()?.clone();
    let column = rows::column(&p, "column", p.str("column")?)?;
    let glyph = p.str("glyph")?;
    if font.glyph(glyph).is_none() {
        return Err(p.bad(format!("`glyph`: there is no glyph `{glyph}`")));
    }
    let forward = match p.str("direction")? {
        "tab" => true,
        "backtab" => false,
        "return" => {
            if p.opt_strings("selected")?.is_some_and(|s| s.len() > 1) {
                return Ok(Value::Null);
            }
            if p.opt_array("order")?.is_some_and(|a| a.len() > MAX_GLYPHS) {
                return Err(p.bad(format!("`order` holds more than {MAX_GLYPHS} names")));
            }
            let order: Vec<String> = match p.opt_strings("order")? {
                Some(names) => names.into_iter().map(str::to_string).collect(),
                None => rows::display_order(&font).into_iter().map(str::to_string).collect(),
            };
            let next = order.iter().skip_while(|n| n.as_str() != glyph).nth(1);
            return Ok(next.map_or(Value::Null, |n| json!({"glyph": n, "column": column.id()})));
        }
        other => return Err(p.bad(format!("`direction`: `{other}` is not tab, backtab or return"))),
    };
    let columns: Vec<Column> = match p.opt_strings("columns")? {
        None => Column::ALL.to_vec(),
        Some(ids) => ids.into_iter().map(|id| rows::column(&p, "columns", id)).collect::<Result<_>>()?,
    };
    // Tab stops are the text cells; Name is renamed in place, not tabbed into.
    let one = [glyph.to_string()];
    let stops: Vec<Column> = columns.into_iter().filter(|c| *c != Column::Name && editor_kind(&font, *c, &one) == EditorKind::Text).collect();
    let at = stops.iter().position(|c| *c == column);
    let to = at.and_then(|at| if forward { at.checked_add(1) } else { at.checked_sub(1) }).and_then(|at| stops.get(at));
    Ok(to.map_or(Value::Null, |c| json!({"glyph": glyph, "column": c.id()})))
}

// ── Sidebar selection and Info for Selection (H11.fv.3) ─────────────────────────────────────────

/// How deep the sidebar tree is read for a range's order.
const MAX_SIDEBAR_DEPTH: usize = 32;
/// Most guides and shapes an Info for Selection request names.
const MAX_INFO_ITEMS: usize = 100_000;

/// Whether `path` is the All entry, which stands for no selection.
fn is_all(path: &[String]) -> bool {
    matches!(path, [only] if only == "all")
}

/// A path as the query takes it: text, or a list when a part holds `/`.
fn path_value(path: &[String]) -> Value {
    if path.iter().any(|p| p.contains('/')) { json!(path) } else { json!(path.join("/")) }
}

/// The entries of the sidebar tree `items`, depth first, in the order the sidebar lists them; sections left out.
fn sidebar_order(items: &[Value], depth: usize, out: &mut Vec<Vec<String>>) {
    if depth > MAX_SIDEBAR_DEPTH {
        return;
    }
    for item in items {
        let path: Vec<String> =
            item.get("path").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        let section = item.get("kind").and_then(Value::as_str) == Some("section");
        if !path.is_empty() && !section {
            out.push(path);
        }
        if let Some(children) = item.get("children").and_then(Value::as_array) {
            sidebar_order(children, depth + 1, out);
        }
    }
}

/// Shift-click on `clicked`: the entries of its section from the last one selected there to it, in sidebar order,
/// with the other sections' entries kept. Without a selected entry in that section, the clicked one is added.
fn range(s: &mut Session, current: &[Vec<String>], clicked: &[String], master: Option<&str>) -> Result<Vec<Vec<String>>> {
    let section = clicked.first().cloned().unwrap_or_default();
    let mut next = current.to_vec();
    let Some(anchor) = current.iter().rev().find(|c| c.first() == Some(&section)).cloned() else {
        next.push(clicked.to_vec());
        return Ok(next);
    };
    let mut params = Map::new();
    params.insert("sidebar".into(), json!(true));
    params.insert("knownCompatibility".into(), json!(true));
    if let Some(m) = master {
        params.insert("master".into(), json!(m));
    }
    let tree = query_glyphs(s, &Value::Object(params))?;
    let mut order = Vec::new();
    sidebar_order(tree.get("sidebar").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(), 0, &mut order);
    order.retain(|p| p.first() == Some(&section));
    let (Some(a), Some(b)) = (order.iter().position(|p| *p == anchor), order.iter().position(|p| p == clicked)) else {
        next.push(clicked.to_vec());
        return Ok(next);
    };
    let span = order.get(a.min(b)..=a.max(b)).unwrap_or_default();
    next.retain(|c| c.first() != Some(&section));
    next.extend(span.iter().filter(|p| **p != anchor).cloned());
    // The anchor goes last, so it stays the anchor for the next Shift-click.
    next.push(anchor);
    Ok(next)
}

fn select_entries(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.selectEntries", v)?;
    let current = match p.opt_array("current")? {
        None => Vec::new(),
        Some(list) if list.len() > gq::MAX_ENTRIES => {
            return Err(p.bad(format!("`current` holds {} paths; at most {} are allowed", list.len(), gq::MAX_ENTRIES)));
        }
        Some(list) => list.iter().map(|e| gq::parse_path(e).map_err(|e| bad(&p, "current", e))).collect::<Result<Vec<_>>>()?,
    };
    let clicked = path(&p, "clicked")?;
    let master = p.opt_str("master")?;
    if p.opt_array("selected")?.is_some_and(|a| a.len() > MAX_GLYPHS) {
        return Err(p.bad(format!("`selected` holds more than {MAX_GLYPHS} names")));
    }
    let selected = p.opt_strings("selected")?.unwrap_or_default();
    let next = match p.opt_str("mode")?.unwrap_or("replace") {
        "replace" => vec![clicked.clone()],
        "toggle" => {
            let mut next = current.clone();
            match next.iter().position(|c| *c == clicked) {
                Some(i) => {
                    next.remove(i);
                }
                None => next.push(clicked.clone()),
            }
            next
        }
        "range" => range(s, &current, &clicked, master)?,
        other => return Err(p.bad(format!("`mode` must be \"replace\", \"toggle\" or \"range\", got \"{other}\""))),
    };
    // All is the absence of a selection: choosing it drops the rest.
    let mut next = if is_all(&clicked) { Vec::new() } else { next };
    next.retain(|p| !is_all(p));
    let mut seen = HashSet::new();
    next.retain(|p| seen.insert(p.clone()));
    if next.len() > gq::MAX_ENTRIES {
        return Err(p.bad(format!("at most {} sidebar entries can be selected at once", gq::MAX_ENTRIES)));
    }
    let entries: Vec<Value> = next.iter().map(|e| path_value(e)).collect();
    let mut query = Map::new();
    if !entries.is_empty() {
        query.insert("entries".into(), json!(entries));
    }
    if let Some(search) = p.get("search") {
        query.insert("search".into(), search.clone());
    }
    if let Some(m) = master {
        query.insert("master".into(), json!(m));
    }
    query.insert("knownCompatibility".into(), json!(true));
    // A selection the query refuses is refused here too.
    let result = query_glyphs(s, &Value::Object(query))?;
    let shown: HashSet<&str> =
        result.get("glyphs").and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let glyphs: Vec<&str> = selected.into_iter().filter(|n| shown.contains(n)).collect();
    Ok(json!({ "entries": entries, "glyphs": glyphs, "count": shown.len() }))
}

/// The keys of `selection.morePanels`' `selection`, in the order their panels come, with those panels.
const MORE_INFO: [(&[&str], &[&str]); 4] = [
    (&["points", "segments", "shapes"], &["infoBox", "palette.fitCurve"]),
    (&["guides"], &["infoBox"]),
    (&["anchors"], &["palette.anchorContext", "infoBox"]),
    (&["components"], &["infoBox", "palette.smartComponent"]),
];

fn more_panels(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("selection.morePanels", v)?;
    let tool = p.opt_str("tool")?;
    if let Some(id) = tool
        && !glyphcraft_tools::TOOLS.iter().any(|t| t.id == id)
    {
        return Err(p.bad(format!("`tool`: there is no tool `{id}`")));
    }
    let selection = p.opt_object("selection")?;
    for (key, list) in selection.into_iter().flatten() {
        if !MORE_INFO.iter().any(|(keys, _)| keys.contains(&key.as_str())) {
            return Err(p.bad(format!("`selection.{key}` is not a kind of selection")));
        }
        if !list.is_array() {
            return Err(p.bad(format!("`selection.{key}` must be a list")));
        }
    }
    let selected = |key: &&str| selection.and_then(|m| m.get(*key)).and_then(Value::as_array).is_some_and(|l| !l.is_empty());
    let mut panels: Vec<&str> = Vec::new();
    match p.opt_str("front")?.unwrap_or("fontView") {
        "fontView" => panels.extend(["fontInfo.font", "fontView.inspector"]),
        "text" => panels.push("infoBox"),
        "editView" => {
            match tool {
                Some("trueTypeInstructor") => panels.push("hinting.tt"),
                Some("measurement") => panels.push("palette.dimensions"),
                _ => {}
            }
            for (_, related) in MORE_INFO.iter().filter(|(keys, _)| keys.iter().any(selected)) {
                panels.extend_from_slice(related);
            }
            panels.push("infoBox");
        }
        other => return Err(p.bad(format!("`front` must be \"fontView\", \"editView\" or \"text\", got \"{other}\""))),
    }
    panels.push("selectionInfo");
    let mut seen = HashSet::new();
    panels.retain(|id| seen.insert(*id));
    Ok(json!({ "panels": panels }))
}

fn info_command(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("selection.infoCommand", v)?;
    let panel = json!({"action": "panel", "panel": "selectionInfo"});
    match p.opt_str("front")?.unwrap_or("fontView") {
        "fontView" | "text" => return Ok(panel),
        "editView" => {}
        other => return Err(p.bad(format!("`front` must be \"fontView\", \"editView\" or \"text\", got \"{other}\""))),
    }
    let font = s.font()?.clone();
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("`glyph`: there is no glyph `{name}`")))?;
    let layer = match p.opt_str("layer")? {
        Some(id) => glyph.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("`layer`: `{name}` has no layer `{id}`")))?,
        None => font.masters.first().and_then(|m| glyph.layer(&m.id)).ok_or_else(|| p.bad(format!("`{name}` has no layer for the first master")))?,
    };
    let side = match p.opt_str("side")? {
        None => LayerSide::Foreground,
        Some(t) => LayerSide::parse(t).ok_or_else(|| p.bad("`side` must be \"foreground\" or \"background\""))?,
    };
    let guides = p.opt_array("guides")?.map(Vec::as_slice).unwrap_or_default();
    let shapes_given = p.opt_array("shapes")?.map(Vec::as_slice).unwrap_or_default();
    if guides.len() > MAX_INFO_ITEMS || shapes_given.len() > MAX_INFO_ITEMS {
        return Err(p.bad(format!("`guides` and `shapes` hold at most {MAX_INFO_ITEMS} entries each")));
    }
    let mut shapes = BTreeSet::new();
    for v in shapes_given {
        let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad("`shapes` holds shape indices"))?;
        shapes.insert(i);
    }
    let nodes = p.opt_int("nodes", 0, i64::MAX)?.unwrap_or(0);
    // One global guide selected alone: its scope rules.
    if let [guide] = guides
        && nodes == 0
        && shapes.is_empty()
        && guide.get("scope").and_then(Value::as_str) == Some("global")
    {
        let index =
            guide.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad("a guide's `index` is required"))?;
        if let Some(g) = font.master(&layer.master).ok().and_then(|m| m.guides.get(index)) {
            let mut params = Map::new();
            params.insert("glyph".into(), json!(glyph.name));
            params.insert("layer".into(), json!(layer.id));
            if side == LayerSide::Background {
                params.insert("side".into(), json!(side.as_str()));
            }
            params.insert("guide".into(), json!({"scope": "global", "index": index}));
            params.insert("filter".into(), json!(g.filter.clone().unwrap_or_default()));
            return Ok(json!({"action": "guideScope", "command": "guide.setProperties", "params": params}));
        }
    }
    if guides.is_empty() && nodes == 0 && shapes.is_empty() {
        let data = s.glyph_data()?;
        if glyphcraft_model::smart::is_smart_glyph(glyph, &data) {
            return Ok(json!({"action": "command", "command": "smartGlyph.showSettings"}));
        }
    } else if any_smart(&font, layer.parts(side).shapes, &shapes) {
        return Ok(json!({"action": "command", "command": "smartComponent.showSettings"}));
    }
    Ok(panel)
}
