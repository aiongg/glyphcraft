//! Renaming glyphs and the references to them (`glyph.rename`, `edit.findAndReplace`,
//! `glyph.updateGlyphInfo`).
//!
//! [`rename_glyphs`] renames several glyphs at once and rewrites every reference the model holds
//! by name: components (in layers and their backgrounds), metrics keys (of the glyph and of its
//! layers), corner, cap, segment and brush components, kerning pairs, UFO groups, the `glyphOrder`
//! parameter of the font and its instances, the links of global power guides, `MATH` variants, the
//! CID map, the lists each master keeps of its UFO ([`crate::ufo_kept`]), what the font keeps of its
//! designspace (`designspace_names`) and the glyph lists of ufo2ft's filters ([`FILTERS_KEY`]). Text the model does not
//! parse into glyph names (feature code, kerning contexts, other custom parameters, other hints,
//! display strings) is left alone; the report lists where an old name still occurs there.
//!
//! Every rename happens in one pass with one name map, so chains and swaps (`a` → `b` while
//! `b` → `c`) work. [`crate::place_by_sort_key`] moves renamed glyphs to the place the default sort key
//! gives them (`glyphOrder.default`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_plist::{Str, Value};
use serde::Serialize;

use crate::attach::used_glyph;
use crate::cid::CID_MAP_KEY;
use crate::fc_keys::AUDIT;
use crate::fc_keys::POWER_LINE_LINKS;
use crate::{
    Font, GLYPH_ORDER_PARAM, Glyph, GlyphTable, Hint, KernContext, KernPattern, KernTable, MAX_NAME_LEN, MetricsKeys, ModelError, Params, Shape,
    UserData, check_name, guide_data, side_group,
};

/// The user data of a glyph or layer that holds its `MATH` size variants and assemblies: glyph names
/// in lists, alone or first in an assembly's part.
const MATH_VARIANTS_KEY: &str = "com.nagwa.MATHPlugin.variants";

/// The user data of a font, a master or an instance that holds ufo2ft's filter list.
pub const FILTERS_KEY: &str = "com.github.googlei18n.ufo2ft.filters";
/// The lists of glyph names an entry of that list may limit its filter with.
const FILTER_LISTS: [&str; 2] = ["include", "exclude"];

/// Most bytes [`shown_name`] shows.
const MAX_SHOWN_NAME: usize = MAX_NAME_LEN;

/// `name` as a [`GlyphReference::place`] shows it, cut after [`MAX_SHOWN_NAME`] bytes. A file can give a rule, an instance, a
/// layer or a parameter a name of any length, and the place is written once for every glyph it names.
pub fn shown_name(name: &str) -> &str {
    name.get(..name.floor_char_boundary(MAX_SHOWN_NAME)).unwrap_or_default()
}

/// One glyph renamed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Renamed {
    pub from: String,
    pub to: String,
}

/// A place that names a glyph: `name` is the old name, `place` says where, in words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GlyphReference {
    pub name: String,
    pub place: String,
}

/// What [`rename_glyphs`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameReport {
    /// The glyphs renamed, in the order asked for.
    pub renamed: Vec<Renamed>,
    /// References rewritten to the new names, and places that had a new name before a glyph did: these mean the renamed glyph
    /// from now on, and the place says so.
    pub updated: Vec<GlyphReference>,
    /// Places that still use an old name: text the model keeps unparsed.
    pub still_used: Vec<GlyphReference>,
}

/// Old name → new name.
type Names<'a> = HashMap<&'a str, &'a str>;

/// The new names of `map` (old name → new name) that no glyph had, each with its old one.
pub(crate) fn free_names<'a>(map: &Names<'a>) -> Names<'a> {
    map.iter().map(|(old, new)| (*new, *old)).filter(|(new, _)| !map.contains_key(new)).collect()
}

/// The place of a reference to `new`, a name that no glyph had before this rename.
pub(crate) fn named_before(place: &str, new: &str) -> String {
    format!("{place}, which already named `{new}`")
}

/// Renames glyphs (`(old, new)` pairs) and every reference to them the model holds by name.
/// Pairs whose names are equal are ignored. Fails, changing nothing, when an old name is not a
/// glyph or is given twice, a new name is not usable ([`crate::Font::check`]'s name rule), or a
/// new name would be taken by another glyph after the renames.
pub fn rename_glyphs(font: &mut Font, renames: &[(String, String)]) -> Result<RenameReport, ModelError> {
    let pairs: Vec<(&str, &str)> = renames.iter().filter(|(a, b)| a != b).map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let mut map: Names = HashMap::with_capacity(pairs.len());
    let mut at: HashMap<usize, &str> = HashMap::with_capacity(pairs.len());
    for (old, new) in &pairs {
        let i = font.glyphs.position(old).ok_or_else(|| ModelError::NoSuchGlyph(old.to_string()))?;
        if map.insert(*old, *new).is_some() {
            return Err(ModelError::BadName { what: "glyph", problem: format!("`{old}` is renamed twice") });
        }
        if new.is_empty() {
            return Err(ModelError::EmptyGlyphName);
        }
        check_name("glyph", new)?;
        at.insert(i, *new);
    }
    if map.is_empty() {
        return Ok(RenameReport::default());
    }
    let kept: HashSet<&str> = font.glyphs.iter().enumerate().filter(|(i, _)| !at.contains_key(i)).map(|(_, g)| g.name.as_str()).collect();
    let mut taken = HashSet::with_capacity(pairs.len());
    for (_, new) in &pairs {
        if kept.contains(new) || !taken.insert(*new) {
            return Err(ModelError::DuplicateGlyph(new.to_string()));
        }
    }

    crate::ufo_kept::rename_glyphs(font, &map);
    let mut report =
        RenameReport { renamed: pairs.iter().map(|(a, b)| Renamed { from: a.to_string(), to: b.to_string() }).collect(), ..RenameReport::default() };
    let mut glyphs = Vec::with_capacity(font.glyphs.len());
    for (i, g) in font.glyphs.iter().enumerate() {
        let mut arc = Arc::clone(g);
        let new_name = at.get(&i);
        if new_name.is_some() || glyph_refers(&arc, &map) {
            let glyph = Arc::make_mut(&mut arc);
            if let Some(n) = new_name {
                glyph.name = n.to_string();
            }
            update_glyph(glyph, &map, &mut report.updated);
        }
        hints_using(&arc, &map, &mut report.still_used);
        glyphs.push(arc);
    }
    font.glyphs = GlyphTable::from_glyphs(glyphs);

    update_kerning(font, &map, &mut report);
    update_groups(font, &map, &mut report.updated);
    update_power_guides(font, &map, &mut report.updated);
    update_cid_map(font, &map, &mut report.updated);
    update_glyph_order(font, &map, &mut report.updated);
    update_ignored_findings(font, &map, &mut report.updated);
    update_variation_sequences(font, &map, &mut report.updated);
    crate::designspace_names::rename_glyphs(font, &map, &mut report.updated);
    update_filters(font, &map, &mut report.updated);
    if font.bitmap_strikes.iter().any(|s| s.glyphs.iter().any(|g| map.contains_key(g.glyph.as_str()))) {
        crate::strike::rename_in_strikes(Arc::make_mut(&mut font.bitmap_strikes).as_mut_slice(), &map);
    }
    font_text_using(font, &map, &mut report.still_used);
    Ok(report)
}

