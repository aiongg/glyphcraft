//! `CFF ` and `CFF2` tables compared value by value, beside the outlines
//! ([`crate::compare`], [`crate::variable`]).
//!
//! | Part | Compared as |
//! |---|---|
//! | Top DICT, Font DICTs, Private DICTs | every entry by name, strings as text, lists as absolute values, the format's default where an entry is left out. In `CFF2` each number with its deltas by region |
//! | left out of the DICTs | offsets and sizes, `vsindex` (how blends are stored), `defaultWidthX` and `nominalWidthX` (each glyph's width is compared instead) |
//! | Name INDEX, encoding | the font's name; the glyph of each code |
//! | FDSelect, charset | per glyph: its Font DICT, and its CID in a CID-keyed font (`post` reports names) |
//! | widths | per glyph: whether the charstring's width is the advance in `hmtx`, which is compared on its own |
//! | hints | per glyph: the stems' edges, the hint masks and counter masks as the stems they select (`h1`, `v2`), and where in the outline each hint mask takes over |
//!
//! Font DICTs are matched by index. Charstrings run under one work limit per font; a glyph past
//! it, or one that cannot be read, is a difference.

use std::collections::BTreeMap;
use std::rc::Rc;

use glyphcraft_cff::raw::{DictEntry, blob, parse_dict, read_dict_number, read_fd_select, read_index, read_u16};
use glyphcraft_cff::{STANDARD_STRING_COUNT, standard_string};
use glyphcraft_decompile::charstrings::{MAX_CHARSTRING_WORK, Stopped, evaluate};
use skrifa::raw::ps::cff::{CffFontRef, Subfont};
use skrifa::raw::ps::cs::CommandSink;
use skrifa::raw::tables::variations::ItemVariationStore;
use skrifa::raw::types::{F2Dot14, Fixed, GlyphId, Tag};
use skrifa::raw::{FontData, FontRead, FontRef};

use crate::Difference;
use crate::values::{Common, Found, Value, Varied, axis_tags, number, region_names};

/// Most stems, and most masks of each kind, read from one charstring.
const MAX_STEMS: usize = 512;
const MAX_MASKS: usize = 4_096;

/// What a DICT entry holds.
#[derive(Clone, Copy)]
enum Holds {
    Number,
    Numbers,
    /// Numbers stored as the difference from the one before.
    Steps,
    String,
    /// Registry, ordering, supplement.
    Collection,
}

/// Operator (1200 and up are escaped), name, contents, default.
type Entry = (u16, &'static str, Holds, Option<&'static [f64]>);

