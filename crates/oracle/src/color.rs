//! `COLR` and `CPAL` compared value by value.
//!
//! | Part | Compared as |
//! |---|---|
//! | `COLR` paints | the paint graph of each colour glyph both fonts have, from its root: every number, palette index, extend and composite mode, and the glyphs by name. Offsets and shared paints and layers do not matter: a paint is read again wherever it is used |
//! | layers | a layer list within a layer list counts as the layers it holds, and a list of one layer as that layer. Version 0 layers read as glyphs with a solid, opaque fill; whether a glyph has version 0 layers or a version 1 paint is compared as its `form` |
//! | variations | each number's deltas by region, through the `DeltaSetIndexMap` when there is one. A variable paint that does not vary equals the static one |
//! | clip boxes | per glyph, when both fonts give the glyph a version 1 paint |
//! | `CPAL` | the colour of every palette entry, the palettes' types and labels, the entries' labels, by the text of their names |
//!
//! Keys name the glyph and the path to the value: `COLR A layer 2 fill x0`. Where two paints are
//! of different kinds the kinds are the difference, and what lies under them is not compared.
//! Work is bounded by [`MAX_WORK`] per font; a glyph past it, or one that cannot be read, is a
//! difference, so nothing passes uncompared.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use skrifa::raw::tables::variations::{DeltaSetIndexMap, ItemVariationStore};
use skrifa::raw::types::Tag;
use skrifa::raw::{FontData, FontRead, FontRef, TableProvider};

use crate::Difference;
use crate::compare::name_texts;
use crate::values::{Common, Found, Value, Varied, axis_tags, region_names};

/// Most paints, colour stops and deltas read from one font.
const MAX_WORK: usize = 1 << 24;
/// Most paints and colour stops of one glyph.
const MAX_GLYPH_PAINTS: usize = 1 << 16;
/// Deepest nesting of paints.
const MAX_DEPTH: usize = 64;
/// Most colours read from the palettes of one font.
const MAX_COLORS: usize = 1 << 18;
/// The variation index of a value that does not vary.
const NO_VARIATION: u32 = 0xFFFF_FFFF;
/// The palette index of the text colour.
const FOREGROUND: u16 = 0xFFFF;

fn bytes<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N], String> {
    at.checked_add(N)
        .and_then(|end| data.get(at..end))
        .and_then(|s| <[u8; N]>::try_from(s).ok())
        .ok_or_else(|| "a value lies outside the table".to_string())
}

fn u8_at(data: &[u8], at: usize) -> Result<u8, String> {
    bytes::<1>(data, at).map(|[b]| b)
}

fn u16_at(data: &[u8], at: usize) -> Result<u16, String> {
    bytes(data, at).map(u16::from_be_bytes)
}

fn u24_at(data: &[u8], at: usize) -> Result<usize, String> {
    let [a, b, c] = bytes::<3>(data, at)?;
    Ok(u32::from_be_bytes([0, a, b, c]) as usize)
}

fn u32_at(data: &[u8], at: usize) -> Result<u32, String> {
    bytes(data, at).map(u32::from_be_bytes)
}

/// How a number of a paint is stored.
#[derive(Clone, Copy)]
enum Kind {
    F2Dot14,
    FWord,
    UfWord,
    Fixed,
}

impl Kind {
    fn len(self) -> usize {
        if matches!(self, Kind::Fixed) { 4 } else { 2 }
    }

    /// What one step of the stored integer, and of a delta, is worth.
    fn unit(self) -> f64 {
        match self {
            Kind::F2Dot14 => 1.0 / 16_384.0,
            Kind::FWord | Kind::UfWord => 1.0,
            Kind::Fixed => 1.0 / 65_536.0,
        }
    }

    fn read(self, data: &[u8], at: usize) -> Result<f64, String> {
        let raw = match self {
            Kind::F2Dot14 | Kind::FWord => f64::from(bytes(data, at).map(i16::from_be_bytes)?),
            Kind::UfWord => f64::from(u16_at(data, at)?),
            Kind::Fixed => f64::from(bytes(data, at).map(i32::from_be_bytes)?),
        };
        Ok(raw * self.unit())
    }
}

type Numbers = &'static [(&'static str, Kind)];