/// `glyph` with the references inside it as [`rename_glyphs`] rewrites them when the glyphs get the names `map` gives (old
/// name → new name); its own name stays. `None` when it refers to none of them.
pub fn with_renamed_references(glyph: &Glyph, map: &HashMap<&str, &str>) -> Option<Glyph> {
    if !glyph_refers(glyph, map) {
        return None;
    }
    let mut out = glyph.clone();
    update_glyph(&mut out, map, &mut Vec::new());
    Some(out)
}

// ── Glyph names inside text ──

/// The byte ranges of the glyph-name tokens in `text`: runs of `A–Z a–z 0–9 _ .`, with a
/// hyphen inside a run when a letter follows it (`A-cy` is one token; `O-4` in a metrics key is
/// `O`, a minus and a number).
fn tokens(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next_is_letter = chars.peek().is_some_and(|(_, n)| n.is_ascii_alphabetic());
        let inside = c.is_ascii_alphanumeric() || c == '_' || c == '.' || (c == '-' && start.is_some() && next_is_letter);
        match (inside, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

/// `text` with every token that is an old name replaced by the new one; `None` when no token is.
fn replace_names(text: &str, map: &Names) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut changed = false;
    for (s, e) in tokens(text) {
        if let Some(new) = text.get(s..e).and_then(|t| map.get(t)) {
            out.push_str(text.get(last..s)?);
            out.push_str(new);
            last = e;
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    out.push_str(text.get(last..)?);
    Some(out)
}

/// The old names `text` mentions as tokens, each once, in the order they first occur. With
/// `after_slash`, only tokens right after a `/` count (glyph names in a display string).
fn mentioned<'m>(text: &str, map: &Names<'m>, after_slash: bool) -> Vec<&'m str> {
    let mut out: Vec<&'m str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for (s, e) in tokens(text) {
        if after_slash && text.get(..s).and_then(|p| p.chars().next_back()) != Some('/') {
            continue;
        }
        if let Some((&old, _)) = text.get(s..e).and_then(|t| map.get_key_value(t))
            && seen.insert(old)
        {
            out.push(old);
        }
    }
    out
}

fn reference(name: &str, place: String) -> GlyphReference {
    GlyphReference { name: name.to_string(), place }
}

// ── Inside glyphs ──

fn keys_refer(keys: &MetricsKeys, map: &Names) -> bool {
    keys.all().iter().any(|(_, v)| v.as_deref().is_some_and(|t| !mentioned(t, map, false).is_empty()))
}

fn shapes_refer(shapes: &[Shape], map: &Names) -> bool {
    shapes.iter().any(|s| matches!(s, Shape::Component(c) if map.contains_key(c.glyph.as_str())))
}

fn hints_refer(hints: &[Hint], map: &Names) -> bool {
    hints.iter().any(|h| used_glyph(h).is_some_and(|(_, n)| map.contains_key(n)))
}

/// Whether a string in `v` is an old name.
fn strings_refer(v: &Value, map: &Names) -> bool {
    let mut found = false;
    v.visit(&mut |x| found |= x.as_str().is_some_and(|s| map.contains_key(s)));
    found
}

fn variants_refer(data: &UserData, map: &Names) -> bool {
    data.get(MATH_VARIANTS_KEY).is_some_and(|v| strings_refer(v, map))
}

fn glyph_refers(g: &Glyph, map: &Names) -> bool {
    keys_refer(&g.info.metrics_keys, map)
        || variants_refer(&g.info.user_data, map)
        || g.layers.iter().any(|l| {
            shapes_refer(&l.shapes, map)
                || keys_refer(&l.info.metrics_keys, map)
                || hints_refer(&l.info.hints, map)
                || variants_refer(&l.info.user_data, map)
                || l.info.background.as_ref().is_some_and(|b| shapes_refer(&b.shapes, map) || hints_refer(&b.hints, map))
        })
}

/// Renames the glyphs that corner, cap, segment and brush components name; `place` gets the kind.
fn update_hints(hints: &mut [Hint], map: &Names, place: &dyn Fn(&str) -> String, out: &mut Vec<GlyphReference>) {
    for h in hints {
        let Some((kind, (old, new))) = used_glyph(h).and_then(|(kind, n)| Some((kind, map.get_key_value(n)?))) else { continue };
        if let Value::Dict(d) = &mut h.value {
            out.push(reference(old, place(kind)));
            d.insert("name", Value::String(Str::new(*new)));
        }
    }
}