const TOP: &[Entry] = &[
    (0, "version", Holds::String, None),
    (1, "Notice", Holds::String, None),
    (1200, "Copyright", Holds::String, None),
    (2, "FullName", Holds::String, None),
    (3, "FamilyName", Holds::String, None),
    (4, "Weight", Holds::String, None),
    (1201, "isFixedPitch", Holds::Number, Some(&[0.0])),
    (1202, "ItalicAngle", Holds::Number, Some(&[0.0])),
    (1203, "UnderlinePosition", Holds::Number, Some(&[-100.0])),
    (1204, "UnderlineThickness", Holds::Number, Some(&[50.0])),
    (1205, "PaintType", Holds::Number, Some(&[0.0])),
    (1206, "CharstringType", Holds::Number, Some(&[2.0])),
    (13, "UniqueID", Holds::Number, None),
    (5, "FontBBox", Holds::Numbers, Some(&[0.0, 0.0, 0.0, 0.0])),
    (1208, "StrokeWidth", Holds::Number, Some(&[0.0])),
    (14, "XUID", Holds::Numbers, None),
    (1220, "SyntheticBase", Holds::Number, None),
    (1221, "PostScript", Holds::String, None),
    (1222, "BaseFontName", Holds::String, None),
    (1223, "BaseFontBlend", Holds::Steps, None),
];
const TOP_CID: &[Entry] = &[
    (1230, "ROS", Holds::Collection, None),
    (1231, "CIDFontVersion", Holds::Number, Some(&[0.0])),
    (1232, "CIDFontRevision", Holds::Number, Some(&[0.0])),
    (1233, "CIDFontType", Holds::Number, Some(&[0.0])),
    (1234, "CIDCount", Holds::Number, Some(&[8720.0])),
    (1235, "UIDBase", Holds::Number, None),
];
const MATRIX: &[f64] = &[0.001, 0.0, 0.0, 0.001, 0.0, 0.0];
/// The default is 193, though readers take 513.
const TOP_CFF2: &[Entry] = &[(1207, "FontMatrix", Holds::Numbers, Some(MATRIX)), (25, "maxstack", Holds::Number, Some(&[193.0]))];
const FONT: &[Entry] = &[(1238, "FontName", Holds::String, None), (1207, "FontMatrix", Holds::Numbers, None)];
const PRIVATE: &[Entry] = &[
    (6, "BlueValues", Holds::Steps, Some(&[])),
    (7, "OtherBlues", Holds::Steps, Some(&[])),
    (8, "FamilyBlues", Holds::Steps, Some(&[])),
    (9, "FamilyOtherBlues", Holds::Steps, Some(&[])),
    (1209, "BlueScale", Holds::Number, Some(&[0.039625])),
    (1210, "BlueShift", Holds::Number, Some(&[7.0])),
    (1211, "BlueFuzz", Holds::Number, Some(&[1.0])),
    (10, "StdHW", Holds::Number, None),
    (11, "StdVW", Holds::Number, None),
    (1212, "StemSnapH", Holds::Steps, Some(&[])),
    (1213, "StemSnapV", Holds::Steps, Some(&[])),
    (1214, "ForceBold", Holds::Number, Some(&[0.0])),
    (1217, "LanguageGroup", Holds::Number, Some(&[0.0])),
    (1218, "ExpansionFactor", Holds::Number, Some(&[0.06])),
    (1219, "initialRandomSeed", Holds::Number, Some(&[0.0])),
];
const OP_CHARSTRINGS: u16 = 17;
const OP_PRIVATE: u16 = 18;
const OP_VSINDEX: u16 = 22;
const OP_BLEND: u8 = 23;
const OP_VSTORE: u16 = 24;
const OP_ROS: u16 = 1230;
const OP_FD_ARRAY: u16 = 1236;
const OP_FD_SELECT: u16 = 1237;
/// Offsets and what only says how the table is stored: charset, Encoding, CharStrings, Private,
/// Subrs, defaultWidthX, nominalWidthX, vsindex, vstore, FDArray, FDSelect.
const STORAGE: &[u16] = &[15, 16, OP_CHARSTRINGS, OP_PRIVATE, 19, 20, 21, OP_VSINDEX, OP_VSTORE, OP_FD_ARRAY, OP_FD_SELECT];

/// The values of a table's DICTs, by key, and each glyph's Font DICT.
struct Dicts {
    values: BTreeMap<String, Value>,
    /// Empty for a name-keyed font.
    fonts: Vec<u16>,
}

/// The region lists of a `CFF2` table's variation store, read as they are asked for.
struct Regions<'a> {
    store: Option<ItemVariationStore<'a>>,
    names: Vec<Rc<str>>,
}

impl Regions<'_> {
    /// The regions that list `index` names.
    fn list(&self, index: i64) -> Result<Vec<Rc<str>>, String> {
        let Some(store) = &self.store else { return Ok(Vec::new()) };
        let index = usize::try_from(index).map_err(|_| format!("a vsindex of {index}"))?;
        // A store may have no region lists at all when nothing varies.
        if index >= usize::from(store.item_variation_data_count()) {
            return Ok(Vec::new());
        }
        let Some(data) = store.item_variation_data().get(index) else { return Ok(Vec::new()) };
        let data = data.map_err(|e| format!("the variation store: {e}"))?;
        data.region_indexes()
            .iter()
            .map(|r| self.names.get(usize::from(r.get())).cloned().ok_or_else(|| "a variation region that does not exist".to_string()))
            .collect()
    }
}

fn last_int(entries: &[DictEntry], op: u16) -> Option<i64> {
    let e = entries.iter().rev().find(|e| e.op == op)?;
    e.int(e.ints.len().checked_sub(1)?)
}

fn offset(entries: &[DictEntry], op: u16) -> Result<Option<usize>, String> {
    match last_int(entries, op) {
        Some(v) => usize::try_from(v).map(Some).map_err(|_| format!("an offset of {v}")),
        None if entries.iter().any(|e| e.op == op) => Err("an offset that is not a whole number".into()),
        None => Ok(None),
    }
}

