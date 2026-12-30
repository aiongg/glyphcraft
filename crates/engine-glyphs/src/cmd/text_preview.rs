//! `textPreview.layout`: Text Preview's layout of a text as a query, without a window. The text is laid out as the
//! window lays it out (`glyphcraft_textlayout::preview`): one item per character, UAX #9 order, lines broken at UAX #14
//! opportunities on the widths shaped through the full preview font, then each line asked for shaped through the same
//! font. A master shapes with the master's preview font (the one `font.features.compile` and the window share), a
//! static instance with a font compiled as the instance, so its kerning, marks and feature parameters apply. A
//! location has no compiled font: it is laid out by code point with the kerning interpolated there. With `font`, a
//! compiled font file takes the document's place: its own cmap, metrics and layout tables
//! ([`super::text_preview_fonts`]).
//!
//! [`paragraph`] lays the text out for the query and for `textPreview.render`, which draws it.
//!
//! Rows `textPreview.layout`, `textPreview.shaping`, `textPreview.unicodeBidi`, `textPreview.lineBreaking`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_color::layers::{ColorLayerKind, color_layers};
use glyphcraft_fontinfo::target;
use glyphcraft_model::{Font, PaletteEntry};
use glyphcraft_textlayout::preview::{self, Drawn, PreviewText, Source};
use glyphcraft_textlayout::shaping::{FeatureSetting, Tag};
use glyphcraft_textlayout::{
    Charmap, Direction, Embedding, LENGTH_RANGE, Layout, Measure, PreviewShaper, ShapedLine, Text, WidthCache, bidi, opentype_language, tag,
};
use serde_json::{Map, Value, json};

use super::preview_line::{Place, place};
use super::text_preview_fonts::{self, FileFont};
use super::*;
use crate::interp_cache::MAX_VIEW_GLYPHS;
use crate::params::Params;
use crate::prelude::*;
use crate::preview_shapers::{PreviewPlace, text_shaper};

/// Font sizes, in points.
pub(super) const SIZE_RANGE: std::ops::RangeInclusive<f64> = 4.0..=1_000.0;
/// The font size when none is given, as a new Text Preview has.
pub(super) const DEFAULT_SIZE: f64 = 36.0;
/// The line length, in points, when none is given: the window's before it reports its own.
const DEFAULT_SPAN_POINTS: f64 = 600.0;
/// Most glyphs and fallback characters one answer lists; the lines after the one that would pass it are left for a
/// later call from `nextLine`.
pub const MAX_LISTED: usize = 5_000;
/// Most lines one answer lists.
pub const MAX_LISTED_LINES: usize = 1_000;
/// Longest BCP 47 tag.
const MAX_LOCALE: usize = 64;
/// Most features one call switches.
const MAX_FEATURES: usize = 256;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "textPreview.layout",
        "Text Preview Layout",
        [],
        None,
        "{text?: string (at most 1,000,000 characters; needed without `lines`), lines?: [string | [glyph names]] (in place of `text`: at most 2,000 short lines of at most 1,000 characters or glyphs, 20,000 together, each laid out by itself on one line; the reply is the second form), master?: id or name | instance?: name or index | location?: {axis tag: value} | font?: path of a compiled font file (one of them; default: the first master), face?: index (with `font`: a member of a collection, default 0), size?: points (4 to 1000, default 36), lineLength?: number (default: 600 points at `size`), lineUnit?: \"units\" | \"em\" (thousandths of an em) | \"points\" (at `size`) (default \"units\"), direction?: \"default\" | \"ltr\" | \"rtl\" (default: the first letter's), orientation?: \"horizontal\" | \"vertical\", runs?: [{start, end, direction: \"ltr\" | \"rtl\"}] (character ranges with their own direction), features?: [tag, -tag to switch a default off, or tag=value], script?: OpenType script tag, language?: OpenType language tag (`ROM`) or BCP 47 tag (`ro`, `sr-Latn`) (the text takes the forms the font has for that language), color?: bool, palette?: index (with `color`), firstLine?: number (default 0), lineCount?: number (default: as many as fit)} the text laid out as Text Preview lays it out: one item per character, mixed directions in UAX #9 order, lines broken at UAX #14 opportunities on widths shaped through the preview font of the master, instance or location, each line listed shaped through that font. At a location a vertical text, and one of more than 20,000 characters, is laid out by code point with the kerning interpolated there. A font file (`textPreview.fontFiles` lists them) is laid out from its own cmap, metrics and layout tables, and nothing of the open document applies; none needs to be open. Each line lists its glyphs in text order with their origin (font units, y up; a right-to-left line ends at x = 0, a column runs down from y = 0), advance and item (character index); `source` is \"font\", or \"fallback\" for a character the font lacks, drawn in the interface font centered at `centre`. At most 5,000 glyphs and 1,000 lines are listed; `nextLine` is where the next call starts. With `color`, `colors` gives each listed glyph's color layers in the shown master → {direction, unitsPerEm, scale, lineHeight, ascender, lineLength, master, instance, file?: {path, face, family, style} (with `font`), shaped, features, message, lineTotal, firstLine, nextLine, missingAnchors: [{glyph, anchor, mark, message}] (without `font`: the anchors for want of which a mark of the text can’t stand on what is before it), lines: [{index, baseline, length, items: [start, end], end: \"mandatory\" | \"allowed\" | \"forced\" | \"end\", shaped, runs: [{start, end, level, rtl}], glyphs: [{name | char, source, item, x, y, advance, center?}]}], colors?: {glyph: [{layer, kind, entry?, color?}]}} | {unitsPerEm, shaped, message, missingAnchors, lines: [{length, rtl, glyphs: [{name | char, source, item, x, y, advance, on?: {glyph, anchor, anchorAt, mark, markAt, offset}}]}]} (with `lines`: x runs from the line's left end and the glyphs stand from left to right; `on` is there for a mark another glyph holds: that glyph's index in the line, its anchor and the mark's own with their places on their glyphs, and the way from the holder's origin to the mark's. Of the other parameters `lines` reads the place, `direction`, `features`, `script` and `language`)",
        always,
        layout
    )
    .files(const { &[FileParam::read("font")] })]
}