/// Renames every string in `v` that is an old name.
fn update_strings(v: &mut Value, map: &Names, place: &dyn Fn() -> String, out: &mut Vec<GlyphReference>) {
    match v {
        Value::String(s) => {
            if let Some((old, new)) = map.get_key_value(s.as_str()) {
                out.push(reference(old, place()));
                *s = Str::new(*new);
            }
        }
        Value::Array(a) => a.items.iter_mut().for_each(|x| update_strings(x, map, place, out)),
        Value::Dict(d) => d.entries.iter_mut().for_each(|(_, x)| update_strings(x, map, place, out)),
        Value::Number(_) | Value::Data(_) | Value::Bool(_) | Value::Date(_) => {}
    }
}

fn update_variants(data: &mut UserData, map: &Names, place: &dyn Fn() -> String, out: &mut Vec<GlyphReference>) {
    if let Some(v) = data.0.get_mut(MATH_VARIANTS_KEY) {
        update_strings(v, map, place, out);
    }
}

fn update_shapes(shapes: &mut [Shape], map: &Names, place: &dyn Fn() -> String, out: &mut Vec<GlyphReference>) {
    for s in shapes {
        if let Shape::Component(c) = s
            && let Some(new) = map.get(c.glyph.as_str())
        {
            out.push(reference(&c.glyph, place()));
            c.glyph = new.to_string();
        }
    }
}

fn update_keys(keys: &mut MetricsKeys, map: &Names, place: &dyn Fn(&str) -> String, out: &mut Vec<GlyphReference>) {
    let fields: [(&str, &mut Option<String>); 7] = [
        ("left", &mut keys.left),
        ("right", &mut keys.right),
        ("width", &mut keys.width),
        ("top", &mut keys.top),
        ("bottom", &mut keys.bottom),
        ("vertWidth", &mut keys.vert_width),
        ("vertOrigin", &mut keys.vert_origin),
    ];
    for (field, value) in fields {
        let Some(text) = value.as_deref() else { continue };
        let olds = mentioned(text, map, false);
        if let Some(new) = replace_names(text, map) {
            for old in olds {
                out.push(reference(old, place(field)));
            }
            *value = Some(new);
        }
    }
}

/// Rewrites the references inside one glyph (already carrying its new name, if renamed).
fn update_glyph(g: &mut Glyph, map: &Names, out: &mut Vec<GlyphReference>) {
    let name = g.name.clone();
    if keys_refer(&g.info.metrics_keys, map) {
        update_keys(&mut g.info.metrics_keys, map, &|field| format!("metrics key `{field}` of `{name}`"), out);
    }
    if variants_refer(&g.info.user_data, map) {
        update_variants(&mut g.info.user_data, map, &|| format!("math variants of `{name}`"), out);
    }
    for l in &mut g.layers {
        let id = shown_name(&l.id).to_string();
        update_shapes(&mut l.shapes, map, &|| format!("component in `{name}`, layer `{id}`"), out);
        if keys_refer(&l.info.metrics_keys, map) {
            update_keys(&mut l.info.metrics_keys, map, &|field| format!("metrics key `{field}` of `{name}`, layer `{id}`"), out);
        }
        if hints_refer(&l.info.hints, map) {
            update_hints(&mut l.info.hints, map, &|kind| format!("{kind} component in `{name}`, layer `{id}`"), out);
        }
        if variants_refer(&l.info.user_data, map) {
            update_variants(&mut l.info.user_data, map, &|| format!("math variants of `{name}`, layer `{id}`"), out);
        }
        if l.info.background.as_ref().is_some_and(|b| shapes_refer(&b.shapes, map) || hints_refer(&b.hints, map))
            && let Some(b) = l.info.background.as_mut()
        {
            update_shapes(&mut b.shapes, map, &|| format!("background component in `{name}`, layer `{id}`"), out);
            update_hints(&mut b.hints, map, &|kind| format!("background {kind} component in `{name}`, layer `{id}`"), out);
        }
    }
}

/// Hints keep their data unparsed: report the old names in it. The glyph a corner, cap, segment or
/// brush component names has been renamed.
fn hints_using(g: &Glyph, map: &Names, out: &mut Vec<GlyphReference>) {
    for l in &g.layers {
        let background = l.info.background.as_ref().map(|b| b.hints.as_slice()).unwrap_or_default();
        for h in l.info.hints.iter().chain(background) {
            if used_glyph(h).is_some() {
                continue;
            }
            for old in strings_mentioning(&h.value, map) {
                out.push(reference(old, format!("hint in `{}`, layer `{}`", g.name, shown_name(&l.id))));
            }
        }
    }
}

/// The old names the strings inside a property-list value mention.
fn strings_mentioning<'m>(v: &Value, map: &Names<'m>) -> Vec<&'m str> {
    let mut out: Vec<&'m str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    v.visit(&mut |x| {
        if let Some(s) = x.as_str() {
            for old in mentioned(s, map, false) {
                if seen.insert(old) {
                    out.push(old);
                }
            }
        }
    });
    out
}

// ── Font-wide data ──

fn renamed_side<'m>(side: &str, map: &Names<'m>) -> Option<&'m str> {
    if side_group(side).is_some() { None } else { map.get(side).copied() }
}

fn table_refers(t: &KernTable, map: &Names) -> bool {
    t.0.iter().flat_map(|m| &m.firsts).any(|f| renamed_side(&f.first, map).is_some() || f.seconds.iter().any(|(s, _)| renamed_side(s, map).is_some()))
}