/// The name and the numbers of a static paint format of the gradient and transform kinds, in
/// stored order, which is also the order of their variation indices.
fn numbers_of(format: u8) -> Option<(&'static str, Numbers)> {
    use Kind::{F2Dot14, FWord, Fixed, UfWord};
    let found: (&'static str, Numbers) = match format {
        4 => ("linear gradient", &[("x0", FWord), ("y0", FWord), ("x1", FWord), ("y1", FWord), ("x2", FWord), ("y2", FWord)]),
        6 => ("radial gradient", &[("x0", FWord), ("y0", FWord), ("r0", UfWord), ("x1", FWord), ("y1", FWord), ("r1", UfWord)]),
        8 => ("sweep gradient", &[("centerX", FWord), ("centerY", FWord), ("startAngle", F2Dot14), ("endAngle", F2Dot14)]),
        12 => ("transform", &[("xx", Fixed), ("yx", Fixed), ("xy", Fixed), ("yy", Fixed), ("dx", Fixed), ("dy", Fixed)]),
        14 => ("translate", &[("dx", FWord), ("dy", FWord)]),
        16 => ("scale", &[("scaleX", F2Dot14), ("scaleY", F2Dot14)]),
        18 => ("scale around a centre", &[("scaleX", F2Dot14), ("scaleY", F2Dot14), ("centerX", FWord), ("centerY", FWord)]),
        20 => ("uniform scale", &[("scale", F2Dot14)]),
        22 => ("uniform scale around a centre", &[("scale", F2Dot14), ("centerX", FWord), ("centerY", FWord)]),
        24 => ("rotate", &[("angle", F2Dot14)]),
        26 => ("rotate around a centre", &[("angle", F2Dot14), ("centerX", FWord), ("centerY", FWord)]),
        28 => ("skew", &[("xSkewAngle", F2Dot14), ("ySkewAngle", F2Dot14)]),
        30 => ("skew around a centre", &[("xSkewAngle", F2Dot14), ("ySkewAngle", F2Dot14), ("centerX", FWord), ("centerY", FWord)]),
        _ => return None,
    };
    Some(found)
}

const CLIP: Numbers = &[("xMin", Kind::FWord), ("yMin", Kind::FWord), ("xMax", Kind::FWord), ("yMax", Kind::FWord)];

/// The names of the composite modes, by number.
const MODES: &[&str] = &[
    "clear",
    "source",
    "destination",
    "source over",
    "destination over",
    "source in",
    "destination in",
    "source out",
    "destination out",
    "source atop",
    "destination atop",
    "xor",
    "plus",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "color dodge",
    "color burn",
    "hard light",
    "soft light",
    "difference",
    "exclusion",
    "multiply",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// A paint: its own values by name, and the paints under it, each with its part of the path.
#[derive(Debug, PartialEq)]
struct Node {
    kind: &'static str,
    values: BTreeMap<String, Value>,
    children: Vec<(&'static str, Node)>,
}

const LAYERS: &str = "layers";

impl Node {
    /// A stack of layers: a stack within it gives its own layers, and one layer stands alone.
    fn stack(layers: Vec<Node>) -> Node {
        let mut children = Vec::with_capacity(layers.len());
        for layer in layers {
            if layer.kind == LAYERS {
                children.extend(layer.children);
            } else {
                children.push(("layer", layer));
            }
        }
        if children.len() == 1
            && let Some((_, only)) = children.pop()
        {
            return only;
        }
        Node { kind: LAYERS, values: BTreeMap::new(), children }
    }

    fn text(&self) -> String {
        if self.kind == LAYERS { format!("{} layers", self.children.len()) } else { self.kind.to_string() }
    }
}

/// What a colour glyph is drawn with.
struct Drawn {
    /// `version 0 layers`, `version 1 paint` or both.
    form: &'static str,
    /// The version 1 paint, else the version 0 layers.
    paint: Node,
    /// The version 0 layers of a glyph that has both.
    fallback: Option<Node>,
    clip: Option<Value>,
}

/// Regions named, and the data that says what each adds.
struct Variations<'a> {
    map: Option<DeltaSetIndexMap<'a>>,
    store: ItemVariationStore<'a>,
    regions: Vec<Rc<str>>,
}

/// A `COLR` table read as raw bytes.
struct Colr<'a> {
    data: &'a [u8],
    names: &'a dyn Fn(u32) -> String,
    /// Version 0 base glyphs: the first layer and the number of layers.
    base: BTreeMap<u16, (usize, usize)>,
    layer_records: usize,
    layer_count: usize,
    /// Version 1 base glyphs: where the paint is.
    paints: BTreeMap<u16, usize>,
    /// Where the layer list is, and its length.
    layer_list: Option<(usize, usize)>,
    /// Clip boxes by first glyph: the last glyph, and where the box is.
    clips: BTreeMap<u16, (u16, usize)>,
    variations: Option<Variations<'a>>,
    /// Work left for the font, and for the glyph being read.
    left: usize,
    glyph_left: usize,
}