/// The operands of `e`, blends resolved over `regions`.
fn operands(e: &DictEntry, cff2: bool, regions: &[Rc<str>]) -> Result<Vec<Varied>, String> {
    let mut stack: Vec<Varied> = Vec::new();
    let mut i = 0;
    while let Some(&b0) = e.raw.get(i) {
        if cff2 && b0 == OP_BLEND {
            let short = || "a blend without its operands".to_string();
            let count = stack.pop().ok_or_else(short)?.value;
            if !(count >= 0.0 && count.fract() == 0.0 && count <= stack.len() as f64) {
                return Err(short());
            }
            let count = count as usize;
            let need = regions.len().checked_add(1).and_then(|k| k.checked_mul(count)).ok_or_else(short)?;
            let from = stack.len().checked_sub(need).ok_or_else(short)?;
            let deltas = stack.split_off(from + count);
            if !regions.is_empty() {
                for (value, own) in stack.iter_mut().skip(from).zip(deltas.chunks(regions.len())) {
                    for (region, delta) in regions.iter().zip(own) {
                        value.vary(region, delta.value);
                    }
                }
            }
            i += 1;
            continue;
        }
        let (value, next) = read_dict_number(&e.raw, i).map_err(|e| e.to_string())?;
        stack.push(Varied::fixed(value));
        i = next;
    }
    Ok(stack)
}

fn string(sid: Option<&Varied>, strings: &[&[u8]]) -> Result<String, String> {
    let sid = sid.map(|v| v.value).filter(|v| v.fract() == 0.0 && (0.0..=65_535.0).contains(v)).ok_or("a string entry without a string id")? as u16;
    if let Some(s) = standard_string(sid) {
        return Ok(s.to_string());
    }
    let own = usize::from(sid)
        .checked_sub(STANDARD_STRING_COUNT)
        .and_then(|i| strings.get(i))
        .ok_or_else(|| format!("string id {sid}, which the font lacks"))?;
    Ok(own.iter().map(|b| char::from(*b)).collect())
}

/// What a DICT is read with.
struct Reading<'a, 'b> {
    cff2: bool,
    strings: &'b [&'a [u8]],
    regions: &'b Regions<'a>,
}

impl Reading<'_, '_> {
    /// Adds the entries `known` describes, and any entry of an unknown operator, to `out`, keys
    /// starting with `prefix`.
    fn dict(&self, prefix: &str, entries: &[DictEntry], known: &[&[Entry]], out: &mut BTreeMap<String, Value>) -> Result<(), String> {
        let regions = if self.cff2 { self.regions.list(last_int(entries, OP_VSINDEX).unwrap_or(0))? } else { Vec::new() };
        for (op, name, holds, default) in known.iter().flat_map(|k| k.iter()) {
            let key = format!("{prefix} {name}");
            // Where an operator comes twice, the last one counts.
            let Some(e) = entries.iter().rev().find(|e| e.op == *op) else {
                if let Some(d) = default {
                    out.insert(key, Value::Numbers(d.iter().copied().map(Varied::fixed).collect()));
                }
                continue;
            };
            let mut numbers = operands(e, self.cff2, &regions).map_err(|m| format!("{key}: {m}"))?;
            let bad = |m: String| format!("{key}: {m}");
            let value = match holds {
                Holds::Number | Holds::Numbers => Value::Numbers(numbers),
                Holds::Steps => {
                    let mut at = Varied::default();
                    for n in &mut numbers {
                        at.add(n);
                        n.clone_from(&at);
                    }
                    Value::Numbers(numbers)
                }
                Holds::String => Value::Text(string(numbers.first(), self.strings).map_err(bad)?),
                Holds::Collection => {
                    let registry = string(numbers.first(), self.strings).map_err(bad)?;
                    let ordering = string(numbers.get(1), self.strings).map_err(bad)?;
                    Value::Text(format!("{registry} {ordering} {}", numbers.get(2).map(|v| number(v.value)).unwrap_or_default()))
                }
            };
            out.insert(key, value);
        }
        for e in entries {
            if !STORAGE.contains(&e.op) && !known.iter().any(|k| k.iter().any(|(op, ..)| *op == e.op)) {
                out.insert(format!("{prefix} operator {}", e.op), Value::Numbers(operands(e, self.cff2, &regions)?));
            }
        }
        Ok(())
    }