/// Where the text is laid out: the font holding its glyphs, the master in it, and the shaper.
pub(super) struct At {
    pub view: Arc<Font>,
    pub master: String,
    pub shaper: Option<Arc<PreviewShaper>>,
    /// Why the text is not shaped.
    pub message: Option<String>,
}

/// What a text is laid out in: a place of the open document, or a compiled font file.
pub(super) enum Shown {
    Place(Place),
    File(Arc<FileFont>),
}

/// `font` with `face`, else the document's place.
fn shown(s: &mut Session, p: &Params) -> Result<Shown> {
    let face = p.opt_int("face", 0, i64::from(u32::MAX))?.and_then(|v| u32::try_from(v).ok());
    let Some(path) = p.opt_str("font")? else {
        if face.is_some() {
            return Err(p.bad("`face` needs `font`"));
        }
        let font = Arc::clone(&s.doc()?.font);
        return Ok(Shown::Place(place(p, &font)?));
    };
    if ["master", "instance", "location"].iter().any(|key| p.get(key).is_some()) {
        return Err(p.bad("`font` is a font of its own: give it without `master`, `instance` and `location`"));
    }
    text_preview_fonts::open(s, p, Path::new(path), face.unwrap_or(0)).map(Shown::File)
}

fn direction_of(p: &Params) -> Result<Option<bool>> {
    match p.opt_str("direction")? {
        None | Some("default") => Ok(None),
        Some("ltr") => Ok(Some(false)),
        Some("rtl") => Ok(Some(true)),
        Some(other) => Err(p.bad(format!("`direction` must be 'default', 'ltr' or 'rtl', got '{}'", other.chars().take(16).collect::<String>()))),
    }
}

fn vertical_of(p: &Params) -> Result<bool> {
    match p.opt_str("orientation")? {
        None | Some("horizontal") => Ok(false),
        Some("vertical") => Ok(true),
        Some(other) => Err(p.bad(format!("`orientation` must be 'horizontal' or 'vertical', got '{}'", other.chars().take(16).collect::<String>()))),
    }
}

