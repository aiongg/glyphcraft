//! `tables.view`: what a table of a finished font holds, as a person reads it (17.2.3, 22.2.7): rows with plain names, and
//! glyphs where the table is about glyphs. With a second file every item has a cell for each of the two, matched by a key,
//! and says whether they differ. The glyphs of the items returned come with their outlines, at the default location.
//!
//! The file is untrusted: items, rules and the steps of work are capped, and a table that cannot be read gives `error`.

use glyphcraft_glyphdata::typed_code_point;
use std::cell::{Cell as Flag, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use glyphcraft_tables::sfnt::{parse_tag, tag_str};
use glyphcraft_tables::show::{ShowNode, ShowOptions, show};
use glyphcraft_tables::{SfntFont, WriteOptions};
use serde_json::{Map, Value, json};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::{FontRef, TableProvider};
use skrifa::{GlyphId, GlyphNames, MetadataProvider, string::StringId};

use super::*;
use crate::params::Params;

mod color;
mod fields;
mod layout;

/// The commands of this module.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "tables.view",
            "Table View",
            [],
            None,
            "{font: path, face?: number, other?: path, otherFace?: number, table?: tag, find?: string, differing?: bool, from?: number, count?: number, outlines?: [ref]} one table of a finished font as a person reads it: view \"chart\" (heights on letters), \"tiles\" (a glyph or a pair each), \"rows\" (features or classes with their glyphs), \"fields\" (plain names and values) or \"raw\" (only tables.tree shows it). Without `table` only the tables of the file are listed. With `other` each item has the cells `a` and `b` and `differs`; `differing` keeps those. `find` keeps the items whose words or glyph names contain it; a row has all of its glyphs, and `glyphs` the outlines of the first of them; `outlines` asks for those of up to 1000 others by their refs, and then only {glyphs} is returned; from and count (default 0 and 200, at most 2000) pick a window of the items; nothing is written → {files: [{size, faces: [name]}], tables: [{tag, a, b}], view, sides, upm: [number], total, capped, items: [{key, label, tag, differs, a?, b?}], glyphs: {ref: {name, d, adv}}, error?}",
            always,
            tables_view
        ).files(const { &[FileParam::read("font"), FileParam::read("other")] }),
    ]
}

/// The most items one table gives.
const MOST_ITEMS: usize = 100_000;
/// The most steps of work one table is read with: a damaged file can name the same glyphs over and over.
const MOST_WORK: usize = 4_000_000;
/// The most items one call returns.
const MOST_ROWS: i64 = 2_000;
const DEFAULT_ROWS: i64 = 200;
/// The most pictures in the rows of one table.
const MOST_PICS: usize = 65_536;
/// The outlines that come with rows; the others are asked for by `outlines`, at most so many at once.
const FIRST_OUTLINES: usize = 1_500;
const MOST_OUTLINES: usize = 1_000;
/// The most commands kept of one outline.
const MOST_SEGMENTS: usize = 20_000;
/// The most bytes of outlines one call returns.
const MOST_PATHS: usize = 16 << 20;
/// Longest search text, in bytes.
const MOST_FIND: usize = 1_000;

/// A glyph of a picture, at `x`, `y` in font units, y up.
#[derive(Clone, Default)]
struct Placed {
    gid: u32,
    x: f64,
    y: f64,
    /// A layer of a color glyph: its color and its outline as it is painted.
    paint: Option<([u8; 4], Rc<str>)>,
}

/// Glyphs that stand together, `width` units wide.
#[derive(Clone, Default)]
struct Pic {
    glyphs: Vec<Placed>,
    width: f64,
    /// What they turn into.
    to: Option<Box<Pic>>,
    note: String,
    /// The width places the drawing only: the table does not hold it, so it is no difference.
    width_unheld: bool,
}

/// What one file holds of an item.
#[derive(Clone, Default)]
struct Entry {
    text: String,
    sub: String,
    pics: Vec<Pic>,
    colors: Vec<[u8; 4]>,
    /// The heights of a chart, each with its name.
    lines: Vec<(String, f64)>,
}

struct Item {
    key: String,
    label: String,
    tag: String,
    entry: Entry,
}

/// What a table is shown as.
struct View {
    kind: &'static str,
    /// Tiles with a line at each side of their glyph.
    sides: bool,
    items: Vec<Item>,
    capped: bool,
}

impl View {
    fn new(kind: &'static str) -> View {
        View { kind, sides: false, items: Vec::new(), capped: false }
    }