impl<'a> Colr<'a> {
    fn read(font: &FontRef<'a>, data: &'a [u8], names: &'a dyn Fn(u32) -> String, deltas: bool) -> Result<Colr<'a>, String> {
        let version = u16_at(data, 0)?;
        if version > 1 {
            return Err(format!("unknown version {version}"));
        }
        let mut out = Colr {
            data,
            names,
            base: BTreeMap::new(),
            layer_records: u32_at(data, 8)? as usize,
            layer_count: usize::from(u16_at(data, 12)?),
            paints: BTreeMap::new(),
            layer_list: None,
            clips: BTreeMap::new(),
            variations: None,
            left: MAX_WORK,
            glyph_left: 0,
        };
        let records = u32_at(data, 4)? as usize;
        let mut last = None;
        // Readers search the records by glyph id, so records out of order would not be found.
        let mut ordered =
            |gid: u16| if last.replace(gid).is_none_or(|l| l < gid) { Ok(()) } else { Err("the base glyphs are out of order".to_string()) };
        for i in 0..usize::from(u16_at(data, 2)?) {
            let at = records.saturating_add(6 * i);
            let gid = u16_at(data, at)?;
            ordered(gid)?;
            out.base.insert(gid, (usize::from(u16_at(data, at.saturating_add(2))?), usize::from(u16_at(data, at.saturating_add(4))?)));
        }
        if version == 0 {
            return Ok(out);
        }
        // Each offset counts from the start of the table; 0 is none.
        let part = |at: usize| u32_at(data, at).map(|v| (v != 0).then_some(v as usize));
        if let Some(list) = part(14)? {
            let mut last = None;
            for i in 0..u32_at(data, list)? as usize {
                let at = list.saturating_add(4).saturating_add(i.saturating_mul(6));
                let gid = u16_at(data, at)?;
                if last.replace(gid).is_some_and(|l| l >= gid) {
                    return Err("the base glyph paints are out of order".into());
                }
                out.paints.insert(gid, list.saturating_add(u32_at(data, at.saturating_add(2))? as usize));
            }
        }
        if let Some(list) = part(18)? {
            out.layer_list = Some((list, u32_at(data, list)? as usize));
        }
        if let Some(list) = part(22)? {
            let format = u8_at(data, list)?;
            if format != 1 {
                return Err(format!("unknown clip list format {format}"));
            }
            let mut last: Option<u16> = None;
            for i in 0..u32_at(data, list.saturating_add(1))? as usize {
                let at = list.saturating_add(5).saturating_add(i.saturating_mul(7));
                let (start, end) = (u16_at(data, at)?, u16_at(data, at.saturating_add(2))?);
                if end < start || last.is_some_and(|l| l >= start) {
                    return Err("the clip ranges are out of order".into());
                }
                last = Some(end);
                out.clips.insert(start, (end, list.saturating_add(u24_at(data, at.saturating_add(4))?)));
            }
        }
        if deltas && let Some(store) = part(30)? {
            let read = |at: usize| data.get(at..).map(FontData::new).ok_or_else(|| "an offset lies outside the table".to_string());
            let store = ItemVariationStore::read(read(store)?).map_err(|e| format!("the variation store: {e}"))?;
            let map = match part(26)? {
                Some(at) => Some(DeltaSetIndexMap::read(read(at)?).map_err(|e| format!("the variation index map: {e}"))?),
                None => None,
            };
            let regions = region_names(&store, &axis_tags(font))?;
            out.variations = Some(Variations { map, store, regions });
        }
        Ok(out)
    }

    /// Takes `n` from the font's work.
    fn spend(&mut self, n: usize) -> Result<(), String> {
        self.left = self.left.checked_sub(n).ok_or_else(|| format!("not compared: the font's paints take more than {MAX_WORK} steps"))?;
        Ok(())
    }

    /// Takes one paint or colour stop from the glyph's share, and from the font's work.
    fn step(&mut self) -> Result<(), String> {
        self.glyph_left =
            self.glyph_left.checked_sub(1).ok_or_else(|| format!("not compared: more than {MAX_GLYPH_PAINTS} paints and colour stops"))?;
        self.spend(1)
    }

    /// What the regions add to the value with variation index `index`, in units of `unit`.
    fn vary(&mut self, value: &mut Varied, index: u32, unit: f64) -> Result<(), String> {
        let Some(v) = self.variations.as_ref().filter(|_| index != NO_VARIATION) else { return Ok(()) };
        let (outer, inner) = match &v.map {
            Some(map) => map.get(index).map(|i| (i.outer, i.inner)).map_err(|e| format!("the variation index map: {e}"))?,
            None => ((index >> 16) as u16, (index & 0xFFFF) as u16),
        };
        // No deltas for the index that says so, nor for one past the store.
        if (outer, inner) == (u16::MAX, u16::MAX) || outer >= v.store.item_variation_data_count() {
            return Ok(());
        }
        let data = match v.store.item_variation_data().get(usize::from(outer)) {
            Some(Ok(data)) => data,
            Some(Err(e)) => return Err(format!("the variation store: {e}")),
            None => return Ok(()),
        };
        if inner >= data.item_count() {
            return Ok(());
        }
        for (region, delta) in data.region_indexes().iter().zip(data.delta_set(inner)) {
            let name = v.regions.get(usize::from(region.get())).ok_or("a variation region that does not exist")?;
            value.vary(name, f64::from(delta) * unit);
        }
        let regions = data.region_indexes().len();
        self.spend(regions)
    }

    /// The numbers `fields` at `at`, varying from `base` on when the paint is a variable one.
    fn numbers(&mut self, at: usize, fields: Numbers, varies: bool) -> Result<BTreeMap<String, Value>, String> {
        let len: usize = fields.iter().map(|(_, k)| k.len()).sum();
        let base = if varies { u32_at(self.data, at.saturating_add(len))? } else { NO_VARIATION };
        let mut out = BTreeMap::new();
        let mut pos = at;
        for (i, (name, kind)) in (0u32..).zip(fields) {
            let mut value = Varied::fixed(kind.read(self.data, pos)?);
            if base != NO_VARIATION {
                self.vary(&mut value, base.saturating_add(i), kind.unit())?;
            }
            out.insert((*name).to_string(), Value::Numbers(vec![value]));
            pos = pos.saturating_add(kind.len());
        }
        Ok(out)
    }

    fn glyph(&self, gid: u16, base: u16) -> Value {
        let name = (self.names)(u32::from(gid));
        Value::Text(if gid == base { format!("{name} (the base glyph)") } else { name })
    }

    /// The paint at `at` of colour glyph `base`.
    fn paint(&mut self, at: usize, base: u16, depth: usize) -> Result<Node, String> {
        if depth > MAX_DEPTH {
            return Err(format!("not compared: paints nested deeper than {MAX_DEPTH}"));
        }
        self.step()?;
        let data = self.data;
        let below = |from: usize| u24_at(data, at.saturating_add(from)).map(|o| at.saturating_add(o));
        let format = u8_at(data, at)?;
        // 3, 5, 7, 9 and the odd formats from 13 to 31 are the variable forms of the one before.
        let varies = format % 2 == 1 && (3..=31).contains(&format) && format != 11;
        let format = if varies { format - 1 } else { format };
        let next = depth + 1;
        Ok(match format {
            1 => {
                let count = usize::from(u8_at(data, at.saturating_add(1))?);
                let first = u32_at(data, at.saturating_add(2))? as usize;
                let (list, len) = self.layer_list.ok_or("layers without a layer list")?;
                if first.saturating_add(count) > len {
                    return Err("layers past the layer list".into());
                }
                let mut layers = Vec::with_capacity(count);
                for i in 0..count {
                    let slot = list.saturating_add(4).saturating_add(first.saturating_add(i).saturating_mul(4));
                    layers.push(self.paint(list.saturating_add(u32_at(data, slot)? as usize), base, next)?);
                }
                Node::stack(layers)
            }
            2 => {
                let mut values = self.numbers(at.saturating_add(3), &[("alpha", Kind::F2Dot14)], varies)?;
                values.insert("palette index".into(), palette_index(u16_at(data, at.saturating_add(1))?));
                Node { kind: "solid", values, children: Vec::new() }
            }
            10 => {
                let glyph = self.glyph(u16_at(data, at.saturating_add(4))?, base);
                let fill = self.paint(below(1)?, base, next)?;
                Node { kind: "glyph", values: BTreeMap::from([("glyph".to_string(), glyph)]), children: vec![("fill", fill)] }
            }
            11 => {
                // The other glyph's paint is compared as that glyph's own.
                let glyph = self.glyph(u16_at(data, at.saturating_add(1))?, base);
                Node { kind: "colour glyph", values: BTreeMap::from([("glyph".to_string(), glyph)]), children: Vec::new() }
            }
            32 => {
                let mode = u8_at(data, at.saturating_add(4))?;
                let mode = MODES.get(usize::from(mode)).map(|m| (*m).to_string()).unwrap_or_else(|| format!("unknown mode {mode}"));
                let source = self.paint(below(1)?, base, next)?;
                let backdrop = self.paint(below(5)?, base, next)?;
                Node {
                    kind: "composite",
                    values: BTreeMap::from([("mode".to_string(), Value::Text(mode))]),
                    children: vec![("source", source), ("backdrop", backdrop)],
                }
            }
            _ => {
                let (kind, fields) = numbers_of(format).ok_or_else(|| format!("unknown paint format {format}"))?;
                // The matrix of a transform stands apart, with its own variation index.
                let from = if format == 12 { below(4)? } else { at.saturating_add(4) };
                let mut values = self.numbers(from, fields, varies)?;
                if format <= 8 {
                    self.color_line(below(1)?, varies, &mut values)?;
                    Node { kind, values, children: Vec::new() }
                } else {
                    Node { kind, values, children: vec![("paint", self.paint(below(1)?, base, next)?)] }
                }
            }
        })
    }

    /// The extend mode and the stops of the colour line at `at`.
    fn color_line(&mut self, at: usize, varies: bool, out: &mut BTreeMap<String, Value>) -> Result<(), String> {
        let extend = match u8_at(self.data, at)? {
            0 => "pad".to_string(),
            1 => "repeat".to_string(),
            2 => "reflect".to_string(),
            other => format!("unknown extend {other}"),
        };
        out.insert("extend".into(), Value::Text(extend));
        let len = if varies { 10 } else { 6 };
        for i in 0..usize::from(u16_at(self.data, at.saturating_add(1))?) {
            self.step()?;
            let stop = at.saturating_add(3).saturating_add(i * len);
            let mut offset = Varied::fixed(Kind::F2Dot14.read(self.data, stop)?);
            let mut alpha = Varied::fixed(Kind::F2Dot14.read(self.data, stop.saturating_add(4))?);
            let index = if varies { u32_at(self.data, stop.saturating_add(6))? } else { NO_VARIATION };
            if index != NO_VARIATION {
                self.vary(&mut offset, index, Kind::F2Dot14.unit())?;
                self.vary(&mut alpha, index.saturating_add(1), Kind::F2Dot14.unit())?;
            }
            out.insert(format!("stop {i} offset"), Value::Numbers(vec![offset]));
            out.insert(format!("stop {i} palette index"), palette_index(u16_at(self.data, stop.saturating_add(2))?));
            out.insert(format!("stop {i} alpha"), Value::Numbers(vec![alpha]));
        }
        Ok(())
    }

    /// The version 0 layers of a base glyph, as the paints they stand for.
    fn layers(&mut self, first: usize, count: usize, base: u16) -> Result<Node, String> {
        if first.saturating_add(count) > self.layer_count {
            return Err("layers past the layer records".into());
        }
        let mut layers = Vec::with_capacity(count);
        for i in first..first.saturating_add(count) {
            self.step()?;
            let at = self.layer_records.saturating_add(4 * i);
            let glyph = self.glyph(u16_at(self.data, at)?, base);
            let color = palette_index(u16_at(self.data, at.saturating_add(2))?);
            let opaque = Value::Numbers(vec![Varied::fixed(1.0)]);
            let fill = Node {
                kind: "solid",
                values: BTreeMap::from([("palette index".to_string(), color), ("alpha".to_string(), opaque)]),
                children: Vec::new(),
            };
            layers.push(Node { kind: "glyph", values: BTreeMap::from([("glyph".to_string(), glyph)]), children: vec![("fill", fill)] });
        }
        Ok(Node::stack(layers))
    }

    /// What glyph `gid` is drawn with; `None` for a glyph without colour.
    fn drawn(&mut self, gid: u16) -> Result<Option<Drawn>, String> {
        self.glyph_left = MAX_GLYPH_PAINTS;
        let layers = match self.base.get(&gid).copied() {
            Some((first, count)) => Some(self.layers(first, count, gid)?),
            None => None,
        };
        let paint = match self.paints.get(&gid).copied() {
            Some(at) => Some(self.paint(at, gid, 0)?),
            None => None,
        };
        let clip = match self.clips.range(..=gid).next_back().map(|(_, c)| *c) {
            Some((end, at)) if end >= gid => {
                let varies = match u8_at(self.data, at)? {
                    1 => false,
                    2 => true,
                    other => return Err(format!("unknown clip box format {other}")),
                };
                let mut sides = self.numbers(at.saturating_add(1), CLIP, varies)?;
                let sides = CLIP.iter().filter_map(|(name, _)| sides.remove(*name));
                Some(Value::Numbers(sides.filter_map(|v| if let Value::Numbers(n) = v { Some(n) } else { None }).flatten().collect()))
            }
            _ => None,
        };
        Ok(match (paint, layers) {
            (Some(paint), None) => Some(Drawn { form: "version 1 paint", paint, fallback: None, clip }),
            (Some(paint), Some(layers)) => Some(Drawn { form: "version 0 layers and version 1 paint", paint, fallback: Some(layers), clip }),
            (None, Some(paint)) => Some(Drawn { form: "version 0 layers", paint, fallback: None, clip: None }),
            (None, None) => None,
        })
    }
}

fn palette_index(index: u16) -> Value {
    Value::Text(if index == FOREGROUND { "the text colour".into() } else { index.to_string() })
}

fn compare_nodes(path: &str, a: &Node, b: &Node, out: &mut Found) {
    if a.kind != b.kind {
        out.push(format!("{path} paint"), a.text(), b.text());
        return;
    }
    let keys: BTreeSet<&String> = a.values.keys().chain(b.values.keys()).collect();
    for k in keys {
        out.values(|| format!("{path} {k}"), a.values.get(k), b.values.get(k));
    }
    if a.children.len() != b.children.len() {
        out.push(format!("{path} layers"), a.text(), b.text());
    }
    for (i, ((part, x), (_, y))) in a.children.iter().zip(&b.children).enumerate() {
        let path = if a.kind == LAYERS { format!("{path} {part} {i}") } else { format!("{path} {part}") };
        compare_nodes(&path, x, y, out);
    }
}

fn table<'a>(font: &FontRef<'a>, tag: &[u8; 4]) -> &'a [u8] {
    font.table_data(Tag::new(tag)).map(|d| d.as_bytes()).unwrap_or_default()
}