    fn private(&self, data: &[u8], prefix: &str, entries: &[DictEntry], out: &mut BTreeMap<String, Value>) -> Result<(), String> {
        let place = entries.iter().rev().find(|e| e.op == OP_PRIVATE).and_then(|e| Some((e.int(0)?, e.int(1)?)));
        let place = place.and_then(|(size, at)| Some((usize::try_from(size).ok()?, usize::try_from(at).ok()?)));
        let (size, at) = place.ok_or_else(|| format!("{prefix}: no Private DICT"))?;
        let private = parse_dict(blob(data, at, size).map_err(|e| e.to_string())?, self.cff2).map_err(|e| e.to_string())?;
        self.dict(prefix, &private, &[PRIVATE], out)
    }
}

/// Reads the DICTs of a table, keys starting with `tag` (`CFF` or `CFF2`).
fn read_dicts(font: &FontRef, data: &[u8], cff2: bool, tag: &str) -> Result<Dicts, String> {
    let text = |e: glyphcraft_cff::subr::SubrError| e.to_string();
    let header = usize::from(*data.get(2).ok_or("the header is cut short")?);
    let mut values = BTreeMap::new();
    let (top, strings) = if cff2 {
        let len = usize::from(read_u16(data, 3).ok_or("the header is cut short")?);
        (blob(data, header, len).map_err(text)?, Vec::new())
    } else {
        let names = read_index(data, header, false).map_err(text)?;
        let tops = read_index(data, names.end, false).map_err(text)?;
        let strings = read_index(data, tops.end, false).map_err(text)?;
        let ([name], [top]) = (names.items.as_slice(), tops.items.as_slice()) else {
            return Err(format!("{} names and {} fonts, not one of each", names.items.len(), tops.items.len()));
        };
        values.insert(format!("{tag} font name"), Value::Text(name.iter().map(|b| char::from(*b)).collect()));
        (*top, strings.items)
    };
    let top = parse_dict(top, cff2).map_err(text)?;
    let store = match offset(&top, OP_VSTORE)? {
        // The store follows its length, two bytes.
        Some(at) if cff2 => {
            let bytes = data.get(at.saturating_add(2)..).ok_or("the variation store lies outside the table")?;
            Some(ItemVariationStore::read(FontData::new(bytes)).map_err(|e| format!("the variation store: {e}"))?)
        }
        _ => None,
    };
    let names = store.as_ref().map(|s| region_names(s, &axis_tags(font))).transpose()?.unwrap_or_default();
    let regions = Regions { store, names };
    let reading = Reading { cff2, strings: &strings, regions: &regions };

    let cid = top.iter().any(|e| e.op == OP_ROS);
    let matrix: &[Entry] = &[(1207, "FontMatrix", Holds::Numbers, if cid { None } else { Some(MATRIX) })];
    let known = if cff2 {
        vec![TOP_CFF2]
    } else if cid {
        vec![TOP, matrix, TOP_CID]
    } else {
        vec![TOP, matrix]
    };
    reading.dict(&format!("{tag} Top"), &top, &known, &mut values)?;

    let mut fonts = Vec::new();
    match offset(&top, OP_FD_ARRAY)? {
        Some(at) => {
            let dicts = read_index(data, at, cff2).map_err(text)?.items;
            if dicts.is_empty() || dicts.len() > glyphcraft_cff::cid::MAX_FONT_DICTS {
                return Err(format!("{} Font DICTs", dicts.len()));
            }
            for (i, dict) in dicts.iter().enumerate() {
                let entries = parse_dict(dict, cff2).map_err(text)?;
                let prefix = format!("{tag} font {i}");
                reading.dict(&prefix, &entries, &[FONT], &mut values)?;
                reading.private(data, &format!("{prefix} Private"), &entries, &mut values)?;
            }
            let at = offset(&top, OP_CHARSTRINGS)?.ok_or("no CharStrings")?;
            let glyphs = read_index(data, at, cff2).map_err(text)?.items.len();
            fonts = match offset(&top, OP_FD_SELECT)? {
                Some(at) => read_fd_select(data, at, glyphs, cff2).map_err(text)?.map,
                None => vec![0; glyphs],
            };
        }
        None if cff2 => return Err("no FDArray".into()),
        None => reading.private(data, &format!("{tag} Private"), &top, &mut values)?,
    }
    Ok(Dicts { values, fonts })
}