    fn push(&mut self, key: impl Into<String>, label: impl Into<String>, tag: impl Into<String>, entry: Entry) {
        if self.items.len() >= MOST_ITEMS {
            self.capped = true;
            return;
        }
        self.items.push(Item { key: key.into(), label: label.into(), tag: tag.into(), entry });
    }
}

/// One of the two fonts, read.
struct Face<'a> {
    sfnt: &'a SfntFont,
    font: FontRef<'a>,
    names: GlyphNames<'a>,
    glyphs: u32,
    upm: u16,
    /// The outline of a glyph and a number that stands for it.
    drawn: RefCell<HashMap<u32, Drawing>>,
    /// The hashes of outlines that were only compared.
    hashes: RefCell<HashMap<u32, u64>>,
    work: Flag<usize>,
}

/// The path of a glyph, its hash, and its leftmost, rightmost and highest point.
type Drawing = (Rc<str>, u64, f32, f32, f32);

#[derive(Default)]
struct SvgPen {
    /// The leftmost and the rightmost point.
    across: Option<(f32, f32)>,
    /// The highest point above the baseline.
    top: f32,
    out: String,
    count: usize,
}

impl SvgPen {
    fn add(&mut self, letter: char, points: &[f32]) {
        for &y in points.iter().skip(1).step_by(2) {
            self.top = self.top.max(y);
        }
        for &x in points.iter().step_by(2) {
            let (left, right) = self.across.unwrap_or((x, x));
            self.across = Some((left.min(x), right.max(x)));
        }
        self.count = self.count.saturating_add(1);
        if self.count > MOST_SEGMENTS || points.iter().any(|v| !v.is_finite()) {
            return;
        }
        self.out.push(letter);
        for (at, value) in points.iter().enumerate() {
            if at > 0 {
                self.out.push(' ');
            }
            self.out.push_str(&format!("{}", (value * 10.0).round() / 10.0));
        }
    }
}

impl OutlinePen for SvgPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[x, y]);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.add('Q', &[cx0, cy0, x, y]);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.add('C', &[cx0, cy0, cx1, cy1, x, y]);
    }
    fn close(&mut self) {
        self.add('Z', &[]);
    }
}