/// `runs` as embeddings over the `length` characters of the text.
fn runs_of(p: &Params, length: usize) -> Result<Vec<Embedding>> {
    let Some(list) = p.opt_array("runs")? else { return Ok(Vec::new()) };
    if list.len() > bidi::MAX_EMBEDDINGS {
        return Err(p.bad(format!("`runs` holds at most {} ranges", bidi::MAX_EMBEDDINGS)));
    }
    let bad = || p.bad("each of `runs` is {start, end, direction: 'ltr' | 'rtl'} with start ≤ end ≤ the text's length in characters");
    list.iter()
        .map(|run| {
            let index = |key: &str| run.get(key).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());
            let (Some(start), Some(end)) = (index("start"), index("end")) else { return Err(bad()) };
            let rtl = match run.get("direction").and_then(Value::as_str) {
                Some("ltr") => false,
                Some("rtl") => true,
                _ => return Err(bad()),
            };
            if start > end || end > length {
                return Err(bad());
            }
            Ok(Embedding { items: start..end, rtl })
        })
        .collect()
}

/// `features`: each tag switched on, off with a leading `-`, or at a value (`ss01`, `-liga`, `aalt=2`).
pub(super) fn features_of(p: &Params) -> Result<Vec<FeatureSetting>> {
    let asked = p.opt_strings("features")?.unwrap_or_default();
    if asked.len() > MAX_FEATURES {
        return Err(p.bad(format!("`features` holds at most {MAX_FEATURES} tags")));
    }
    asked.into_iter().map(|raw| feature_setting(raw).map_err(|why| p.bad(format!("`features`: {why}")))).collect()
}

/// `script` and `language` as asked for.
#[derive(Default)]
pub(super) struct Spoken {
    pub script: Option<Tag>,
    pub language: Option<Tag>,
    /// The language by its BCP 47 tag, in the place of `language`.
    pub locale: Option<String>,
}

impl Spoken {
    pub fn of(p: &Params) -> Result<Spoken> {
        let bad = |key: &str| p.bad(format!("`{key}`: a tag is one to four printable ASCII characters"));
        let script = p.opt_str("script")?.map(|text| tag(text).ok_or_else(|| bad("script"))).transpose()?;
        let Some(text) = p.opt_str("language")? else { return Ok(Spoken { script, ..Spoken::default() }) };
        if is_bcp47(text) {
            return Ok(Spoken { script, language: None, locale: Some(text.to_string()) });
        }
        let language = tag(text)
            .ok_or_else(|| p.bad("`language` is an OpenType language tag of up to four characters (`ROM`) or a BCP 47 tag (`ro`, `sr-Latn`)"))?;
        Ok(Spoken { script, language: Some(language), locale: None })
    }

    /// The language as the shaper takes it.
    pub fn shaped(&self) -> Option<String> {
        let (none, default) = (Tag::new(b"DFLT"), Tag::new(b"dflt"));
        let private = opentype_language(self.script.unwrap_or(none), self.language.unwrap_or(default));
        match (&self.locale, private) {
            (Some(locale), Some(private)) => Some(format!("{locale}-{private}")),
            (Some(locale), None) => Some(locale.clone()),
            (None, private) => private,
        }
    }
}