/// The differences between the `COLR` tables of two fonts that both have one. `names` give the
/// glyphs' names by id; `deltas` says whether variations are compared.
pub(crate) fn compare_colr<'a>(
    (a, a_names): (&FontRef<'a>, &'a dyn Fn(u32) -> String),
    (b, b_names): (&FontRef<'a>, &'a dyn Fn(u32) -> String),
    common: &Common,
    deltas: bool,
) -> Vec<Difference> {
    let (raw_a, raw_b) = (table(a, b"COLR"), table(b, b"COLR"));
    let count = |f: &FontRef| f.maxp().map(|m| usize::from(m.num_glyphs())).unwrap_or(0);
    if raw_a == raw_b && common.len() == count(a) && common.len() == count(b) && common.iter().all(|(_, x, y)| x == y) {
        return Vec::new();
    }
    let mut out = Found::default();
    let state = |e: Option<String>| e.map(|e| format!("unreadable: {e}")).unwrap_or_else(|| "readable".into());
    let (mut x, mut y) = match (Colr::read(a, raw_a, a_names, deltas), Colr::read(b, raw_b, b_names, deltas)) {
        (Ok(x), Ok(y)) => (x, y),
        (x, y) => {
            out.push("COLR table".into(), state(x.err()), state(y.err()));
            return out.0;
        }
    };
    for (name, ga, gb) in common {
        let (Ok(ga), Ok(gb)) = (u16::try_from(ga.to_u32()), u16::try_from(gb.to_u32())) else { continue };
        let path = format!("COLR {name}");
        let form = |d: &Option<Drawn>| d.as_ref().map_or("absent", |d| d.form).to_string();
        match (x.drawn(ga), y.drawn(gb)) {
            (Ok(Some(p)), Ok(Some(q))) => {
                if p.form != q.form {
                    out.push(format!("{path} form"), p.form.into(), q.form.into());
                } else if let (Some(p), Some(q)) = (&p.fallback, &q.fallback) {
                    compare_nodes(&format!("{path} version 0"), p, q, &mut out);
                }
                // Version 0 has no clip boxes, which the form says already.
                if p.form.ends_with("paint") && q.form.ends_with("paint") {
                    out.values(|| format!("{path} clip box"), p.clip.as_ref(), q.clip.as_ref());
                }
                compare_nodes(&path, &p.paint, &q.paint, &mut out);
            }
            (Ok(None), Ok(None)) => {}
            (Ok(p), Ok(q)) => out.push(path, form(&p), form(&q)),
            (p, q) => out.push(path, state(p.err()), state(q.err())),
        }
    }
    out.0
}