impl<'a> Face<'a> {
    fn new(sfnt: &'a SfntFont, bytes: &'a [u8]) -> Option<Face<'a>> {
        let font = FontRef::new(bytes).ok()?;
        let glyphs = font.maxp().map(|maxp| u32::from(maxp.num_glyphs())).unwrap_or(0);
        let upm = font.head().map(|head| head.units_per_em()).unwrap_or(1000).max(1);
        let names = GlyphNames::new(&font);
        Some(Face { sfnt, font, names, glyphs, upm, drawn: RefCell::default(), hashes: RefCell::default(), work: Flag::new(0) })
    }

    /// Takes `steps` of the work allowed; `false` once there is none left.
    fn spend(&self, steps: usize) -> bool {
        let done = self.work.get().saturating_add(steps);
        self.work.set(done);
        done <= MOST_WORK
    }

    fn name(&self, gid: u32) -> String {
        match self.names.get(GlyphId::new(gid)) {
            Some(name) => name.as_str().to_owned(),
            None => format!("glyph{gid}"),
        }
    }

    fn advance(&self, gid: u32) -> f64 {
        let metrics = self.font.glyph_metrics(Size::unscaled(), LocationRef::default());
        f64::from(metrics.advance_width(GlyphId::new(gid)).unwrap_or(0.0))
    }

    fn drawn(&self, gid: u32) -> Drawing {
        if let Some(found) = self.drawn.borrow().get(&gid) {
            return found.clone();
        }
        let made = self.draw(gid);
        self.drawn.borrow_mut().insert(gid, made.clone());
        made
    }

    /// The hash of an outline, without keeping the outline: a comparison goes through every glyph of the font.
    fn hash_of(&self, gid: u32) -> u64 {
        if let Some(found) = self.drawn.borrow().get(&gid) {
            return found.1;
        }
        *self.hashes.borrow_mut().entry(gid).or_insert_with(|| self.draw(gid).1)
    }

    fn draw(&self, gid: u32) -> Drawing {
        let mut pen = SvgPen::default();
        if let Some(outline) = self.font.outline_glyphs().get(GlyphId::new(gid)) {
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
            if outline.draw(settings, &mut pen).is_err() {
                pen.out.clear();
            }
        }
        let mut hasher = DefaultHasher::new();
        pen.out.hash(&mut hasher);
        let (left, right) = pen.across.unwrap_or_default();
        (Rc::<str>::from(pen.out), hasher.finish(), left, right, pen.top)
    }

    /// Glyphs in a row, each after the width of the one before.
    fn row(&self, gids: &[u32]) -> Pic {
        let mut pic = Pic::default();
        for &gid in gids.iter().take(64) {
            pic.glyphs.push(Placed { gid, x: pic.width, ..Placed::default() });
            pic.width += self.advance(gid);
        }
        pic
    }

    /// [`Face::row`] for glyphs shown by themselves: a mark, which has no width, gets the room of its drawing.
    fn seen(&self, gids: &[u32]) -> Pic {
        let mut pic = Pic::default();
        for &gid in gids.iter().take(64) {
            let advance = self.advance(gid);
            let (mut x, mut y, mut width) = (pic.width, 0.0, advance);
            // Only a mark is measured: a table can name every glyph of a large font.
            if advance == 0.0 {
                let (_, _, left, right, top) = self.drawn(gid);
                if right > left {
                    (x, width) = (pic.width - f64::from(left), f64::from(right - left));
                }
                // A mark drawn above the capitals comes down to where a capital ends.
                y = (f64::from(self.upm) * 0.75 - f64::from(top)).min(0.0);
            }
            pic.glyphs.push(Placed { gid, x, y, ..Placed::default() });
            pic.width += width;
        }
        pic
    }

    /// The glyph a character is, as the font maps it.
    fn glyph_of(&self, letter: char) -> Option<u32> {
        self.font.charmap().map(letter).map(|gid| gid.to_u32())
    }

    /// The fields of a table as `tables.show` reads them.
    fn shown(&self, tag: &str, depth: usize) -> std::result::Result<ShowNode, String> {
        let tag = parse_tag(tag).map_err(|e| e.to_string())?;
        let options = ShowOptions { tables: vec![tag], depth: Some(depth), glyph_names: true };
        let table = show(self.sfnt, &options).map_err(|e| e.to_string())?.into_iter().next().ok_or("the table is not there")?;
        match table.error {
            Some(error) => Err(error),
            None => Ok(table.root),
        }
    }
}

fn read_error(e: skrifa::raw::ReadError) -> String {
    format!("This table is damaged: {e}")
}

/// The items of one table of one font.
fn view_of(face: &Face<'_>, tag: &str) -> std::result::Result<View, String> {
    match tag {
        "OS/2" => fields::metrics(face),
        "hhea" => fields::line_spacing(face),
        "name" => fields::names(face),
        "head" | "maxp" | "post" | "vhea" | "gasp" => fields::plain(face, tag),
        "glyf" | "CFF" | "CFF2" => fields::outlines(face, tag),
        "cmap" => fields::characters(face),
        "hmtx" | "vmtx" => fields::widths(face, tag),
        "GSUB" => layout::substitution(face),
        "GPOS" => layout::positioning(face),
        "GDEF" => layout::classes(face),
        "kern" => layout::kern(face),
        "COLR" => color::glyphs(face),
        "CPAL" => color::palettes(face),
        _ => Ok(View::new("raw")),
    }
}

/// The names of the glyphs of a picture.
fn names_in(face: &Face<'_>, pic: &Pic, out: &mut Vec<String>) {
    out.extend(pic.glyphs.iter().map(|placed| face.name(placed.gid)));
    if let Some(to) = &pic.to {
        out.extend(to.glyphs.iter().map(|placed| face.name(placed.gid)));
    }
}

fn pic_has(pic: &Pic, gid: u32) -> bool {
    pic.glyphs.iter().any(|placed| placed.gid == gid) || pic.to.as_ref().is_some_and(|to| pic_has(to, gid))
}

fn pic_named(face: &Face<'_>, pic: &Pic, needle: &str) -> bool {
    let mut names = Vec::new();
    names_in(face, pic, &mut names);
    names.iter().any(|name| name.to_lowercase().contains(needle))
}

/// Whether an item is found by `needle`. A row that is found by its glyphs keeps only those pictures.
fn found(face: &Face<'_>, item: &mut Item, needle: &str, letter: Option<u32>, rows: bool) -> bool {
    let said = [&item.label, &item.tag, &item.entry.text, &item.entry.sub];
    if said.iter().any(|words| words.to_lowercase().contains(needle)) {
        return true;
    }
    let matches = |pic: &Pic| match letter {
        Some(gid) => pic_has(pic, gid),
        None => pic_named(face, pic, needle),
    };
    if rows {
        item.entry.pics.retain(matches);
        !item.entry.pics.is_empty()
    } else {
        item.entry.pics.iter().any(matches)
    }
}