/// Renames the glyph sides of one direction's pairs. A renamed side that meets a side already
/// spelled with the new name (a pair left over for a glyph that did not exist) merges with it;
/// the pair listed later wins.
fn update_table(t: &mut KernTable, direction: &str, map: &Names, out: &mut Vec<GlyphReference>) {
    for m in &mut t.0 {
        if !m.firsts.iter().any(|f| renamed_side(&f.first, map).is_some() || f.seconds.iter().any(|(s, _)| renamed_side(s, map).is_some())) {
            continue;
        }
        let place = format!("kerning ({direction}), master `{}`", shown_name(&m.master));
        let mut firsts: Vec<crate::KernFirst> = Vec::with_capacity(m.firsts.len());
        let mut index: HashMap<String, usize> = HashMap::with_capacity(m.firsts.len());
        for mut f in std::mem::take(&mut m.firsts) {
            if let Some(new) = renamed_side(&f.first, map) {
                out.push(reference(&f.first, place.clone()));
                f.first = new.to_string();
            }
            for (s, _) in &mut f.seconds {
                if let Some(new) = renamed_side(s, map) {
                    out.push(reference(s, place.clone()));
                    *s = new.to_string();
                }
            }
            match index.get(&f.first).and_then(|i| firsts.get_mut(*i)) {
                Some(existing) => existing.seconds.extend(f.seconds),
                None => {
                    index.insert(f.first.clone(), firsts.len());
                    firsts.push(f);
                }
            }
        }
        for f in &mut firsts {
            dedup_seconds(&mut f.seconds);
        }
        m.firsts = firsts;
    }
}

/// Keeps one pair per second side, at its first position, with the value listed last.
fn dedup_seconds(seconds: &mut Vec<(String, f64)>) {
    let mut at: HashMap<String, usize> = HashMap::with_capacity(seconds.len());
    let mut out: Vec<(String, f64)> = Vec::with_capacity(seconds.len());
    for (s, v) in std::mem::take(seconds) {
        match at.get(&s).and_then(|i| out.get_mut(*i)) {
            Some(slot) => slot.1 = v,
            None => {
                at.insert(s.clone(), out.len());
                out.push((s, v));
            }
        }
    }
    *seconds = out;
}

fn update_kerning(font: &mut Font, map: &Names, report: &mut RenameReport) {
    let k = &font.kerning;
    if table_refers(&k.ltr, map) || table_refers(&k.rtl, map) || table_refers(&k.vertical, map) {
        let k = Arc::make_mut(&mut font.kerning);
        update_table(&mut k.ltr, "left to right", map, &mut report.updated);
        update_table(&mut k.rtl, "right to left", map, &mut report.updated);
        update_table(&mut k.vertical, "vertical", map, &mut report.updated);
    }
    let refers = |c: &KernContext| KernPattern::parse(&c.context).is_some_and(|p| p.glyphs().any(|g| map.contains_key(g)));
    if font.kerning.context.iter().any(refers) {
        update_contexts(&mut Arc::make_mut(&mut font.kerning).context, map, report);
    }
    for c in font.kerning.context.iter().filter(|c| KernPattern::parse(&c.context).is_none()) {
        for old in mentioned(&c.context, map, false) {
            report.still_used.push(reference(old, format!("kerning context `{}`", shown_name(&c.context))));
        }
    }
}

/// Renames the glyphs in the contexts the app reads. A name a context cannot hold (one with a space) leaves the context
/// as it is. Of two contexts that then are the same, the first keeps its values and takes those of the masters it has
/// none for.
fn update_contexts(contexts: &mut Vec<KernContext>, map: &Names, report: &mut RenameReport) {
    let mut at: HashMap<String, usize> = HashMap::with_capacity(contexts.len());
    let mut kept: Vec<KernContext> = Vec::with_capacity(contexts.len());
    for mut c in std::mem::take(contexts) {
        if let Some((text, old)) = renamed_context(&c.context, map) {
            let place = format!("kerning context `{}`", shown_name(&c.context));
            let list = if text.is_some() { &mut report.updated } else { &mut report.still_used };
            list.extend(old.into_iter().map(|name| GlyphReference { name, place: place.clone() }));
            if let Some(text) = text {
                c.context = text;
            }
        }
        match at.get(&c.context).and_then(|i| kept.get_mut(*i)) {
            Some(first) => {
                let more: Vec<_> = c.values.into_iter().filter(|(m, _)| first.value(m).is_none()).collect();
                first.values.extend(more);
            }
            None => {
                at.insert(c.context.clone(), kept.len());
                kept.push(c);
            }
        }
    }
    *contexts = kept;
}

/// `context` with its glyphs renamed (`None` when it cannot hold a new name) and the old names in it; `None` when it
/// names no renamed glyph or is not in the app's form.
fn renamed_context(context: &str, map: &Names) -> Option<(Option<String>, Vec<String>)> {
    let p = KernPattern::parse(context)?;
    let mut seen = HashSet::new();
    let old: Vec<String> = p.glyphs().filter(|g| map.contains_key(g) && seen.insert(*g)).map(str::to_string).collect();
    if old.is_empty() {
        return None;
    }
    Some((p.renamed(&|g| map.get(g).copied()), old))
}

fn update_groups(font: &mut Font, map: &Names, out: &mut Vec<GlyphReference>) {
    if !font.groups.iter().any(|g| g.members.iter().any(|m| map.contains_key(m.as_str()))) {
        return;
    }
    for g in Arc::make_mut(&mut font.groups) {
        for m in &mut g.members {
            if let Some(new) = map.get(m.as_str()) {
                out.push(reference(m, format!("group `{}`", shown_name(&g.name))));
                *m = new.to_string();
            }
        }
    }
}