/// Whether `text` is written as a BCP 47 tag (`ro`, `tur`, `sr-Latn-RS`) and not as an OpenType one, which has capitals:
/// two or three lowercase letters, or two letters of any case, and then subtags of letters and digits.
fn is_bcp47(text: &str) -> bool {
    let mut parts = text.split('-');
    let Some(language) = parts.next() else { return false };
    let letters = language.bytes().all(|b| b.is_ascii_alphabetic());
    let long = text.contains('-') || language.bytes().all(|b| b.is_ascii_lowercase());
    letters
        && (language.len() == 2 || (language.len() == 3 && long))
        && text.len() <= MAX_LOCALE
        && parts.all(|part| (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// One feature as `features` spells it.
pub(super) fn feature_setting(raw: &str) -> std::result::Result<FeatureSetting, String> {
    let (name, value) = match (raw.strip_prefix('-'), raw.split_once('=')) {
        (Some(rest), _) => (rest, 0),
        (None, Some((name, value))) => {
            let value = value
                .parse::<u16>()
                .map_err(|_| format!("a value is a whole number up to 65535, got \"{}\"", raw.chars().take(16).collect::<String>()))?;
            (name, u32::from(value))
        }
        (None, None) => (raw, 1),
    };
    let tag =
        tag(name).ok_or_else(|| format!("a tag is one to four printable ASCII characters, got \"{}\"", raw.chars().take(16).collect::<String>()))?;
    Ok(FeatureSetting { tag, value, range: None })
}

/// The line length in font units.
fn line_length(p: &Params, size: f64, upm: f64) -> Result<f64> {
    let unit = p.opt_str("lineUnit")?.unwrap_or("units");
    let Some(length) = p.opt_f64("lineLength")? else { return Ok(DEFAULT_SPAN_POINTS * upm / size) };
    if !(length.is_finite() && length > 0.0) {
        return Err(p.bad("`lineLength` must be a number above 0"));
    }
    let units = match unit {
        "units" => length,
        "em" => length * upm / 1000.0,
        "points" => length * upm / size,
        other => return Err(p.bad(format!("`lineUnit` must be 'units', 'em' or 'points', got '{}'", other.chars().take(16).collect::<String>()))),
    };
    Ok(units.clamp(*LENGTH_RANGE.start(), *LENGTH_RANGE.end()))
}

/// The glyphs of `font` that encode the characters of `text`, each once.
fn encoded(p: &Params, font: &Font, text: &str) -> Result<Vec<String>> {
    let map = Charmap::new(font);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for c in text.chars() {
        if let Some(name) = map.glyph(c)
            && seen.insert(name.clone())
        {
            out.push(name.to_string());
            if out.len() > MAX_VIEW_GLYPHS {
                return Err(p.bad(format!("an instance or a location lays out at most {MAX_VIEW_GLYPHS} different glyphs")));
            }
        }
    }
    Ok(out)
}

/// Finds the glyphs a text shows with a shaper that knows every substitution (`crate::live_lines`).
pub(super) type Finder<'a> = &'a mut dyn FnMut(&PreviewShaper) -> Vec<u16>;

/// The font, master and shaper of `place`, holding the glyphs `names` (an instance's or a location's view). With
/// `finder` the shaper holds the positions of the glyphs it finds, else those of every glyph.
pub(super) fn at(s: &mut Session, p: &Params, place: &Place, names: &[String], color: bool, finder: Option<Finder<'_>>) -> Result<At> {
    let (view, master) = super::preview_line::view_at(s, p, place, names, color)?;
    let made = finder.map(|finder| crate::live_lines::shaper(s, place, finder)).transpose()?;
    let (shaper, message) = match (made, place) {
        (Some(Ok(shaper)), _) => (Some(shaper), None),
        (Some(Err(why)), Place::Location(_)) => split(Err(why)),
        (_, Place::Master(m)) => as_far_as_right(s, &PreviewPlace::Master(m.clone()))?,
        (_, Place::Instance(i)) => as_far_as_right(s, &PreviewPlace::Instance(*i))?,
        (None, Place::Location(_)) => {
            (None, Some("This text is laid out by code point at a location: no preview font is compiled there".to_string()))
        }
    };
    Ok(At { view, master, shaper, message })
}

/// The shaper at `place`; while the feature code has an error, one of what is right in it, with a sentence that says so.
pub(super) fn as_far_as_right(s: &mut Session, place: &PreviewPlace) -> Result<(Option<Arc<PreviewShaper>>, Option<String>)> {
    Ok(match text_shaper(s, place)? {
        Ok(made) => (Some(made.shaper), made.wrong.map(|why| format!("The text is shaped as far as the feature code is right: {why}"))),
        Err(why) => split(Err(why)),
    })
}

fn split(made: std::result::Result<Arc<PreviewShaper>, String>) -> (Option<Arc<PreviewShaper>>, Option<String>) {
    match made {
        Ok(shaper) => (Some(shaper), None),
        Err(why) => (None, Some(format!("The text is not shaped: {why}"))),
    }
}

/// The text laid out, the lines to list and those lines shaped.
pub(super) struct Laid {
    pub text: Text,
    pub layout: Layout,
    pub lines: std::ops::Range<usize>,
    pub shaped: HashMap<usize, Arc<ShapedLine>>,
}

/// The glyphs of `drawn` that `view` lacks and `font` has: what an interpolated view still has to hold.
pub(super) fn missing_glyphs(drawn: &[Drawn], view: &Font, font: &Font) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for d in drawn {
        if let Source::Glyph(name) = &d.source
            && seen.insert(&**name)
            && view.glyph(name).is_none()
            && font.glyph(name).is_some()
        {
            out.push(name.to_string());
        }
    }
    out
}

/// A drawn glyph or character as a reply lists it.
pub(super) fn drawn_entry(d: &Drawn, direction: Direction, upm: f64) -> Value {
    let mut entry = Map::new();
    match &d.source {
        Source::Glyph(name) => {
            entry.insert("name".into(), json!(name));
            entry.insert("source".into(), json!("font"));
        }
        Source::Fallback(c) => {
            entry.insert("char".into(), json!(c.to_string()));
            entry.insert("source".into(), json!("fallback"));
            let (x, y) = d.centre(direction, upm);
            entry.insert("centre".into(), json!([x, y]));
        }
    }
    entry.insert("item".into(), json!(d.item));
    entry.insert("x".into(), json!(d.x));
    entry.insert("y".into(), json!(d.y));
    entry.insert("advance".into(), json!(d.advance));
    Value::Object(entry)
}

pub(super) fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Ltr => "ltr",
        Direction::Rtl => "rtl",
        Direction::Vertical => "vertical",
    }
}