/// What a picture is, without the numbers of the glyphs, which two fonts need not share.
fn pic_sign(face: &Face<'_>, pic: &Pic, out: &mut String) {
    for placed in &pic.glyphs {
        out.push_str(&face.name(placed.gid));
        let shape = match &placed.paint {
            Some((color, path)) => format!("{color:?}{path}"),
            None => face.hash_of(placed.gid).to_string(),
        };
        out.push_str(&format!(" {shape} {} {};", placed.x.round(), placed.y.round()));
    }
    let width = if pic.width_unheld { 0.0 } else { pic.width.round() };
    out.push_str(&format!("w{width} {}", pic.note));
    if let Some(to) = &pic.to {
        out.push('>');
        pic_sign(face, to, out);
    }
}

fn sign(face: &Face<'_>, entry: &Entry) -> String {
    let mut out = format!("{}\n{}\n{:?}{:?}", entry.text, entry.sub, entry.colors, entry.lines);
    for pic in &entry.pics {
        out.push('\n');
        pic_sign(face, pic, &mut out);
    }
    out
}

/// The outlines the items returned are drawn with.
#[derive(Default)]
struct Outlines {
    glyphs: Map<String, Value>,
    bytes: usize,
    /// The most outlines, where the others are asked for later.
    most: Option<usize>,
}

impl Outlines {
    fn wants(&self, key: &str) -> bool {
        !self.glyphs.contains_key(key) && self.bytes <= MOST_PATHS && self.most.is_none_or(|most| self.glyphs.len() < most)
    }

    fn add(&mut self, key: &str, face: &Face<'_>, gid: u32, path: &str) {
        if !self.wants(key) {
            return;
        }
        self.bytes = self.bytes.saturating_add(path.len());
        self.glyphs.insert(key.to_owned(), json!({ "name": face.name(gid), "d": path, "adv": face.advance(gid) }));
    }

    fn pic(&mut self, side: &str, face: &Face<'_>, pic: &Pic) -> Value {
        let glyphs: Vec<Value> = pic
            .glyphs
            .iter()
            .map(|placed| match &placed.paint {
                Some((color, path)) => {
                    let mut hasher = DefaultHasher::new();
                    path.hash(&mut hasher);
                    let key = format!("{side}{}:{}", placed.gid, hasher.finish());
                    self.add(&key, face, placed.gid, path);
                    json!([key, placed.x, placed.y, color])
                }
                None => {
                    let key = format!("{side}{}", placed.gid);
                    if self.wants(&key) {
                        self.add(&key, face, placed.gid, &face.drawn(placed.gid).0);
                    }
                    json!([key, placed.x, placed.y])
                }
            })
            .collect();
        let mut out = json!({ "g": glyphs, "w": pic.width });
        if let Some(map) = out.as_object_mut() {
            if let Some(to) = &pic.to {
                map.insert("to".into(), self.pic(side, face, to));
            }
            if !pic.note.is_empty() {
                map.insert("note".into(), json!(pic.note));
            }
        }
        out
    }

    /// An entry; with `others`, the signs of the pictures the other file has, those it lacks are marked.
    fn entry(&mut self, side: &str, face: &Face<'_>, entry: &Entry, others: Option<&HashSet<String>>) -> Value {
        let pics: Vec<Value> = entry
            .pics
            .iter()
            .map(|pic| {
                let mut out = self.pic(side, face, pic);
                if let (Some(others), Some(map)) = (others, out.as_object_mut()) {
                    let mut own = String::new();
                    pic_sign(face, pic, &mut own);
                    if !others.contains(&own) {
                        map.insert("differs".into(), json!(true));
                    }
                }
                out
            })
            .collect();
        json!({ "text": entry.text, "sub": entry.sub, "pics": pics, "colors": entry.colors, "lines": entry.lines })
    }
}

fn signs(face: &Face<'_>, entry: &Entry) -> HashSet<String> {
    entry
        .pics
        .iter()
        .map(|pic| {
            let mut out = String::new();
            pic_sign(face, pic, &mut out);
            out
        })
        .collect()
}