/// The nodes global power guides, metric lines and zones move ([`guide_data::Link`]).
fn update_power_guides(font: &mut Font, map: &Names, out: &mut Vec<GlyphReference>) {
    let refers = |g: &crate::Guide| guide_data::stored_links(g).is_some_and(|v| strings_refer(v, map));
    let lines_refer = |m: &crate::Master| m.user_data.get(POWER_LINE_LINKS).is_some_and(|v| strings_refer(v, map));
    if !font.masters.iter().any(|m| m.guides.iter().any(refers) || lines_refer(m)) {
        return;
    }
    let labels: Vec<String> = font.masters.iter().map(|m| font.master_label(m).to_string()).collect();
    for (m, label) in Arc::make_mut(&mut font.masters).iter_mut().zip(&labels) {
        let place = format!("power guide of master `{label}`");
        for g in m.guides.iter_mut().filter(|g| refers(g)) {
            if let Some(mut links) = guide_data::stored_links(g).cloned() {
                update_strings(&mut links, map, &|| place.clone(), out);
                guide_data::store_links(g, links);
            }
        }
        // The glyph names are the only strings in the stored links.
        if lines_refer(m)
            && let Some(mut links) = m.user_data.get(POWER_LINE_LINKS).cloned()
        {
            let place = format!("metric line links of master `{label}`");
            update_strings(&mut links, map, &|| place.clone(), out);
            m.user_data.0.insert(POWER_LINE_LINKS, links);
        }
    }
}

/// The glyphs' CIDs ([`crate::cid`]), kept by glyph name in the masters' or the font's user data. An
/// entry left over for a glyph that did not exist gives way to the renamed glyph's.
fn update_cid_map(font: &mut Font, map: &Names, out: &mut Vec<GlyphReference>) {
    let refers =
        |data: &UserData| data.get(CID_MAP_KEY).and_then(Value::as_dict).is_some_and(|d| d.entries.iter().any(|(k, _)| map.contains_key(k.as_str())));
    let mut rename = |data: &mut UserData| {
        let Some(Value::Dict(d)) = data.0.get_mut(CID_MAP_KEY) else { return };
        let taken: HashSet<&str> = d.entries.iter().filter_map(|(k, _)| map.get(k.as_str()).copied()).collect();
        d.entries.retain(|(k, _)| map.contains_key(k.as_str()) || !taken.contains(k.as_str()));
        for (k, _) in &mut d.entries {
            if let Some((old, new)) = map.get_key_value(k.as_str()) {
                out.push(reference(old, "the CID map".to_string()));
                *k = Str::new(*new);
            }
        }
    };
    if font.masters.iter().any(|m| refers(&m.user_data)) {
        Arc::make_mut(&mut font.masters).iter_mut().for_each(|m| rename(&mut m.user_data));
    }
    if refers(&font.info.user_data) {
        rename(&mut Arc::make_mut(&mut font.info).user_data);
    }
}

/// The glyphs the listed variation sequences select.
fn update_variation_sequences(font: &mut Font, map: &Names, out: &mut Vec<GlyphReference>) {
    if !font.info.variation_sequences.iter().any(|s| map.contains_key(s.glyph.as_str())) {
        return;
    }
    for s in &mut Arc::make_mut(&mut font.info).variation_sequences {
        if let Some((old, new)) = map.get_key_value(s.glyph.as_str()) {
            out.push(reference(old, format!("the variation sequence {:04X} {:04X}", s.base, s.selector)));
            s.glyph = new.to_string();
        }
    }
}

/// The glyphs of the findings the font's audit settings ignore ([`AUDIT`]).
fn update_ignored_findings(font: &mut Font, map: &Names, out: &mut Vec<GlyphReference>) {
    let named = |v: &Value| v.as_dict().and_then(|d| d.get("glyph")).and_then(Value::as_str).is_some_and(|g| map.contains_key(g));
    let list = font.info.user_data.get(AUDIT).and_then(Value::as_dict).and_then(|d| d.get("ignored")).and_then(Value::as_array);
    if !list.is_some_and(|a| a.items.iter().any(named)) {
        return;
    }
    let settings = Arc::make_mut(&mut font.info).user_data.0.get_mut(AUDIT);
    let Some(Value::Dict(settings)) = settings else { return };
    let Some(Value::Array(list)) = settings.get_mut("ignored") else { return };
    for item in list.items.iter_mut().filter(|v| named(v)) {
        if let Value::Dict(d) = item
            && let Some(glyph) = d.get_mut("glyph")
        {
            update_strings(glyph, map, &|| "an ignored audit finding".to_string(), out);
        }
    }
}

/// The glyph names in the filter list of `data`.
fn filter_names(data: &UserData) -> impl Iterator<Item = &str> {
    let entries = data.get(FILTERS_KEY).and_then(Value::as_array);
    let entries = entries.into_iter().flat_map(|a| &a.items).filter_map(Value::as_dict);
    let lists = entries.flat_map(|d| FILTER_LISTS.into_iter().filter_map(move |key| d.get(key))).filter_map(Value::as_array);
    lists.flat_map(|a| &a.items).filter_map(Value::as_str)
}

/// The glyphs the filters of the font, the masters and the instances are limited to or leave out. A new name that a list had
/// without a glyph stays there: the filter reaches the renamed glyph, or leaves it out, from now on.
fn update_filters(font: &mut Font, map: &Names, out: &mut Vec<GlyphReference>) {
    let free = free_names(map);
    let named = |data: &UserData| filter_names(data).any(|name| map.contains_key(name) || free.contains_key(name));
    if named(&font.info.user_data) {
        update_filter_list(&mut Arc::make_mut(&mut font.info).user_data, map, &free, "the font", out);
    }
    if font.masters.iter().any(|m| named(&m.user_data)) {
        let labels: Vec<String> = font.masters.iter().map(|m| font.master_label(m).to_string()).collect();
        for (m, label) in Arc::make_mut(&mut font.masters).iter_mut().zip(&labels) {
            update_filter_list(&mut m.user_data, map, &free, &format!("master `{label}`"), out);
        }
    }
    if font.instances.iter().any(|i| named(&i.user_data)) {
        for i in Arc::make_mut(&mut font.instances) {
            let whose = format!("instance `{}`", shown_name(&i.name));
            update_filter_list(&mut i.user_data, map, &free, &whose, out);
        }
    }
}