/// The palettes by value.
fn palettes(font: &FontRef) -> Result<BTreeMap<String, Value>, String> {
    let data = table(font, b"CPAL");
    let version = u16_at(data, 0)?;
    if version > 1 {
        return Err(format!("unknown version {version}"));
    }
    let count = |at: usize| u16_at(data, at).map(usize::from);
    let (entries, palettes, records) = (count(2)?, count(4)?, count(6)?);
    let first = u32_at(data, 8)? as usize;
    if entries.saturating_mul(palettes) > MAX_COLORS {
        return Err(format!("not compared: more than {MAX_COLORS} colours"));
    }
    let mut out = BTreeMap::new();
    for p in 0..palettes {
        let start = count(12 + 2 * p)?;
        if start.saturating_add(entries) > records {
            return Err(format!("palette {p} runs past the colour records"));
        }
        for e in 0..entries {
            let [b, g, r, a] = bytes::<4>(data, first.saturating_add(4 * (start + e)))?;
            out.insert(format!("CPAL palette {p} entry {e}"), Value::Text(format!("#{r:02X}{g:02X}{b:02X}{a:02X}")));
        }
    }
    // The arrays of version 1; a missing one stands for types of 0 and no labels.
    let after = 12 + 2 * palettes;
    let array = |i: usize| if version == 0 { Ok(0) } else { u32_at(data, after + 4 * i).map(|o| o as usize) };
    let (types, labels, entry_labels) = (array(0)?, array(1)?, array(2)?);
    let label = |array: usize, i: usize| -> Result<Value, String> {
        let id = if array == 0 { 0xFFFF } else { u16_at(data, array.saturating_add(2 * i))? };
        Ok(Value::Text(if id == 0xFFFF {
            "none".into()
        } else {
            Some(name_texts(font, id)).filter(|t| !t.is_empty()).unwrap_or_else(|| "a name the font lacks".into())
        }))
    };
    for p in 0..palettes {
        let kind = if types == 0 { 0 } else { u32_at(data, types.saturating_add(4 * p))? };
        out.insert(format!("CPAL palette {p} type"), Value::Text(format!("{kind:#010x}")));
        out.insert(format!("CPAL palette {p} label"), label(labels, p)?);
    }
    for e in 0..entries {
        out.insert(format!("CPAL entry {e} label"), label(entry_labels, e)?);
    }
    Ok(out)
}

/// The differences between the `CPAL` tables of two fonts that both have one.
pub(crate) fn compare_cpal(a: &FontRef, b: &FontRef) -> Vec<Difference> {
    let mut out = Found::default();
    match (palettes(a), palettes(b)) {
        (Ok(x), Ok(y)) => out.maps(&x, &y),
        (Err(_), Err(_)) if table(a, b"CPAL") == table(b, b"CPAL") => {}
        (x, y) => {
            let state = |e: Option<String>| e.map(|e| format!("unreadable: {e}")).unwrap_or_else(|| "readable".into());
            out.push("CPAL table".into(), state(x.err()), state(y.err()));
        }
    }
    out.0
}