/// A file of the two, read as far as its tables.
struct Side {
    font: SfntFont,
    bytes: Vec<u8>,
    size: u64,
}

fn read_side(p: &Params<'_>, key: &str, face_key: &str) -> Result<Side> {
    let font = super::tables_file::load(p, key, face_key)?.font;
    let size = p.str(key).ok().and_then(|path| std::fs::metadata(path).ok()).map_or(0, |meta| meta.len());
    let bytes = glyphcraft_tables::write(&font, &WriteOptions::default())?;
    Ok(Side { font, bytes, size })
}

/// The names of the fonts of a collection, for a person to choose one; none for a file of one font.
fn face_names(p: &Params<'_>, key: &str) -> Vec<String> {
    let bytes = p.str(key).ok().and_then(|path| crate::io::read_file(std::path::Path::new(path)).ok());
    let Some(bytes) = bytes else { return Vec::new() };
    let count = glyphcraft_tables::sfnt::face_count(&bytes).map_or(1, |count| count.min(1_000));
    if count < 2 {
        return Vec::new();
    }
    (0..count)
        .map(|at| {
            let name = FontRef::from_index(&bytes, at).ok().and_then(|font| font.localized_strings(StringId::POSTSCRIPT_NAME).next());
            name.map_or_else(|| format!("Font {}", at.saturating_add(1)), |name| name.to_string())
        })
        .collect()
}

/// The table of `sfnt` that `tag` names: tags are compared without their trailing blanks.
fn has(sfnt: &SfntFont, tag: &str) -> bool {
    parse_tag(tag).is_ok_and(|tag| sfnt.tables.contains_key(&tag))
}

/// The outlines of glyphs by their refs: `a` or `b` for the file, and the number of the glyph. One that is in neither file is
/// left out.
fn outlines_of(sides: &[Side], wanted: &[&str]) -> Value {
    let mut outlines = Outlines::default();
    for (side, prefix) in sides.iter().zip(["a", "b"]) {
        let Some(face) = Face::new(&side.font, &side.bytes) else { continue };
        for key in wanted {
            let gid = key.strip_prefix(prefix).and_then(|number| number.parse::<u32>().ok()).filter(|gid| *gid < face.glyphs);
            if let Some(gid) = gid {
                outlines.add(key, &face, gid, &face.draw(gid).0);
            }
        }
    }
    json!({ "glyphs": outlines.glyphs })
}