/// Renames the glyphs in the filter list of `data`; `out` gets each name once.
fn update_filter_list(data: &mut UserData, map: &Names, free: &Names, whose: &str, out: &mut Vec<GlyphReference>) {
    let Some(Value::Array(entries)) = data.0.get_mut(FILTERS_KEY) else { return };
    let place = format!("`{FILTERS_KEY}` of {whose}");
    let mut seen: HashSet<&str> = HashSet::new();
    for entry in &mut entries.items {
        let Value::Dict(entry) = entry else { continue };
        for key in FILTER_LISTS {
            let Some(Value::Array(list)) = entry.get_mut(key) else { continue };
            for item in &mut list.items {
                let Some(name) = item.as_str() else { continue };
                if let Some((old, new)) = map.get_key_value(name) {
                    if seen.insert(*old) {
                        out.push(reference(old, place.clone()));
                    }
                    *item = Value::String(Str::new(*new));
                } else if let Some((new, old)) = free.get_key_value(name)
                    && seen.insert(*new)
                {
                    out.push(reference(old, named_before(&place, new)));
                }
            }
        }
    }
}

/// The `glyphOrder` parameters (enabled or not) that name an old glyph.
fn order_refers(params: &Params, map: &Names) -> bool {
    params.0.iter().filter(|p| p.name == GLYPH_ORDER_PARAM).any(|p| match &p.value {
        Value::Array(a) => a.items.iter().any(|v| v.as_str().is_some_and(|s| map.contains_key(s.trim()))),
        Value::String(s) => s.as_str().lines().any(|l| map.contains_key(l.trim())),
        _ => false,
    })
}

fn update_order(params: &mut Params, map: &Names, place: &str, out: &mut Vec<GlyphReference>) {
    for p in params.0.iter_mut().filter(|p| p.name == GLYPH_ORDER_PARAM) {
        match &mut p.value {
            Value::Array(a) => {
                for v in &mut a.items {
                    if let Some((old, new)) = v.as_str().and_then(|s| map.get_key_value(s.trim())) {
                        out.push(reference(old, place.to_string()));
                        *v = Value::String(Str::new(*new));
                    }
                }
            }
            Value::String(s) => {
                let mut changed = false;
                let lines: Vec<String> = s
                    .as_str()
                    .lines()
                    .map(|l| match map.get_key_value(l.trim()) {
                        Some((old, new)) => {
                            out.push(reference(old, place.to_string()));
                            changed = true;
                            new.to_string()
                        }
                        None => l.to_string(),
                    })
                    .collect();
                if changed {
                    *s = Str::new(lines.join("\n"));
                }
            }
            _ => {}
        }
    }
}

fn update_glyph_order(font: &mut Font, map: &Names, out: &mut Vec<GlyphReference>) {
    if order_refers(&font.info.params, map) {
        update_order(&mut Arc::make_mut(&mut font.info).params, map, "the glyphOrder parameter", out);
    }
    if font.instances.iter().any(|i| order_refers(&i.params, map)) {
        for i in Arc::make_mut(&mut font.instances) {
            if order_refers(&i.params, map) {
                let place = format!("the glyphOrder parameter of instance `{}`", shown_name(&i.name));
                update_order(&mut i.params, map, &place, out);
            }
        }
    }
}

/// Custom parameters other than `glyphOrder` that mention an old name.
fn params_using(params: &Params, owner: &str, map: &Names, out: &mut Vec<GlyphReference>) {
    for p in params.0.iter().filter(|p| p.name != GLYPH_ORDER_PARAM) {
        for old in strings_mentioning(&p.value, map) {
            out.push(reference(old, format!("parameter `{}`{owner}", shown_name(&p.name))));
        }
    }
}