/// The bytes of a font's `CFF ` or `CFF2` table.
pub(crate) fn table<'a>(font: &FontRef<'a>, cff2: bool) -> Option<&'a [u8]> {
    font.table_data(Tag::new(if cff2 { b"CFF2" } else { b"CFF " })).map(|d| d.as_bytes())
}

/// The differences between the DICTs of two fonts that both have the table, and between what the
/// table says of each glyph beside its charstring.
pub(crate) fn compare_dicts(a: &FontRef, b: &FontRef, common: &Common, cff2: bool) -> Vec<Difference> {
    let tag = if cff2 { "CFF2" } else { "CFF" };
    let mut out = Found::default();
    let (Some(raw_a), Some(raw_b)) = (table(a, cff2), table(b, cff2)) else { return out.0 };
    match (read_dicts(a, raw_a, cff2, tag), read_dicts(b, raw_b, cff2, tag)) {
        (Ok(x), Ok(y)) => {
            out.maps(&x.values, &y.values);
            for (name, ga, gb) in common {
                let of = |d: &Dicts, g: GlyphId| d.fonts.get(g.to_u32() as usize).map(|f| Value::Text(format!("font {f}")));
                out.values(|| format!("{tag} {name} FDSelect"), of(&x, *ga).as_ref(), of(&y, *gb).as_ref());
            }
        }
        (Err(_), Err(_)) if raw_a == raw_b => {}
        (x, y) => {
            let state = |e: Option<String>| e.map(|e| format!("unreadable: {e}")).unwrap_or_else(|| "readable".into());
            out.push(format!("{tag} DICTs"), state(x.err()), state(y.err()));
        }
    }
    if cff2 {
        return out.0;
    }
    // A table that cannot be opened has no outlines either, which is a difference already.
    let (Ok(x), Ok(y)) = (CffFontRef::new_cff(raw_a, 0, None), CffFontRef::new_cff(raw_b, 0, None)) else { return out.0 };
    let (cx, cy) = (x.charset().filter(|_| x.is_cid()), y.charset().filter(|_| y.is_cid()));
    if cx.is_some() || cy.is_some() {
        for (name, ga, gb) in common {
            let p = cx.as_ref().and_then(|c| c.string_id(*ga)).map(|s| Value::Text(s.to_u16().to_string()));
            let q = cy.as_ref().and_then(|c| c.string_id(*gb)).map(|s| Value::Text(s.to_u16().to_string()));
            out.values(|| format!("{tag} {name} CID"), p.as_ref(), q.as_ref());
        }
    } else {
        let (ex, ey) = (x.encoding(), y.encoding());
        // read-fonts takes the charset to go on to the end of the table, so a code of no glyph can
        // map to a glyph past the last one, by the bytes that follow the charset.
        let name = |g: Option<GlyphId>, ours: bool| {
            let count = if ours { x.num_glyphs() } else { y.num_glyphs() };
            let g = g.filter(|g| (1..count).contains(&g.to_u32()))?;
            let found = common.iter().find(|(_, x, y)| g == if ours { *x } else { *y });
            Some(Value::Text(found.map(|(n, ..)| n.clone()).unwrap_or_else(|| "a glyph only this font has".into())))
        };
        for code in 0..=u8::MAX {
            let p = name(ex.as_ref().and_then(|e| e.map(code)), true);
            let q = name(ey.as_ref().and_then(|e| e.map(code)), false);
            out.values(|| format!("{tag} Encoding code {code}"), p.as_ref(), q.as_ref());
        }
    }
    out.0
}

/// Where a hint mask takes over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Before the contour with this number, from 1.
    Contour(usize),
    /// At this point of a contour.
    Point(f64, f64),
    End,
}

#[derive(Clone, Debug)]
struct Mask {
    /// The stems it selects, such as `h1 v2`.
    stems: String,
    place: Place,
}

impl Mask {
    fn text(&self, place: bool) -> String {
        let stems = if self.stems.is_empty() { "no stems" } else { &self.stems };
        match self.place {
            _ if !place => stems.to_string(),
            Place::Contour(n) => format!("{stems} before contour {n}"),
            Place::Point(x, y) => format!("{stems} at {} {}", number(x), number(y)),
            Place::End => format!("{stems} at the end"),
        }
    }
}