fn lay(p: &Params, at: &At, what: &PreviewText<'_>, extra: &[FeatureSetting], language: Option<&str>, first: usize, count: usize) -> Result<Laid> {
    let cache = WidthCache::new();
    let measure = at.shaper.as_deref().map(|shaper| Measure { shaper, cache: &cache, features: extra, language });
    let what = PreviewText { measure, ..*what };
    let (text, layout) = preview::lay_out(&at.view, &at.master, &what).map_err(|e| p.bad(e))?;
    let lines = listed_lines(&layout, first, count);
    let mut shaped = HashMap::new();
    if let Some(shaper) = at.shaper.as_deref() {
        for l in lines.clone() {
            if let Some(line) = glyphcraft_textlayout::shape_line_in(&at.view, &at.master, &text, &layout, l, shaper, extra, language) {
                shaped.insert(l, Arc::new(line));
            }
        }
    }
    Ok(Laid { text, layout, lines, shaped })
}

/// The lines from `first` to list: at most `count`, [`MAX_LISTED_LINES`] and the lines whose entries fit in
/// [`MAX_LISTED`] (always at least one line, cut at the limit).
fn listed_lines(layout: &Layout, first: usize, count: usize) -> std::ops::Range<usize> {
    let total = layout.lines.len();
    let first = first.min(total);
    let mut end = first;
    let mut items = 0usize;
    while end < total && end - first < count.min(MAX_LISTED_LINES) {
        let n = layout.lines.get(end).map_or(0, |l| l.items.len());
        if end > first && items.saturating_add(n) > MAX_LISTED {
            break;
        }
        items = items.saturating_add(n);
        end += 1;
    }
    first..end
}

/// A text laid out as the layout parameters ask, and what its listed lines draw.
pub(super) struct Paragraph {
    /// Points per em.
    pub size: f64,
    pub units_per_em: f64,
    line_width: f64,
    /// The font the text is of: the document's, or the file's.
    pub font: Arc<Font>,
    pub shown: Shown,
    pub at: At,
    pub laid: Laid,
    /// The lines listed.
    pub lines: std::ops::Range<usize>,
    pub drawn: Vec<Drawn>,
    pub palette: usize,
}