fn tables_view(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("tables.view", v)?;
    let table = p.opt_str("table")?.unwrap_or_default().trim_end().to_owned();
    let find = p.opt_str("find")?.unwrap_or_default();
    if find.len() > MOST_FIND {
        return Err(p.bad(format!("`find` is longer than {MOST_FIND} bytes")));
    }
    let differing = p.bool_or("differing", false)?;
    let wanted = p.opt_strings("outlines")?;
    if wanted.as_ref().is_some_and(|wanted| wanted.len() > MOST_OUTLINES) {
        return Err(p.bad(format!("`outlines` asks for more than {MOST_OUTLINES} glyphs")));
    }
    let from = usize::try_from(p.opt_int("from", 0, i64::from(u32::MAX))?.unwrap_or(0)).unwrap_or(0);
    let count = usize::try_from(p.opt_int("count", 0, MOST_ROWS)?.unwrap_or(DEFAULT_ROWS)).unwrap_or(0);

    let mut sides = vec![read_side(&p, "font", "face")?];
    if p.get("other").is_some() {
        sides.push(read_side(&p, "other", "otherFace")?);
    }
    if let Some(wanted) = wanted {
        return Ok(outlines_of(&sides, &wanted));
    }
    let files: Vec<Value> =
        sides.iter().zip(["font", "other"]).map(|(side, key)| json!({ "size": side.size, "faces": face_names(&p, key) })).collect();
    let mut tags: Vec<String> = Vec::new();
    for side in &sides {
        for tag in side.font.tags() {
            let text = tag_str(tag).trim_end().to_owned();
            if !tags.contains(&text) {
                tags.push(text);
            }
        }
    }
    let length = |side: Option<&Side>, tag: &str| parse_tag(tag).ok().and_then(|tag| side?.font.get(tag).map(<[u8]>::len));
    let tables: Vec<Value> = tags.iter().map(|tag| json!({ "tag": tag, "a": length(sides.first(), tag), "b": length(sides.get(1), tag) })).collect();
    let mut out = json!({ "files": files, "tables": tables });
    if table.is_empty() {
        return Ok(out);
    }

    let faces: Vec<Option<Face<'_>>> = sides.iter().map(|side| Face::new(&side.font, &side.bytes)).collect();
    let mut error = None;
    let mut views: Vec<Option<View>> = Vec::new();
    for face in &faces {
        let view = face.as_ref().filter(|face| has(face.sfnt, &table)).and_then(|face| match view_of(face, &table) {
            Ok(view) => Some(view),
            Err(why) => {
                error = Some(why);
                None
            }
        });
        views.push(view);
    }
    let kind = views.iter().flatten().map(|view| view.kind).next().unwrap_or("raw");
    let with_sides = views.iter().flatten().any(|view| view.sides);
    let capped = views.iter().flatten().any(|view| view.capped);

    let needle = find.to_lowercase();
    let mut letters = find.chars();
    let letter = match (letters.next(), letters.next()) {
        (Some(one), None) => Some(one),
        // A code in any spelling stands for its character.
        _ => typed_code_point(find.trim()).and_then(char::from_u32),
    };

    // The items of both by their keys: those of the first in its order, then those only the second has.
    let mut order: Vec<[Option<Item>; 2]> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (side, view) in views.into_iter().enumerate() {
        for item in view.into_iter().flat_map(|view| view.items) {
            let place = *at.entry(item.key.clone()).or_insert_with(|| {
                order.push([None, None]);
                order.len().saturating_sub(1)
            });
            if let Some(slot) = order.get_mut(place).and_then(|pair| pair.get_mut(side)) {
                *slot = Some(item);
            }
        }
    }
    let two = faces.len() > 1;
    let differs = |pair: &[Option<Item>; 2]| {
        let own = |side: usize| Some(sign(faces.get(side)?.as_ref()?, &pair.get(side)?.as_ref()?.entry));
        two && own(0) != own(1)
    };
    let mut kept: Vec<([Option<Item>; 2], Option<bool>)> = Vec::new();
    for mut pair in order {
        // The sign is taken before a search leaves pictures out.
        let known = differing.then(|| differs(&pair));
        if known == Some(false) {
            continue;
        }
        if !needle.is_empty() {
            let mut any = false;
            for (side, item) in pair.iter_mut().enumerate() {
                if let (Some(item), Some(Some(face))) = (item.as_mut(), faces.get(side)) {
                    let gid = letter.and_then(|letter| face.glyph_of(letter));
                    any |= found(face, item, &needle, gid, kind == "rows");
                }
            }
            if !any {
                continue;
            }
        }
        kept.push((pair, known));
    }

    let total = kept.len();
    let mut outlines = Outlines { most: (kind == "rows").then_some(FIRST_OUTLINES), ..Outlines::default() };
    let mut items = Vec::new();
    for (pair, known) in kept.into_iter().skip(from).take(count) {
        let differs = known.unwrap_or_else(|| differs(&pair));
        let mut row = Map::new();
        if let Some(item) = pair.iter().flatten().next() {
            row.insert("key".into(), json!(item.key));
            row.insert("label".into(), json!(item.label));
            row.insert("tag".into(), json!(item.tag));
        }
        row.insert("differs".into(), json!(differs));
        for (side, (name, prefix)) in [("a", "a"), ("b", "b")].into_iter().enumerate() {
            let (Some(Some(item)), Some(Some(face))) = (pair.get(side), faces.get(side)) else { continue };
            let other = 1 - side.min(1);
            let theirs = match (differs, pair.get(other), faces.get(other)) {
                (true, Some(Some(item)), Some(Some(face))) => Some(signs(face, &item.entry)),
                _ => None,
            };
            row.insert(name.into(), outlines.entry(prefix, face, &item.entry, theirs.as_ref()));
        }
        items.push(Value::Object(row));
    }
    if let Some(map) = out.as_object_mut() {
        map.insert("view".into(), json!(kind));
        map.insert("sides".into(), json!(with_sides));
        map.insert("upm".into(), json!(faces.iter().map(|face| face.as_ref().map_or(1000, |face| face.upm)).collect::<Vec<_>>()));
        map.insert("total".into(), json!(total));
        map.insert("capped".into(), json!(capped));
        map.insert("items".into(), Value::Array(items));
        map.insert("glyphs".into(), Value::Object(outlines.glyphs));
        if let Some(error) = error {
            map.insert("error".into(), json!(error));
        }
    }
    Ok(out)
}