/// What a glyph's charstring says beside its outline.
#[derive(Debug, Default)]
pub(crate) struct Hints {
    /// Edges of the stems, in the charstring's order; a ghost's second edge lies the wrong way.
    h: Vec<(f64, f64)>,
    v: Vec<(f64, f64)>,
    masks: Vec<Mask>,
    counters: Vec<Mask>,
    /// The width, `None` in `CFF2`.
    width: Option<f64>,
}

#[derive(Default)]
struct HintSink {
    hints: Hints,
    /// Every stem declared so far: horizontal or not, and its number in its direction.
    order: Vec<(bool, usize)>,
    contours: usize,
    at: (f64, f64),
    /// The first mask still waiting for the command that says where it stands.
    waiting: usize,
    too_many: bool,
}

impl HintSink {
    fn stem(&mut self, horizontal: bool, a: Fixed, b: Fixed) {
        if self.order.len() >= MAX_STEMS {
            self.too_many = true;
            return;
        }
        let list = if horizontal { &mut self.hints.h } else { &mut self.hints.v };
        list.push((a.to_f64(), b.to_f64()));
        self.order.push((horizontal, list.len()));
    }

    fn selected(&self, mask: &[u8]) -> String {
        let on = |i: usize| mask.get(i / 8).is_some_and(|b| b & (0x80 >> (i % 8)) != 0);
        let stems = self.order.iter().enumerate().filter(|(i, _)| on(*i)).map(|(_, (h, n))| format!("{}{n}", if *h { "h" } else { "v" }));
        stems.collect::<Vec<_>>().join(" ")
    }

    fn settle(&mut self, place: Place) {
        for m in self.hints.masks.iter_mut().skip(self.waiting) {
            m.place = place;
        }
        self.waiting = self.hints.masks.len();
    }

    fn draw(&mut self, x: Fixed, y: Fixed) {
        self.settle(Place::Point(self.at.0, self.at.1));
        self.at = (x.to_f64(), y.to_f64());
    }
}

impl CommandSink for HintSink {
    fn move_to(&mut self, x: Fixed, y: Fixed) {
        self.contours += 1;
        self.settle(Place::Contour(self.contours));
        self.at = (x.to_f64(), y.to_f64());
    }

    fn line_to(&mut self, x: Fixed, y: Fixed) {
        self.draw(x, y);
    }

    fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, x: Fixed, y: Fixed) {
        self.draw(x, y);
    }

    fn close(&mut self) {}

    fn hstem(&mut self, y: Fixed, dy: Fixed) {
        self.stem(true, y, dy);
    }

    fn vstem(&mut self, x: Fixed, dx: Fixed) {
        self.stem(false, x, dx);
    }

    fn hint_mask(&mut self, mask: &[u8]) {
        if self.hints.masks.len() >= MAX_MASKS {
            self.too_many = true;
            return;
        }
        let stems = self.selected(mask);
        self.hints.masks.push(Mask { stems, place: Place::End });
    }

    fn counter_mask(&mut self, mask: &[u8]) {
        if self.hints.counters.len() >= MAX_MASKS {
            self.too_many = true;
            return;
        }
        let stems = self.selected(mask);
        self.hints.counters.push(Mask { stems, place: Place::End });
    }
}

/// Reads the hints of a font's glyphs, under one work limit.
pub(crate) struct Hinter<'a> {
    cff: CffFontRef<'a>,
    subfonts: BTreeMap<u16, Subfont>,
    coords: Vec<F2Dot14>,
    left: usize,
}

impl<'a> Hinter<'a> {
    /// `None` for a font without the table, or with one that cannot be opened.
    pub fn new(font: &FontRef<'a>, cff2: bool) -> Option<Self> {
        let data = table(font, cff2)?;
        let cff = if cff2 { CffFontRef::new_cff2(data, None) } else { CffFontRef::new_cff(data, 0, None) }.ok()?;
        Some(Hinter { cff, subfonts: BTreeMap::new(), coords: Vec::new(), left: MAX_CHARSTRING_WORK })
    }

    /// Reads the glyphs that follow at `coords`.
    pub fn at(&mut self, coords: &[F2Dot14]) {
        self.coords = coords.to_vec();
        self.subfonts.clear();
    }