impl Paragraph {
    /// Why the text, or some of the listed lines, is not shaped.
    pub fn message(&self) -> Option<String> {
        let line_error = || self.lines.clone().find_map(|l| self.laid.shaped.get(&l).and_then(|s| s.error.clone()));
        self.at.message.clone().or_else(line_error).or_else(|| self.laid.layout.shaping_error.clone())
    }

    /// The reply's `master` and `instance`: the one shown, the other null; both null for a location and a file.
    pub fn names(&self) -> (Value, Value) {
        match &self.shown {
            Shown::Place(Place::Master(m)) => (json!(m), Value::Null),
            Shown::Place(Place::Instance(i)) => (Value::Null, json!(self.font.instances.get(*i).map(target::instance_name).unwrap_or_default())),
            Shown::Place(Place::Location(_)) | Shown::File(_) => (Value::Null, Value::Null),
        }
    }

    /// The length of line `l`, as shaped where it is.
    pub fn length(&self, l: usize) -> f64 {
        let laid = self.laid.layout.lines.get(l).map_or(0.0, |line| line.length);
        self.laid.shaped.get(&l).map_or(laid, |s| s.length)
    }
}

/// Lays out what the parameters shared by `textPreview.layout` and `textPreview.render` ask for. `color`: whether colour
/// is asked for, which `palette` needs; `layers`: whether the view holds the glyphs' colour layers.
pub(super) fn paragraph(s: &mut Session, p: &Params, color: bool, layers: bool) -> Result<Paragraph> {
    let text = p.str("text")?;
    let length = text.chars().count();
    if length > glyphcraft_textlayout::MAX_PREVIEW_ITEMS {
        return Err(p.bad(format!("`text` holds at most {} characters", glyphcraft_textlayout::MAX_PREVIEW_ITEMS)));
    }
    let size = p.opt_f64("size")?.unwrap_or(DEFAULT_SIZE);
    if !SIZE_RANGE.contains(&size) {
        return Err(p.bad("`size` must lie from 4 to 1000 points"));
    }
    let rtl = direction_of(p)?;
    let vertical = vertical_of(p)?;
    let runs = runs_of(p, length)?;
    let extra = features_of(p)?;
    let language = Spoken::of(p)?.shaped();
    if p.get("palette").is_some() && !color {
        return Err(p.bad("`palette` needs `color`"));
    }
    let palette = p.opt_int("palette", 0, i64::from(u16::MAX))?.and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
    let first = p.opt_int("firstLine", 0, i64::MAX)?.and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
    let count = p.opt_int("lineCount", 1, i64::MAX)?.and_then(|v| usize::try_from(v).ok()).unwrap_or(usize::MAX);
    let shown = shown(s, p)?;
    let font = match &shown {
        Shown::File(file) => Arc::clone(&file.font),
        Shown::Place(_) => Arc::clone(&s.doc()?.font),
    };
    let upm = f64::from(font.units_per_em.max(1));
    let line_width = line_length(p, size, upm)?;

    // An instance's or a location's view holds the glyphs of the text, then the ones shaping gives them.
    let mut names = match &shown {
        Shown::Place(Place::Instance(_) | Place::Location(_)) => encoded(p, &font, text)?,
        Shown::Place(Place::Master(_)) | Shown::File(_) => Vec::new(),
    };
    let index = match &shown {
        Shown::Place(Place::Master(_)) => Some(s.kern_index()?),
        Shown::Place(Place::Instance(_) | Place::Location(_)) | Shown::File(_) => None,
    };
    // The glyphs the shaper was made for; `None`: every glyph.
    let mut found: Option<HashSet<u16>> = None;
    let in_lines = !vertical && length <= super::text_preview_lines::MAX_LINE_ITEMS;
    let mut find = |finder: &PreviewShaper| {
        let gids = super::text_preview_lines::glyphs_of_text(&font, finder, text, rtl, &extra, language.as_deref());
        found = Some(gids.iter().copied().collect());
        gids
    };
    let mut at = match &shown {
        Shown::Place(place) => at(s, p, place, &names, layers, in_lines.then_some(&mut find as Finder<'_>))?,
        Shown::File(file) => {
            let (shaper, message) = split(file.shaper.clone());
            At { view: Arc::clone(&file.font), master: file.master.clone(), shaper, message }
        }
    };
    let what = PreviewText { text, vertical, rtl, runs: &runs, line_width, index: index.as_deref(), measure: None };
    let mut laid = lay(p, &at, &what, &extra, language.as_deref(), first, count)?;
    if let Shown::Place(place @ (Place::Instance(_) | Place::Location(_))) = &shown {
        let mut drawn = Vec::new();
        preview::drawn(&laid.text, &laid.layout, &laid.shaped, laid.lines.clone(), usize::MAX, &mut drawn);
        let more = missing_glyphs(&drawn, &at.view, &font);
        if !more.is_empty() && names.len().saturating_add(more.len()) <= MAX_VIEW_GLYPHS {
            names.extend(more);
            at = self::at(s, p, place, &names, layers, in_lines.then_some(&mut find as Finder<'_>))?;
            laid = lay(p, &at, &what, &extra, language.as_deref(), first, count)?;
        }
    }
    // Text in runs of its own directions or broken into lines can join otherwise than the finder read it.
    if let (Shown::Place(place @ (Place::Master(_) | Place::Instance(_))), Some(found), Some(shaper)) = (&shown, &found, at.shaper.clone()) {
        let mut drawn = Vec::new();
        preview::drawn(&laid.text, &laid.layout, &laid.shaped, laid.lines.clone(), usize::MAX, &mut drawn);
        let known = |d: &Drawn| match &d.source {
            Source::Glyph(name) => shaper.glyph_id(name).is_none_or(|gid| found.contains(&gid)),
            Source::Fallback(_) => true,
        };
        if !drawn.iter().all(known) {
            at = self::at(s, p, place, &names, layers, None)?;
            laid = lay(p, &at, &what, &extra, language.as_deref(), first, count)?;
        }
    }
    let mut lines = laid.lines.clone();

    let mut drawn: Vec<Drawn> = Vec::new();
    let cut = preview::drawn(&laid.text, &laid.layout, &laid.shaped, lines.clone(), MAX_LISTED, &mut drawn);
    // A cut lists the lines before the one it falls in; a first line longer than the limit is listed in part.
    if let Some(line) = cut.and_then(|i| laid.layout.placed.get(i)).map(|p| p.line) {
        lines.end = if line > lines.start { line } else { lines.start + 1 };
        drawn.retain(|d| d.line < lines.end);
    }
    Ok(Paragraph { size, units_per_em: upm, line_width, font, shown, at, laid, lines, drawn, palette })
}

fn layout(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("textPreview.layout", v)?;
    if p.get("lines").is_some() {
        return super::text_preview_lines::query(s, &p);
    }
    let color = p.bool_or("color", false)?;
    let para = paragraph(s, &p, color, color)?;
    let layout = &para.laid.layout;
    let upm = para.units_per_em;
    let ends = preview::line_ends(p.str("text")?, layout);
    let mut by_line: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
    for d in &para.drawn {
        by_line.entry(d.line).or_default().push(drawn_entry(d, layout.direction, upm));
    }
    let listed: Vec<Value> = para
        .lines
        .clone()
        .filter_map(|l| {
            let info = layout.lines.get(l)?;
            let runs: Vec<Value> = preview::runs(layout, l)
                .into_iter()
                .map(|(r, level)| json!({"start": r.start, "end": r.end, "level": level, "rtl": level % 2 == 1}))
                .collect();
            Some(json!({
                "index": l,
                "baseline": info.baseline,
                "length": para.length(l),
                "items": [info.items.start, info.items.end],
                "end": ends.get(l).map_or("end", |e| e.name()),
                "shaped": para.laid.shaped.contains_key(&l),
                "runs": runs,
                "glyphs": by_line.remove(&l).unwrap_or_default(),
            }))
        })
        .collect();
    let next = (para.lines.end < layout.lines.len()).then_some(para.lines.end);
    let (master, instance) = para.names();
    let mut out = json!({
        "direction": direction_name(layout.direction),
        "unitsPerEm": upm,
        "scale": para.size / upm,
        "lineHeight": layout.line_height,
        "ascender": layout.ascender,
        "lineLength": para.line_width,
        "master": master,
        "instance": instance,
        "shaped": para.at.shaper.is_some(),
        "features": p.opt_strings("features")?.unwrap_or_default(),
        "message": para.message(),
        "lineTotal": layout.lines.len(),
        "firstLine": para.lines.start,
        "nextLine": next,
        "lines": listed,
    });
    if let (Shown::File(file), Some(map)) = (&para.shown, out.as_object_mut()) {
        map.insert("file".into(), file.json());
    } else {
        let mut by_line: BTreeMap<usize, Vec<(usize, &str, bool)>> = BTreeMap::new();
        for d in &para.drawn {
            if let Source::Glyph(name) = &d.source {
                by_line.entry(d.line).or_default().push((d.item, name, false));
            }
        }
        let data = s.glyph_data()?;
        // Marks may stand by code written by hand, whatever anchors there are; `lines` tells which do.
        let by_hand = |f: &glyphcraft_model::Snippet| !f.disabled && matches!(f.name.as_str(), "mark" | "mkmk" | "abvm" | "blwm");
        let by_hand = para.font.features.features.iter().any(by_hand);
        let lines = by_line.into_values().filter(|_| !by_hand);
        let missing = super::missing_anchors::missing_anchors(&para.at.view, &data, &para.at.master, lines);
        if let Some(map) = out.as_object_mut() {
            map.insert("missingAnchors".into(), missing);
        }
    }
    if color {
        let font = &para.font;
        let home = match &para.shown {
            Shown::Place(Place::Master(m)) => m.clone(),
            Shown::File(file) => file.master.clone(),
            Shown::Place(_) => font.masters.first().map(|m| m.id.clone()).unwrap_or_default(),
        };
        let colors = colors_of(&p, &para.at, font, &home, para.palette, &para.drawn)?;
        if let Some(map) = out.as_object_mut() {
            map.insert("colors".into(), colors);
        }
    }
    Ok(out)
}

/// The colour layers of each glyph of `drawn` in the shown master, with the colours of `palette` (read from the
/// document's `home` master).
fn colors_of(p: &Params, at: &At, font: &Font, home: &str, palette: usize, drawn: &[Drawn]) -> Result<Value> {
    let rows = glyphcraft_color::palette::read(font, Some(home)).map_err(|e| p.bad(e.to_string()))?;
    if palette > 0 && rows.palette(palette).is_none() {
        return Err(p.bad(format!("the font has no palette {palette}")));
    }
    let mut out = Map::new();
    for d in drawn {
        let Source::Glyph(name) = &d.source else { continue };
        if out.contains_key(&**name) {
            continue;
        }
        let Some(glyph) = at.view.glyph(name) else { continue };
        let layers: Vec<Value> = color_layers(glyph, &at.master)
            .into_iter()
            .map(|(layer, kind)| {
                let mut entry = Map::new();
                entry.insert("layer".into(), json!(layer.id));
                let kind_name = match kind {
                    ColorLayerKind::Palette(PaletteEntry::Index(i)) => {
                        entry.insert("entry".into(), json!(i));
                        let colour = rows.get(palette, usize::from(i));
                        entry.insert("color".into(), colour.map_or(Value::Null, |c| json!(c.hex())));
                        "palette"
                    }
                    ColorLayerKind::Palette(PaletteEntry::Foreground) => {
                        entry.insert("entry".into(), json!("*"));
                        entry.insert("color".into(), json!("text"));
                        "palette"
                    }
                    ColorLayerKind::FullColor => "fullColor",
                    ColorLayerKind::IColor(_) => "icolor",
                    ColorLayerKind::Svg => "svg",
                };
                entry.insert("kind".into(), json!(kind_name));
                Value::Object(entry)
            })
            .collect();
        out.insert(name.to_string(), Value::Array(layers));
    }
    Ok(Value::Object(out))
}