/// Feature code, custom parameters and display strings that still mention an old name.
fn font_text_using(font: &Font, map: &Names, out: &mut Vec<GlyphReference>) {
    let f = &font.features;
    let snippets = [("prefix", &f.prefixes), ("class", &f.classes), ("feature", &f.features)];
    for (kind, list) in snippets {
        for s in list.iter() {
            for old in mentioned(&s.code, map, false) {
                out.push(reference(old, format!("{kind} `{}`", shown_name(&s.name))));
            }
        }
    }
    params_using(&font.info.params, "", map, out);
    for m in font.masters.iter() {
        params_using(&m.params, &format!(" of master `{}`", font.master_label(m)), map, out);
    }
    for i in font.instances.iter() {
        params_using(&i.params, &format!(" of instance `{}`", shown_name(&i.name)), map, out);
    }
    for (n, text) in font.display_strings.iter().enumerate() {
        for old in mentioned(text, map, true) {
            out.push(reference(old, format!("display string {}", n + 1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Component, Features, Group, Snippet};
    use glyphcraft_plist::Array;

    fn names(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn font() -> Font {
        let mut f = Font::new("T");
        f.glyphs = GlyphTable::from_glyphs(Vec::new());
        for n in ["A", "B", "O", "V"] {
            f.add_glyph(n, Vec::new(), 500.0).unwrap();
        }
        f
    }

    #[test]
    fn tokens_follow_glyph_name_rules() {
        let map: Names = [("O", "Q"), ("A", "X")].into_iter().collect();
        assert_eq!(replace_names("=O-4", &map).as_deref(), Some("=Q-4"));
        assert_eq!(replace_names("=|O", &map).as_deref(), Some("=|Q"));
        assert_eq!(replace_names("A-cy A.sc @MMK_L_A", &map), None);
        assert_eq!(replace_names("sub A by O;", &map).as_deref(), Some("sub X by Q;"));
        assert_eq!(mentioned("ABA /A", &map, true), ["A"]);
        assert!(mentioned("A", &map, true).is_empty());
    }

    #[test]
    fn ignored_audit_findings_follow_their_glyph() {
        let mut f = font();
        let text = "{defaultProfile = A; ignored = ({check = A; glyph = A;}, {check = A;}, {check = A; glyph = B;});}";
        let settings = glyphcraft_plist::openstep::parse_value(text).unwrap();
        Arc::make_mut(&mut f.info).user_data.0.insert(AUDIT, settings);
        let r = rename_glyphs(&mut f, &names(&[("A", "A.alt")])).unwrap();
        let settings = f.info.user_data.get(AUDIT).and_then(Value::as_dict).unwrap();
        let ignored = settings.get("ignored").and_then(Value::as_array).unwrap();
        let of = |i: usize, key: &str| ignored.items[i].as_dict().and_then(|d| d.get(key)).and_then(Value::as_str);
        assert_eq!([of(0, "glyph"), of(1, "glyph"), of(2, "glyph")], [Some("A.alt"), None, Some("B")]);
        assert_eq!((of(0, "check"), settings.get("defaultProfile").and_then(Value::as_str)), (Some("A"), Some("A")), "other text is not a glyph");
        assert_eq!(r.updated.len(), 1, "{:?}", r.updated);
    }

    #[test]
    fn references_follow_and_unparsed_text_is_reported() {
        let mut f = font();
        {
            let mut b = f.glyph_mut("B").unwrap();
            b.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
            b.info.metrics_keys.left = Some("=A+10".into());
        }
        let k = Arc::make_mut(&mut f.kerning);
        k.ltr.set("m01", "A", "V", -50.0);
        k.ltr.set("m01", "V", "A", -40.0);
        k.ltr.set("m01", "@MMK_L_A", "A", -10.0);
        Arc::make_mut(&mut f.groups).push(Group { name: "caps".into(), members: vec!["A".into(), "B".into()] });
        let order = ["B", "A"].iter().map(|s| Value::String(Str::new(*s))).collect();
        Arc::make_mut(&mut f.info).params.set(GLYPH_ORDER_PARAM, Value::Array(Array { items: order, ..Default::default() }));
        f.features = Arc::new(Features {
            features: vec![Snippet { name: "liga".into(), code: "sub A by B;".into(), ..Default::default() }],
            ..Default::default()
        });

        let r = rename_glyphs(&mut f, &names(&[("A", "A.alt")])).unwrap();
        let b = f.glyph("B").unwrap();
        assert!(matches!(&b.layers[0].shapes[0], Shape::Component(c) if c.glyph == "A.alt"));
        assert_eq!(b.info.metrics_keys.left.as_deref(), Some("=A.alt+10"));
        assert_eq!(f.kerning.ltr.get("m01", "A.alt", "V"), Some(-50.0));
        assert_eq!(f.kerning.ltr.get("m01", "V", "A.alt"), Some(-40.0));
        assert_eq!(f.kerning.ltr.get("m01", "@MMK_L_A", "A.alt"), Some(-10.0), "group sides keep their names");
        assert_eq!(f.groups[0].members, ["A.alt", "B"]);
        assert_eq!(crate::glyph_order_names(&f), ["B", "A.alt"]);
        assert_eq!(r.still_used, [GlyphReference { name: "A".into(), place: "feature `liga`".into() }]);
        assert_eq!(r.updated.len(), 7, "{:?}", r.updated);
        assert!(f.glyph("A").is_none() && f.glyph("A.alt").is_some());
    }

    #[test]
    fn corners_power_guides_math_variants_and_the_cid_map_follow() {
        use crate::attach::{CapHint, cap_hint};
        use crate::corner::{CornerHint, corner_hint};
        use guide_data::Link;
        let mut f = font();
        for n in ["_corner.a", "_cap.a"] {
            f.add_glyph(n, Vec::new(), 0.0).unwrap();
        }
        let list = |names: &[&str]| Value::Array(Array { items: names.iter().map(|n| Value::String((*n).into())).collect(), ..Default::default() });
        {
            let mut g = f.glyph_mut("A").unwrap();
            g.layers[0].info.hints = vec![CornerHint::new("_corner.a", 0, 1).to_hint(), CapHint::new("_cap.a", 0, 2).to_hint()];
            g.layers[0].info.background = Some(crate::Background { hints: vec![CornerHint::new("_corner.a", 0, 0).to_hint()], ..Default::default() });
            let mut v = glyphcraft_plist::Dict::new();
            v.insert("vVariants", list(&["B", "O"]));
            g.info.user_data.0.insert(MATH_VARIANTS_KEY, Value::Dict(v));
        }
        let m = &mut Arc::make_mut(&mut f.masters)[0];
        let mut guide = crate::Guide::default();
        guide_data::set_links(&mut guide, &[Link::global("B", 0, 1), Link::global("O", 0, 1)]).unwrap();
        m.guides.push(guide);
        let mut cids = glyphcraft_plist::Dict::new();
        for (name, cid) in [("A", 1), ("B", 2), ("B.new", 9)] {
            cids.insert(name, Value::Number(glyphcraft_plist::Number::int(cid)));
        }
        m.user_data.0.insert(CID_MAP_KEY, Value::Dict(cids));

        let pairs = names(&[("_corner.a", "_corner.b"), ("_cap.a", "_corner.a"), ("B", "B.new")]);
        let r = rename_glyphs(&mut f, &pairs).unwrap();
        let a = f.glyph("A").unwrap();
        let info = &a.layers[0].info;
        assert_eq!(corner_hint(&info.hints[0]).unwrap().unwrap(), CornerHint::new("_corner.b", 0, 1));
        assert_eq!(cap_hint(&info.hints[1]).unwrap().unwrap(), CapHint::new("_corner.a", 0, 2));
        assert_eq!(corner_hint(&info.background.as_ref().unwrap().hints[0]).unwrap().unwrap().name, "_corner.b");
        let variants = a.info.user_data.get(MATH_VARIANTS_KEY).and_then(Value::as_dict).unwrap();
        assert_eq!(variants.get("vVariants"), Some(&list(&["B.new", "O"])));
        let m = &f.masters[0];
        assert_eq!(guide_data::links(&m.guides[0]), [Link::global("B.new", 0, 1), Link::global("O", 0, 1)]);
        let cids = m.user_data.get(CID_MAP_KEY).and_then(Value::as_dict).unwrap();
        let got: Vec<(&str, f64)> = cids.entries.iter().map(|(k, v)| (k.as_str(), v.as_num().unwrap().as_f64())).collect();
        assert_eq!(got, [("A", 1.0), ("B.new", 2.0)], "the entry left over for the new name goes");
        assert!(r.still_used.is_empty(), "{:?}", r.still_used);
        assert_eq!(r.updated.len(), 6, "{:?}", r.updated);
    }

    /// The lists of ufo2ft's filters follow in the font, a master and an instance; a name one had without a glyph stays, and
    /// is reported.
    #[test]
    fn the_glyphs_filters_are_limited_to_follow() {
        let list = |names: &[&str]| Value::Array(Array { items: names.iter().map(|n| Value::String(Str::new(*n))).collect(), ..Default::default() });
        let filters = |key: &str, names: &[&str]| {
            let mut entry = glyphcraft_plist::Dict::new();
            entry.insert("name", Value::String(Str::new("flattenComponents")));
            entry.insert(key, list(names));
            Value::Array(Array { items: vec![Value::Dict(entry)], ..Default::default() })
        };
        let mut f = font();
        Arc::make_mut(&mut f.info).user_data.0.insert(FILTERS_KEY, filters("include", &["A", "O"]));
        Arc::make_mut(&mut f.masters)[0].user_data.0.insert(FILTERS_KEY, filters("exclude", &["V", "A", "A"]));
        let instance = crate::Instance { name: "Bold".into(), ..Default::default() };
        f.instances = Arc::new(vec![instance]);
        Arc::make_mut(&mut f.instances)[0].user_data.0.insert(FILTERS_KEY, filters("include", &["Alpha"]));
        let r = rename_glyphs(&mut f, &names(&[("A", "Alpha")])).unwrap();
        assert_eq!(f.info.user_data.get(FILTERS_KEY), Some(&filters("include", &["Alpha", "O"])));
        assert_eq!(f.masters[0].user_data.get(FILTERS_KEY), Some(&filters("exclude", &["V", "Alpha", "Alpha"])));
        assert_eq!(f.instances[0].user_data.get(FILTERS_KEY), Some(&filters("include", &["Alpha"])));
        let place = |whose: &str| reference("A", format!("`{FILTERS_KEY}` of {whose}"));
        let label = format!("master `{}`", f.master_label(&f.masters[0]));
        assert_eq!(r.updated, [place("the font"), place(&label), place("instance `Bold`, which already named `Alpha`")]);
    }

    #[test]
    fn a_bitmap_left_over_for_the_new_name_gives_way() {
        use crate::{BitmapReference, BitmapStrike, StrikeGlyph};
        let mut f = font();
        let mut strike = BitmapStrike::new(12, 1);
        let to = |glyph: &str| BitmapReference { glyph: glyph.into(), x: 0, y: 0 };
        // The font has no glyph `X`; the bitmap file it was read from did.
        strike.glyphs = vec![
            StrikeGlyph { references: vec![to("X"), to("B")], ..StrikeGlyph::empty("A", 10) },
            StrikeGlyph::empty("X", 99),
            StrikeGlyph::empty("B", 5),
        ];
        f.bitmap_strikes = Arc::new(vec![strike]);
        assert_eq!(f.check(), Ok(()));
        rename_glyphs(&mut f, &names(&[("A", "X")])).unwrap();
        assert_eq!(f.check(), Ok(()));
        let glyphs: Vec<(&str, i32)> = f.bitmap_strikes[0].glyphs.iter().map(|g| (g.glyph.as_str(), g.advance)).collect();
        assert_eq!(glyphs, [("X", 10), ("B", 5)]);
        assert_eq!(f.bitmap_strikes[0].glyphs[0].references, [to("B")]);
    }

    #[test]
    fn swaps_work_and_clashes_change_nothing() {
        let mut f = font();
        rename_glyphs(&mut f, &names(&[("A", "B"), ("B", "A")])).unwrap();
        let order: Vec<&str> = f.glyphs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(&order[..2], ["B", "A"]);
        assert_eq!(f.glyphs.position("A"), Some(1), "the index follows");

        let before = f.clone();
        assert_eq!(rename_glyphs(&mut f, &names(&[("A", "O")])), Err(ModelError::DuplicateGlyph("O".into())));
        assert_eq!(rename_glyphs(&mut f, &names(&[("A", "x"), ("B", "x")])), Err(ModelError::DuplicateGlyph("x".into())));
        assert!(rename_glyphs(&mut f, &names(&[("nope", "x")])).is_err());
        assert!(rename_glyphs(&mut f, &names(&[("A", "x\u{0}")])).is_err());
        assert_eq!(f, before);
    }

    #[test]
    fn placing_by_sort_key_matches_one_by_one_placement() {
        let d = glyphcraft_glyphdata::GlyphData::new().unwrap();
        let mut f = font();
        for n in ["one", "C.alt", "zz"] {
            f.add_glyph(n, Vec::new(), 500.0).unwrap();
        }
        let mut others = f.clone();
        others.remove_glyph("C.alt").unwrap();
        let expected = crate::insertion_index(&others, &d, &Glyph::new("C.alt"));
        crate::place_by_sort_key(&mut f, &d, &["C.alt".to_string()]);
        assert_eq!(f.glyphs.position("C.alt"), Some(expected));
        let rest: Vec<&str> = f.glyphs.iter().map(|g| g.name.as_str()).filter(|n| *n != "C.alt").collect();
        let before: Vec<&str> = others.glyphs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(rest, before, "the other glyphs keep their order");
    }
}