    pub fn hints(&mut self, gid: GlyphId) -> Result<Hints, String> {
        let fd = self.cff.subfont_index(gid).ok_or("no Font DICT")?;
        let subfont = match self.subfonts.get(&fd) {
            Some(s) => *s,
            None => {
                let s = self.cff.subfont(fd, &self.coords).map_err(|e| format!("its Font DICT cannot be read: {e}"))?;
                self.subfonts.insert(fd, s);
                s
            }
        };
        let mut sink = HintSink::default();
        let width = evaluate(&self.cff, &subfont, gid, &self.coords, &mut sink, &mut self.left).map_err(|e| match e {
            Stopped::Budget => format!("not compared: the font's charstrings run more than {MAX_CHARSTRING_WORK} bytes"),
            Stopped::Unreadable(e) => format!("unreadable: {e}"),
        })?;
        if sink.too_many {
            return Err(format!("not compared: more than {MAX_STEMS} stems or {MAX_MASKS} masks"));
        }
        let width = (self.cff.version() == 1).then(|| width.map_or(0.0, |w| w.to_f64()));
        Ok(Hints { width, ..sink.hints })
    }
}

/// How two glyphs' hints are compared.
pub(crate) struct HintRules {
    /// How far apart two equal edges may lie.
    pub tolerance: f64,
    /// Compare where the hint masks stand: only where the outlines have the same points.
    pub places: bool,
}

/// The differences between the hints of one glyph; `key` makes a key of what differs.
pub(crate) fn compare_hints(a: Result<Hints, String>, b: Result<Hints, String>, rules: &HintRules, key: impl Fn(&str) -> String, out: &mut Found) {
    let (a, b) = match (a, b) {
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => {
            let state = |e: Option<String>| e.unwrap_or_else(|| "readable".into());
            out.push(key("hints"), state(a.err()), state(b.err()));
            return;
        }
    };
    let near = |x: f64, y: f64| (x - y).abs() <= rules.tolerance;
    for (what, x, y) in [("hstems", &a.h, &b.h), ("vstems", &a.v, &b.v)] {
        if x.len() != y.len() || !x.iter().zip(y).all(|(p, q)| near(p.0, q.0) && near(p.1, q.1)) {
            let show = |l: &[(f64, f64)]| {
                let stems: Vec<String> = l.iter().map(|(p, q)| format!("{}..{}", number(*p), number(*q))).collect();
                if stems.is_empty() { "none".to_string() } else { stems.join(" ") }
            };
            out.push(key(what), show(x), show(y));
        }
    }
    for (what, x, y, places) in [("hintmask", &a.masks, &b.masks, rules.places), ("countermask", &a.counters, &b.counters, false)] {
        if x.len() != y.len() {
            let show = |n: usize| match n {
                0 => "none".to_string(),
                1 => "1 mask".to_string(),
                _ => format!("{n} masks"),
            };
            out.push(key(&format!("{what}s")), show(x.len()), show(y.len()));
            continue;
        }
        for (i, (p, q)) in x.iter().zip(y).enumerate() {
            let placed = match (p.place, q.place) {
                _ if !places => true,
                (Place::Point(x0, y0), Place::Point(x1, y1)) => near(x0, x1) && near(y0, y1),
                (p, q) => p == q,
            };
            if p.stems != q.stems || !placed {
                out.push(key(&format!("{what} {}", i + 1)), p.text(places), q.text(places));
            }
        }
    }
}

/// Whether each charstring's width is its font's advance for the glyph, as a difference when only
/// one font's is; two advances that differ are a difference of `hmtx`.
pub(crate) fn compare_widths(name: &str, a: (Option<f64>, Option<u16>), b: (Option<f64>, Option<u16>), out: &mut Found) {
    let agrees = |(width, advance): (Option<f64>, Option<u16>)| width.is_none() || advance.is_none() || width == advance.map(f64::from);
    if agrees(a) != agrees(b) {
        let show = |(width, advance): (Option<f64>, Option<u16>)| {
            let n = |v: Option<f64>| v.map(number).unwrap_or_else(|| "absent".into());
            format!("{} in the charstring, {} in hmtx", n(width), n(advance.map(f64::from)))
        };
        out.push(format!("CFF {name} width"), show(a), show(b));
    }
}

impl Hints {
    pub fn width(&self) -> Option<f64> {
        self.width
    }
}
