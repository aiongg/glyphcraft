//! A layer's data ([`LayerInfo`]) and its background, as each format version writes it.
//!
//! | Field | Versions 3 and 4 | Version 2 |
//! |---|---|---|
//! | name | `name` | the same; brace, bracket and colour layers are named by their role (`{100, 20}`, `[300]`, `]300]`, `Color 1`); a layer with such a name and without the role has another one ([`v2_name`]) and its own in `userData` (`com.glyphcraft.layerName`) |
//! | attributes | `attr`: `coordinates` (version 4: `"-"` for the master's value), `axisRules` `{min?, max?}`, `colorPalette` (an index or `"*"`), `color`, `sbixSize`, `svg` | read from the name, as glyphsLib 6.15.0 reads it (`classes.py`, Apache-2.0; see `NOTICE`) |
//! | smart-glyph poles | `partSelection` `{property: 1 or 2}` | `userData.PartSelection` |
//! | vertical metrics | `vertWidth`, `vertOrigin` | the same |
//! | metrics keys | `metricLeft` … `metricVertOrigin` | `leftMetricsKey`, `rightMetricsKey`, `widthMetricsKey` |
//! | colour, visibility | `color` (as a glyph's), `visible = 1` | the same |
//! | guides | `guides` (as a master's) | `guideLines` |
//! | hints | `hints`, kept as stored values; hints read from a UFO (glyphsLib's dictionaries) are converted, as glyphsLib 6.15.0's hint builder reads them (`builder/hints.py`, Apache-2.0; see `NOTICE`) | the same, index paths and points as brace strings |
//! | annotations | `annotations` `{type, pos?, angle?, text?, width?}` | the same with `position` `"{x, y}"` |
//! | image | `backgroundImage` `{imagePath, pos, scale, angle, slant, crop [x, y, w, h], alpha, locked}` | `transform` `"{a, b, c, d, tx, ty}"`, `crop` `"{{x, y}, {w, h}}"`, `locked = "1"` |
//! | background | `background` `{shapes, anchors, guides, hints, annotations, backgroundImage}` | `paths` and `components` for `shapes`, `guideLines` for `guides` |
//! | user data | `userData` | the same |
//!
//! A key becomes a field only when writing the field back says the same ([`crate::same_value`]), and
//! so does each item of a list, the other items being kept beside it ([`crate::unread`]); the
//! background only as a whole. When the text differs (quotes, key order, layout), the value as read
//! stays beside the field and is written while the field still says it. Anything else stays
//! in the layer's `Extra` as written, and so does a value the writer leaves out (`visible = 0`, an
//! empty list or dictionary), which the writer then writes from there. Version 2 names stay names:
//! the attributes read from them are the model's view, and a change to the attributes that the
//! name does not say is reported by [`losses`].
//!
//! Written from the GlyphsSDK format documents (Apache-2.0).

use glyphcraft_model::{
    Anchor, Annotation, Axes, Axis, AxisRule, Background, Extra, Font, Guide, Hint, Image, Layer, LayerAttrs, LayerInfo, MAX_ANNOTATIONS,
    MAX_AXIS_VALUES, MAX_COORDINATE, MAX_LAYER_GUIDES, MAX_LAYER_HINTS, MAX_PART_PROPERTIES, MetricsKeys, PaletteEntry, PerAxis, Shape, SmartPole,
    Transform, UserData,
    backgrounds::{DRAWING_LAYER, is_marked},
};
use glyphcraft_plist::openstep::{self, Dialect};
use glyphcraft_plist::{Array, Dict, Layout, Num, Str, Value};

use crate::design::str_of;
use crate::{Result, as_pair, bad, finish, int, into_extra, list, num, pair, string, take};

/// A layer-like dictionary's shapes and anchors.
pub(crate) type Drawing = (Vec<Shape>, Vec<Anchor>);
/// A dictionary's entries as they are built.
pub(crate) type Entries = Vec<(Str, Value)>;

/// Pushes a drawing's shapes and anchors as entries, in a format version.
pub(crate) type PushShapes = fn(&mut Entries, &[Shape], &[Anchor], &str, u32) -> Result<()>;

/// How one version reads and writes the shapes and anchors of a layer-like dictionary.
pub(crate) struct Shapes {
    /// Takes the shapes and anchors out of a dictionary in a format version; `None` when one of
    /// them does not read.
    pub take: fn(&mut Dict, u32) -> Option<Drawing>,
    /// Pushes them as entries.
    pub push: PushShapes,
    /// Builds the dictionary in the version's key order.
    pub finish: fn(Vec<(Str, Value)>, &Extra) -> Dict,
}

pub(crate) fn dialect(version: u32) -> Dialect {
    match version {
        2 => Dialect::Glyphs2,
        4 => Dialect::Glyphs4,
        _ => Dialect::Glyphs3,
    }
}

pub(crate) fn same_text(a: &Value, b: &Value, version: u32) -> bool {
    let (mut x, mut y) = (String::new(), String::new());
    openstep::write_value(&mut x, a, dialect(version));
    openstep::write_value(&mut y, b, dialect(version));
    x == y
}

/// The value under `key`, taken out of `d` when writing it back says the same. One the writer
/// would write as another text (a one-line dictionary, quotes a string does not need) stays beside
/// the field ([`crate::LAYOUT_KEY`]).
pub(crate) fn take_same<T>(
    d: &mut Dict,
    key: &str,
    version: u32,
    read: impl Fn(&Value) -> Option<T>,
    write: impl Fn(&T) -> Option<Value>,
) -> Option<T> {
    let v = d.get(key)?;
    let t = read(v)?;
    let w = write(&t)?;
    let relayout = !same_text(&w, v, version);
    if relayout && !crate::same_value(&w, v) {
        return None;
    }
    if let Some(source) = take(d, key)
        && relayout
    {
        crate::keep_layout(d, key, source);
    }
    Some(t)
}

/// The items of the list under `key` that write back as the same value; the others are kept beside
/// them ([`crate::unread`]), and so are all of a list of more than `max`. When the text differs, the
/// list as read stays beside the field ([`crate::LAYOUT_KEY`]). An empty list stays in `d`.
pub(crate) fn take_list<T>(
    d: &mut Dict,
    key: &str,
    version: u32,
    max: usize,
    read: impl Fn(&Value) -> Option<T>,
    write: impl Fn(&T) -> Option<Value>,
) -> Vec<T> {
    let fits = d.get(key).and_then(Value::as_array).is_some_and(|a| a.items.len() <= max);
    crate::unread::take_items(d, key, true, |item| {
        let t = read(item).filter(|_| fits)?;
        let w = write(&t)?;
        let same = same_text(&w, item, version);
        (same || crate::same_value(&w, item)).then_some((t, same))
    })
}

fn push_list<T>(e: &mut Vec<(Str, Value)>, key: &str, items: &[T], write: impl Fn(&T) -> Option<Value>, what: &str) -> Result<()> {
    if !items.is_empty() {
        let values = items.iter().map(|i| write(i).ok_or_else(|| bad(what, "a value is not a finite number"))).collect::<Result<_>>()?;
        e.push((key.into(), list(values)));
    }
    Ok(())
}

/// A number the model accepts: finite and within [`MAX_COORDINATE`]. Anything else keeps its
/// key as written.
pub(crate) fn number(v: &Value) -> Option<f64> {
    v.as_num().map(Num::as_f64).filter(|f| in_range(*f))
}

/// [`number`], also of a number written as text (`"60.5"`), as some files have layer attributes.
fn number_or_text(v: &Value) -> Option<f64> {
    match v {
        Value::String(s) => s.as_str().trim().parse::<f64>().ok().filter(|f| in_range(*f)),
        v => number(v),
    }
}

fn in_range(f: f64) -> bool {
    f.is_finite() && f.abs() <= MAX_COORDINATE
}

/// Whether the model accepts an anchor's position (a background with one that it does not stays
/// as written).
pub(crate) fn anchor_in_range(a: &Anchor) -> bool {
    in_range(a.x) && in_range(a.y)
}

pub(crate) fn take_text(d: &mut Dict, key: &str, version: u32) -> Option<String> {
    take_same(d, key, version, |v| str_of(v).filter(|s| !s.is_empty()), |s: &String| Some(string(s)))
}

pub(crate) fn take_flag(d: &mut Dict, key: &str, version: u32) -> bool {
    take_same(d, key, version, |v| crate::is_one(v).then_some(()), |_| Some(int(1))).is_some()
}

fn compact(items: Vec<Value>) -> Value {
    Value::Array(Array { items, layout: Layout::Compact, ..Default::default() })
}

// ── attributes ─────────────────────────────────────────────────────────────────────────────────

fn read_rule(v: &Value) -> Option<AxisRule> {
    let d = v.as_dict()?;
    if d.entries.iter().any(|(k, _)| !matches!(k.as_str(), "min" | "max")) {
        return None;
    }
    let end = |k: &str| match d.get(k) {
        Some(v) => number_or_text(v).map(Some),
        None => Some(None),
    };
    Some(AxisRule { min: end("min")?, max: end("max")? })
}

fn write_rule(r: &AxisRule) -> Option<Value> {
    let mut e = Vec::new();
    if let Some(m) = r.max {
        e.push(("max".into(), num(m, "axisRules").ok()?));
    }
    if let Some(m) = r.min {
        e.push(("min".into(), num(m, "axisRules").ok()?));
    }
    Some(Value::Dict(Dict { entries: e, layout: Layout::Multiline, ..Default::default() }))
}

fn read_attrs(v: &Value, version: u32) -> Option<LayerAttrs> {
    let mut d = v.as_dict()?.clone();
    if d.is_empty() {
        return None;
    }
    let mut a = LayerAttrs::default();
    if let Some(c) = take(&mut d, "coordinates") {
        let items = &c.as_array()?.items;
        if items.is_empty() || items.len() > MAX_AXIS_VALUES {
            return None;
        }
        let read = |i: &Value| if version >= 4 && i.as_str() == Some("-") { Some(None) } else { number_or_text(i).map(Some) };
        a.coordinates = PerAxis::as_read(items.iter().map(read).collect::<Option<_>>()?);
    }
    if let Some(r) = take(&mut d, "axisRules") {
        let items = &r.as_array()?.items;
        if items.is_empty() || items.len() > MAX_AXIS_VALUES {
            return None;
        }
        a.axis_rules = PerAxis::as_read(items.iter().map(read_rule).collect::<Option<_>>()?);
    }
    if let Some(p) = take(&mut d, "colorPalette") {
        a.color_palette = Some(match &p {
            Value::String(s) if s.as_str() == "*" => PaletteEntry::Foreground,
            _ => match p.as_num()? {
                Num::Int(i) => PaletteEntry::Index(u16::try_from(i).ok()?),
                Num::Float(_) => return None,
            },
        });
    }
    let flag = |d: &mut Dict, k: &str| -> Option<bool> {
        match take(d, k) {
            Some(v) => matches!(v.as_num(), Some(Num::Int(1))).then_some(true),
            None => Some(false),
        }
    };
    a.full_color = flag(&mut d, "color")?;
    a.svg = flag(&mut d, "svg")?;
    if let Some(s) = take(&mut d, "sbixSize") {
        a.sbix_size = match s.as_num()? {
            Num::Int(i) => Some(u16::try_from(i).ok()?),
            Num::Float(_) => return None,
        };
    }
    a.extra = into_extra(d);
    Some(a)
}

/// Nameless axes, as many as a layer that was just read has values for: they have the numbers it was read with.
pub(crate) fn read_axes(a: &LayerAttrs) -> Axes {
    std::iter::repeat_n(Axis::default(), a.coordinates.len().max(a.axis_rules.len())).collect()
}

fn write_attrs(a: &LayerAttrs, axes: &[Axis]) -> Option<Value> {
    let mut e: Vec<(Str, Value)> = Vec::new();
    if !a.coordinates.is_empty() {
        let items = a.coordinates.in_order(axes);
        let items = items.iter().map(|c| match c {
            Some(v) => num(*v, "coordinates").ok(),
            None => Some(string("-")),
        });
        e.push(("coordinates".into(), list(items.collect::<Option<_>>()?)));
    }
    if !a.axis_rules.is_empty() {
        e.push(("axisRules".into(), list(a.axis_rules.in_order(axes).iter().map(write_rule).collect::<Option<_>>()?)));
    }
    match a.color_palette {
        Some(PaletteEntry::Index(i)) => e.push(("colorPalette".into(), int(i))),
        Some(PaletteEntry::Foreground) => e.push(("colorPalette".into(), string("*"))),
        None => {}
    }
    if a.full_color {
        e.push(("color".into(), int(1)));
    }
    if let Some(s) = a.sbix_size {
        e.push(("sbixSize".into(), int(s)));
    }
    if a.svg {
        e.push(("svg".into(), int(1)));
    }
    Some(Value::Dict(finish(e, &a.extra)))
}

/// The attributes without the smart-glyph poles, which have a key of their own.
pub(crate) fn has_attr_keys(a: &LayerAttrs) -> bool {
    !LayerAttrs { smart_poles: Vec::new(), ..a.clone() }.is_empty()
}

fn read_poles(v: &Value) -> Option<Vec<SmartPole>> {
    let d = v.as_dict()?;
    if d.is_empty() || d.len() > MAX_PART_PROPERTIES {
        return None;
    }
    d.entries
        .iter()
        .map(|(k, v)| {
            let top = match v.as_num() {
                Some(Num::Int(2)) => true,
                _ if crate::is_one(v) => false,
                _ => return None,
            };
            Some(SmartPole { property: k.as_str().to_string(), top })
        })
        .collect()
}

fn write_poles(poles: &[SmartPole]) -> Value {
    let entries = poles.iter().map(|p| (Str::new(p.property.as_str()), int(if p.top { 2 } else { 1 }))).collect();
    Value::Dict(Dict { entries, layout: Layout::Multiline, ..Default::default() })
}

/// The attributes a version 2 layer name says, as glyphsLib 6.15.0 reads them
/// (`GSLayer._is_brace_layer`, `_bracket_axis_rules`, `_color_palette_index`): coordinates between
/// the first `{` and `}` (not in a background's name); a bracket rule `[n]` (from n) or `]n]` (up
/// to n), the last one in the name, on the first axis; `Color n` or `Color *`. The reference app's
/// other colour layer names, which glyphsLib does not read, give the other colour attributes:
/// `Color` a full-colour layer, `iColor n` an sbix layer of n pixels per em, `svg` an svg layer.
/// A number beyond the model's coordinate limit (a date in a backup's name, `[20240131]`) is not
/// a coordinate or a rule.
pub(crate) fn v2_attrs(name: &str) -> LayerAttrs {
    let mut a = LayerAttrs::default();
    if !name.contains(".background")
        && let (Some(open), Some(close)) = (name.find('{'), name.find('}'))
        && let Some(inner) = name.get(open + 1..close)
        && let Some(c) = inner.split(',').map(|p| p.trim().parse::<f64>().ok().filter(|f| in_range(*f)).map(Some)).collect::<Option<Vec<_>>>()
        && c.len() <= MAX_AXIS_VALUES
    {
        a.coordinates = PerAxis::as_read(c);
    }
    if let Some((_, reverse, value)) = v2_bracket(name) {
        let rule = if reverse { AxisRule { min: None, max: Some(value) } } else { AxisRule { min: Some(value), max: None } };
        a.axis_rules = PerAxis::as_read(vec![rule]);
    }
    let trimmed = name.trim();
    match trimmed {
        "Color" => a.full_color = true,
        "svg" => a.svg = true,
        _ => {}
    }
    if let Some(rest) = trimmed.strip_prefix("iColor ")
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
    {
        a.sbix_size = rest.parse::<u16>().ok();
    }
    if let Some(rest) = trimmed.strip_prefix("Color ") {
        if rest == "*" {
            a.color_palette = Some(PaletteEntry::Foreground);
        } else if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
            a.color_palette = rest.parse::<u16>().ok().map(PaletteEntry::Index);
        }
    }
    a
}

/// `name` for a layer whose attributes were `before` and are `now`, without what would give the layer a status in a version
/// 2 file ([`v2_attrs`]) that it lost or that only taking the lost one out would add: coordinates, a bracket rule or a
/// color. What the name said of a layer that never was one stays, as the user typed it. `None` when nothing is left.
pub fn name_for(name: &str, before: &LayerAttrs, now: &LayerAttrs) -> Option<String> {
    let says = v2_attrs(name);
    let goes = |has: fn(&LayerAttrs) -> bool| !has(now) && (has(before) || !has(&says));
    let (coordinates, rules, color) = (goes(|a| !a.coordinates.is_empty()), goes(|a| !a.axis_rules.is_empty()), goes(has_color));
    let mut out = name.to_string();
    loop {
        let read = v2_attrs(&out);
        if color && has_color(&read) {
            return None;
        }
        if coordinates
            && !read.coordinates.is_empty()
            && let (Some(open), Some(close)) = (out.find('{'), out.find('}'))
            && open < close
        {
            out.replace_range(open..=close, "");
        } else if rules && let Some((at, _, _)) = v2_bracket(&out) {
            out.replace_range(at, "");
        } else {
            break;
        }
    }
    if out != name {
        out = out.trim().to_string();
    }
    Some(out).filter(|name| !name.is_empty())
}

/// The user data key for the name of a layer that has another one in a version 2 file ([`v2_name`]): `{name, nameInFile}`.
const LAYER_NAME: &str = "com.glyphcraft.layerName";

/// What a version 2 file calls a layer whose name says a status that the layer does not have ([`v2_attrs`]), so that every
/// app reads what the layer is: the part that says it is put in parentheses, `Idea [50]` becomes `Idea (50)` and `Color`
/// `(Color)`. A layer whose name does not say the status it has gets a name that does ([`name_that_says`]). `None` for a name
/// that can stay.
fn v2_name(info: &LayerInfo) -> Option<String> {
    let has = said_by_names(&info.attrs);
    if !has.is_empty() && info.name.as_deref().map(v2_attrs).unwrap_or_default() != has {
        let name = name_that_says(info.name.as_deref().unwrap_or_default(), &has);
        if name.is_some() {
            return name;
        }
    }
    let name = info.name.as_deref()?;
    let (says, has) = (v2_attrs(name), &info.attrs);
    if has_color(&says) && !has_color(has) {
        return Some(format!("({})", name.trim()));
    }
    let coordinates = !says.coordinates.is_empty() && has.coordinates.is_empty();
    let rules = !says.axis_rules.is_empty() && has.axis_rules.is_empty();
    let other = |c: char| match c {
        '{' if coordinates => '(',
        '}' if coordinates => ')',
        '[' if rules => '(',
        ']' if rules => ')',
        _ => c,
    };
    (coordinates || rules).then(|| name.chars().map(other).collect())
}

/// What of `attrs` the names of version 2 can say, as [`v2_attrs`] reads it: all but the smart poles and unknown keys, and no
/// axis rule that is empty after the last one.
fn said_by_names(attrs: &LayerAttrs) -> LayerAttrs {
    let mut has = LayerAttrs { smart_poles: Vec::new(), extra: Extra::new(), ..attrs.clone() };
    while let Some(last) = has.axis_rules.keys().last().copied().filter(|last| has.axis_rules.on(*last) == Some(&AxisRule::default())) {
        has.axis_rules.take(last);
    }
    has
}

/// A name for a layer called `name` that says `has` in a version 2 file: `Idea {550, 80}`, `Idea [300]` or `Color 2`. `None`
/// where no name can: a range with two ends or on another axis than the first, a place that leaves an axis to the master, or
/// more than one status.
fn name_that_says(name: &str, has: &LayerAttrs) -> Option<String> {
    let color = match has.color_palette {
        Some(PaletteEntry::Foreground) => Some("Color *".to_string()),
        Some(PaletteEntry::Index(n)) => Some(format!("Color {n}")),
        None if has.full_color => Some("Color".into()),
        None if has.svg => Some("svg".into()),
        None => has.sbix_size.map(|n| format!("iColor {n}")),
    };
    let named = color.unwrap_or_else(|| {
        let mut named = name_for(name, &v2_attrs(name), &LayerAttrs::default()).unwrap_or_default();
        let place: Vec<String> = has.coordinates.values().flatten().map(f64::to_string).collect();
        if !place.is_empty() {
            named.push_str(&format!(" {{{}}}", place.join(", ")));
        }
        for rule in has.axis_rules.values() {
            match (rule.min, rule.max) {
                (Some(from), None) => named.push_str(&format!(" [{from}]")),
                (None, Some(to)) => named.push_str(&format!(" ]{to}]")),
                _ => {}
            }
        }
        named.trim().to_string()
    });
    (v2_attrs(&named) == *has).then_some(named)
}

/// Takes the names of [`LAYER_NAME`] out of the user data. The layer gets its own name back unless another app has renamed
/// it since.
fn take_layer_name(info: &mut LayerInfo) {
    let Some(at) = info.user_data.0.entries.iter().position(|(k, _)| k.as_str() == LAYER_NAME) else { return };
    let text = |key: &str| info.user_data.get(LAYER_NAME).and_then(Value::as_dict).and_then(|d| d.get(key)).and_then(str_of);
    let (Some(name), Some(in_file)) = (text("name"), text("nameInFile")) else { return };
    if info.name.as_deref() == Some(in_file.as_str()) {
        info.name = Some(name).filter(|name| !name.is_empty());
    }
    info.user_data.0.remove_at(at);
}

fn has_color(a: &LayerAttrs) -> bool {
    a.color_palette.is_some() || a.full_color || a.svg || a.sbix_size.is_some()
}

/// The last `[n]` or `]n]` in a name (spaces allowed around `n`): where it stands, whether it opens
/// with `]`, and `n`.
fn v2_bracket(name: &str) -> Option<(std::ops::Range<usize>, bool, f64)> {
    let bytes = name.as_bytes();
    let mut found = None;
    for (i, b) in bytes.iter().enumerate() {
        if !matches!(b, b'[' | b']') {
            continue;
        }
        let rest = name.get(i + 1..)?;
        let trimmed = rest.trim_start();
        let digits: String = trimmed.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            continue;
        }
        let after = trimmed.get(digits.len()..)?.trim_start();
        if after.starts_with(']')
            && let Some(n) = digits.parse::<f64>().ok().filter(|n| in_range(*n))
        {
            let end = i.saturating_add(1).saturating_add(rest.find(']')?).saturating_add(1);
            found = Some((i..end, *b == b']', n));
        }
    }
    found
}

// ── annotations, images ────────────────────────────────────────────────────────────────────────

fn read_annotation(v: &Value, version: u32) -> Option<Annotation> {
    let mut d = v.as_dict()?.clone();
    let kind = str_of(&take(&mut d, "type")?)?;
    let (mut x, mut y) = (0.0, 0.0);
    if version == 2 {
        if let Some(p) = take(&mut d, "position") {
            let n = crate::v2::braced_numbers(p.as_str()?, 2)?;
            (x, y) = (*n.first()?, *n.get(1)?);
        }
    } else if let Some(p) = take(&mut d, "pos") {
        (x, y) = as_pair(&p, "pos").ok()?;
    }
    if !(in_range(x) && in_range(y)) {
        return None;
    }
    let angle = match take(&mut d, "angle") {
        Some(a) => number(&a)?,
        None => 0.0,
    };
    let text = match take(&mut d, "text") {
        Some(t) => Some(str_of(&t)?),
        None => None,
    };
    let width = match take(&mut d, "width") {
        Some(w) => number(&w)?,
        None => 0.0,
    };
    Some(Annotation { id: Default::default(), kind, x, y, angle, text, width, extra: into_extra(d) })
}

fn write_annotation(a: &Annotation, version: u32) -> Option<Value> {
    let mut e = vec![("type".into(), string(&a.kind))];
    if (a.x, a.y) != (0.0, 0.0) {
        if version == 2 {
            if !(a.x.is_finite() && a.y.is_finite()) {
                return None;
            }
            e.push(("position".into(), string(&crate::v2::braced(&[a.x, a.y]))));
        } else {
            e.push(("pos".into(), pair(a.x, a.y, "annotation").ok()?));
        }
    }
    if a.angle != 0.0 {
        e.push(("angle".into(), num(a.angle, "annotation").ok()?));
    }
    if let Some(t) = &a.text {
        e.push(("text".into(), string(t)));
    }
    if a.width != 0.0 {
        e.push(("width".into(), num(a.width, "annotation").ok()?));
    }
    Some(Value::Dict(finish(e, &a.extra)))
}

/// A version 2 crop, `"{{x, y}, {w, h}}"`.
fn read_crop_v2(s: &str) -> Option<[f64; 4]> {
    let inner = s.trim().strip_prefix('{')?.strip_suffix('}')?;
    let (a, b) = inner.split_once("},")?;
    let p = crate::v2::braced_numbers(&format!("{a}}}"), 2)?;
    let q = crate::v2::braced_numbers(b.trim(), 2)?;
    Some([*p.first()?, *p.get(1)?, *q.first()?, *q.get(1)?])
}

fn write_crop_v2(c: &[f64; 4]) -> String {
    let [x, y, w, h] = *c;
    format!("{{{}, {}}}", crate::v2::braced(&[x, y]), crate::v2::braced(&[w, h]))
}

pub(crate) fn read_image(v: &Value, version: u32) -> Option<Image> {
    let mut d = v.as_dict()?.clone();
    let mut i = Image { path: take_text(&mut d, "imagePath", version), ..Default::default() };
    if version == 2 {
        if let Some(t) = take(&mut d, "transform") {
            let m: [f64; 6] = crate::v2::braced_numbers(t.as_str()?, 6)?.try_into().ok()?;
            i.transform = Transform::Matrix(m);
        } else {
            i.transform = Transform::Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        }
        if let Some(c) = take(&mut d, "crop") {
            i.crop = Some(read_crop_v2(c.as_str()?)?);
        }
        i.locked = take_same(&mut d, "locked", version, |v| crate::is_one(v).then_some(()), |_| Some(string("1"))).is_some();
    } else {
        let pair_or = |d: &mut Dict, k: &str, default: (f64, f64)| -> Option<(f64, f64)> {
            match take(d, k) {
                Some(v) => as_pair(&v, k).ok(),
                None => Some(default),
            }
        };
        let pos = pair_or(&mut d, "pos", (0.0, 0.0))?;
        let scale = pair_or(&mut d, "scale", (1.0, 1.0))?;
        let slant = pair_or(&mut d, "slant", (0.0, 0.0))?;
        let angle = match take(&mut d, "angle") {
            Some(a) => number(&a)?,
            None => 0.0,
        };
        i.transform = Transform::Decomposed { pos, scale, angle, slant };
        if let Some(c) = take(&mut d, "crop") {
            let items = &c.as_array()?.items;
            let [x, y, w, h] = items.as_slice() else { return None };
            i.crop = Some([number(x)?, number(y)?, number(w)?, number(h)?]);
        }
        i.locked = take_flag(&mut d, "locked", version);
    }
    if let Some(a) = take(&mut d, "alpha") {
        i.alpha = Some(number(&a)?);
    }
    i.extra = into_extra(d);
    Some(i)
}

pub(crate) fn write_image(i: &Image, version: u32) -> Option<Value> {
    let mut e = Vec::new();
    if let Some(p) = &i.path {
        e.push(("imagePath".into(), string(p)));
    }
    if version == 2 {
        if !i.transform.is_identity() {
            let m = i.transform.affine().as_coeffs();
            if m.iter().any(|f| !f.is_finite()) {
                return None;
            }
            e.push(("transform".into(), string(&crate::v2::braced(&m))));
        }
        if let Some(c) = &i.stored_crop() {
            if c.iter().any(|f| !f.is_finite()) {
                return None;
            }
            e.push(("crop".into(), string(&write_crop_v2(c))));
        }
        if i.locked {
            e.push(("locked".into(), string("1")));
        }
    } else {
        let (pos, scale, angle, slant) = match i.transform {
            Transform::Decomposed { pos, scale, angle, slant } => (pos, scale, angle, slant),
            Transform::Matrix(m) => crate::decompose(m)?,
        };
        if pos != (0.0, 0.0) {
            e.push(("pos".into(), pair(pos.0, pos.1, "image").ok()?));
        }
        if scale != (1.0, 1.0) {
            e.push(("scale".into(), pair(scale.0, scale.1, "image").ok()?));
        }
        if angle != 0.0 {
            e.push(("angle".into(), num(angle, "image").ok()?));
        }
        if slant != (0.0, 0.0) {
            e.push(("slant".into(), pair(slant.0, slant.1, "image").ok()?));
        }
        if let Some(c) = &i.stored_crop() {
            e.push(("crop".into(), compact(c.iter().map(|v| num(*v, "crop")).collect::<Result<_>>().ok()?)));
        }
        if i.locked {
            e.push(("locked".into(), int(1)));
        }
    }
    if let Some(a) = i.alpha {
        e.push(("alpha".into(), num(a, "alpha").ok()?));
    }
    Some(Value::Dict(finish(e, &i.extra)))
}

// ── guides, hints, annotations and image: what a layer and its background share ────────────────

/// What a layer and its background both hold besides shapes and anchors.
#[derive(Default)]
struct Content {
    guides: Vec<Guide>,
    hints: Vec<Hint>,
    annotations: Vec<Annotation>,
    image: Option<Image>,
}

fn guide_key(version: u32) -> &'static str {
    if version == 2 { "guideLines" } else { "guides" }
}

fn read_guide(v: &Value, version: u32) -> Option<Guide> {
    let g = if version == 2 { crate::v2::read_guide(v) } else { crate::design::read_guide(v) }?;
    (in_range(g.x) && in_range(g.y) && g.angle.is_finite()).then_some(g)
}

fn write_guide(g: &Guide, version: u32) -> Option<Value> {
    if version == 2 { crate::v2::write_guide(g) } else { crate::design::write_guide(g) }
}

fn take_guides(d: &mut Dict, version: u32) -> Vec<Guide> {
    let key = guide_key(version);
    let own = if version == 2 { crate::v2::GUIDE_ALIGNMENT } else { crate::design::ORIENTATION };
    crate::design::with_own_reference(d, key, own, |d| {
        take_list(d, key, version, MAX_LAYER_GUIDES, |v| read_guide(v, version), |g| write_guide(g, version))
    })
}

fn take_content(d: &mut Dict, version: u32) -> Content {
    Content {
        guides: take_guides(d, version),
        hints: take_list(
            d,
            "hints",
            version,
            MAX_LAYER_HINTS,
            |v| Some(Hint::new(glyphcraft_model::Family::Glyphs, v.clone())),
            |h: &Hint| Some(h.value.clone()),
        ),
        annotations: take_list(d, "annotations", version, MAX_ANNOTATIONS, |v| read_annotation(v, version), |a| write_annotation(a, version)),
        image: take_same(d, "backgroundImage", version, |v| read_image(v, version), |i| write_image(i, version)),
    }
}

fn push_content(e: &mut Vec<(Str, Value)>, c: Content, version: u32, at: &str) -> Result<()> {
    push_list(e, guide_key(version), &c.guides, |g| write_guide(g, version), at)?;
    // Hints read from a UFO are converted; those of other formats have no place here, and
    // [`losses`] lists them.
    let hints: Vec<Value> = c.hints.iter().filter_map(|h| hint_value(h, version)).collect();
    push_list(e, "hints", &hints, |h| Some(h.clone()), at)?;
    push_list(e, "annotations", &c.annotations, |a| write_annotation(a, version), at)?;
    if let Some(i) = &c.image {
        e.push(("backgroundImage".into(), write_image(i, version).ok_or_else(|| bad(at, "an image value is not a finite number"))?));
    }
    Ok(())
}

/// A hint as this version writes it: as stored, or converted from the dictionary a UFO's
/// glyphsLib key holds ([`hint_from_ufo`]). `None` for a hint of another format.
pub(crate) fn hint_value(h: &Hint, version: u32) -> Option<Value> {
    match h.family {
        glyphcraft_model::Family::Glyphs => Some(h.value.clone()),
        glyphcraft_model::Family::Ufo => {
            let mut d = h.value.as_dict()?.clone();
            let settings = take_settings(&mut d);
            Some(with_settings(hint_from_ufo(&Value::Dict(d), version)?, settings))
        }
        _ => None,
    }
}

/// Takes a hint's `settings` out of it: a dictionary in every version, and none of glyphsLib's keys.
pub(crate) fn take_settings(d: &mut Dict) -> Option<(Str, Value)> {
    let at = d.entries.iter().position(|(k, _)| k.as_str() == "settings")?;
    d.remove_at(at)
}

/// `hint` with the `settings` [`take_settings`] took out, at their place among its sorted keys.
pub(crate) fn with_settings(mut hint: Value, settings: Option<(Str, Value)>) -> Value {
    if let (Value::Dict(h), Some((key, value))) = (&mut hint, settings) {
        let at = h.entries.iter().position(|(k, _)| k.as_str() > key.as_str()).unwrap_or(h.entries.len());
        h.insert_at(at, key, value);
    }
    hint
}

/// A hint read from a UFO, glyphsLib's dictionary (`builder/hints.py`, Apache-2.0; see `NOTICE`),
/// in this version's form: keys sorted, defaults left out (`horizontal` false, `options` 0,
/// `stem` -2, an empty `name` or `type`), node index paths and points as lists, in version 2 as
/// brace strings. `None` when a key or value has no such form.
pub(crate) fn hint_from_ufo(v: &Value, version: u32) -> Option<Value> {
    let d = v.as_dict()?;
    let number = |n: Num| -> Option<Value> {
        match n {
            Num::Int(i) => Some(int(i)),
            Num::Float(f) => num(f, "hint").ok(),
        }
    };
    let numbers = |a: &Array| a.items.iter().map(|x| x.as_num().map(Num::as_f64).filter(|f| f.is_finite())).collect::<Option<Vec<f64>>>();
    let compact = |items: Vec<Value>| Value::Array(Array { items, layout: Layout::Compact, ..Default::default() });
    let mut e: Vec<(Str, Value)> = Vec::new();
    for (k, x) in &d.entries {
        let key = k.as_str();
        let item = match key {
            "horizontal" => x.as_bool()?.then(|| int(1)),
            "name" | "type" => Some(x.as_str()?).filter(|t| !t.is_empty()).map(string),
            "options" => match x.as_num()? {
                n if n.as_f64() == 0.0 => None,
                n => Some(number(n)?),
            },
            "stem" => match x.as_num()? {
                n if n.as_f64() == -2.0 => None,
                n => Some(number(n)?),
            },
            "origin" | "other1" | "other2" | "target" => Some(match x {
                Value::String(t) if key == "target" && matches!(t.as_str(), "up" | "down") => string(t.as_str()),
                // A side bearing, `origin = lsb;`.
                Value::Array(a) if matches!(a.items.as_slice(), [Value::String(_)]) => string(a.items.first()?.as_str()?),
                Value::Array(a) if version == 2 => string(&crate::v2::braced(&numbers(a)?)),
                Value::Array(a) => compact(
                    a.items
                        .iter()
                        .map(|i| match i {
                            Value::String(t) => Some(string(t.as_str())),
                            other => other.as_num().and_then(number),
                        })
                        .collect::<Option<Vec<_>>>()?,
                ),
                _ => return None,
            }),
            "place" | "scale" => {
                let n = numbers(x.as_array()?)?;
                Some(if version == 2 {
                    string(&crate::v2::braced(&n))
                } else {
                    compact(n.into_iter().map(|f| num(f, "hint").ok()).collect::<Option<Vec<_>>>()?)
                })
            }
            _ => return None,
        };
        if let Some(item) = item {
            e.push((key.into(), item));
        }
    }
    e.sort_by(|a, b| a.0.as_str().as_bytes().cmp(b.0.as_str().as_bytes()));
    Some(Value::Dict(Dict { entries: e, layout: Layout::Multiline, ..Default::default() }))
}

// ── background ─────────────────────────────────────────────────────────────────────────────────

fn read_background(v: &Value, version: u32, shapes: &Shapes) -> Option<Background> {
    let mut d = v.as_dict()?.clone();
    let (shape_list, anchors) = (shapes.take)(&mut d, version)?;
    let c = take_content(&mut d, version);
    Some(Background {
        shapes: shape_list,
        anchors,
        guides: c.guides,
        hints: c.hints,
        annotations: c.annotations,
        image: c.image,
        extra: into_extra(d),
    })
}

fn write_background(b: &Background, version: u32, shapes: &Shapes, at: &str) -> Result<Value> {
    let mut e = Vec::new();
    (shapes.push)(&mut e, &b.shapes, &b.anchors, at, version)?;
    let c = Content { guides: b.guides.clone(), hints: b.hints.clone(), annotations: b.annotations.clone(), image: b.image.clone() };
    push_content(&mut e, c, version, at)?;
    Ok(Value::Dict((shapes.finish)(e, &b.extra)))
}

// ── the layer ──────────────────────────────────────────────────────────────────────────────────

/// The layer keys a version 2 file names metrics keys with, in [`MetricsKeys::all`] order.
const METRIC_KEYS_V2: [Option<&str>; 7] = [Some("leftMetricsKey"), Some("rightMetricsKey"), Some("widthMetricsKey"), None, None, None, None];

fn metric_keys(version: u32) -> [Option<&'static str>; 7] {
    if version == 2 { METRIC_KEYS_V2 } else { crate::glyph::METRIC_KEYS }
}

/// Version 2's user data key for the smart-glyph poles.
const PART_SELECTION: &str = "PartSelection";

/// The user data with the poles under [`PART_SELECTION`].
fn user_data_with_poles(rest: &Dict, poles: &[SmartPole]) -> Dict {
    let mut d = rest.clone();
    insert_sorted(&mut d, PART_SELECTION, write_poles(poles));
    d
}

/// Puts an entry where a sorted dictionary has it.
fn insert_sorted(d: &mut Dict, key: &str, value: Value) {
    let at = d.entries.iter().position(|(k, _)| k.as_str().as_bytes() > key.as_bytes()).unwrap_or(d.entries.len());
    d.insert_at(at, key, value);
}

/// The user data as a version 2 file has it: with the poles, with the layer's own name when `in_file` stands for it, and
/// without the mark of a background on a layer with a status, where it says nothing. A reader of this version goes by the
/// mark before the name.
fn v2_user_data(info: &LayerInfo, in_file: Option<&str>) -> Dict {
    let mut d = info.user_data.0.clone();
    if has_attr_keys(&info.attrs) {
        without_mark(&mut d);
    }
    if let Some(in_file) = in_file {
        // A layer without a name of its own keeps none.
        let name = info.name.as_deref().unwrap_or_default();
        d.entries.retain(|(k, _)| k.as_str() != LAYER_NAME);
        let entries = vec![("name".into(), string(name)), ("nameInFile".into(), string(in_file))];
        insert_sorted(&mut d, LAYER_NAME, Value::Dict(Dict { entries, layout: Layout::Multiline, ..Default::default() }));
    }
    if info.attrs.smart_poles.is_empty() { d } else { user_data_with_poles(&d, &info.attrs.smart_poles) }
}

/// Takes out what says that a layer is a background.
pub(crate) fn without_mark(d: &mut Dict) {
    if let Some(at) = d.entries.iter().position(|(k, _)| k.as_str() == DRAWING_LAYER) {
        d.remove_at(at);
    }
}

/// Takes the smart-glyph poles that are still in the layers' user data of a version 2 document, where
/// later versions do not look, into their field. The reader leaves them there when it would write them
/// another way or cannot read them. Returns a line for the layers with poles that cannot be read, which stay.
pub(crate) fn convert_poles(font: &mut Font) -> Option<String> {
    let kept = |l: &Layer| l.info.user_data.get(PART_SELECTION).is_some();
    let mut unread = 0usize;
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(kept)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        for l in g.layers.iter_mut().filter(|l| kept(l)) {
            // Poles set since are the layer's; the kept ones are what the file had.
            if l.info.attrs.smart_poles.is_empty() {
                let Some(poles) = l.info.user_data.get(PART_SELECTION).and_then(read_poles) else {
                    unread = unread.saturating_add(1);
                    continue;
                };
                l.info.attrs.smart_poles = poles;
            }
            l.info.user_data.0.entries.retain(|(k, _)| k.as_str() != PART_SELECTION);
        }
    }
    (unread > 0).then(|| {
        format!("smart-glyph layers whose place on the glyph's own axes could not be read, which are ordinary layers in later versions ({unread})")
    })
}

/// The layer's data, taken out of its dictionary.
pub(crate) fn take_layer_info(d: &mut Dict, version: u32, shapes: &Shapes) -> LayerInfo {
    let mut info = LayerInfo { name: take_text(d, "name", version), ..Default::default() };
    if version != 2 {
        info.attrs = take_same(d, "attr", version, |v| read_attrs(v, version), |a| write_attrs(a, &read_axes(a))).unwrap_or_default();
        info.attrs.smart_poles = take_same(d, "partSelection", version, read_poles, |p: &Vec<SmartPole>| Some(write_poles(p))).unwrap_or_default();
    }
    info.vert_width = take_same(d, "vertWidth", version, number, |v| num(*v, "vertWidth").ok());
    info.vert_origin = take_same(d, "vertOrigin", version, number, |v| num(*v, "vertOrigin").ok());
    let mut keys = [None, None, None, None, None, None, None];
    for (slot, key) in keys.iter_mut().zip(metric_keys(version)) {
        *slot = key.and_then(|k| take_text(d, k, version));
    }
    let [left, right, width, top, bottom, vert_width, vert_origin] = keys;
    info.metrics_keys = MetricsKeys { left, right, width, top, bottom, vert_width, vert_origin };
    info.color = take_same(d, "color", version, |v| crate::glyph::read_color(v, version), |c| Some(crate::glyph::write_color(c, version)));
    info.visible = take_flag(d, "visible", version);
    let c = take_content(d, version);
    (info.guides, info.hints, info.annotations, info.image) = (c.guides, c.hints, c.annotations, c.image);
    info.background =
        take_same(d, "background", version, |v| read_background(v, version, shapes), |b| write_background(b, version, shapes, "background").ok());
    info.user_data = crate::info::take_user_data(d);
    if version == 2 && !is_marked(&info.user_data) {
        info.attrs = info.name.as_deref().map(v2_attrs).unwrap_or_default();
    }
    take_layer_name(&mut info);
    if version == 2
        && let Some(poles) = info.user_data.get(PART_SELECTION).and_then(read_poles)
    {
        let mut rest = info.user_data.0.clone();
        rest.entries.retain(|(k, _)| k.as_str() != PART_SELECTION);
        let (written, source) = (Value::Dict(user_data_with_poles(&rest, &poles)), Value::Dict(info.user_data.0.clone()));
        let same = same_text(&written, &source, version);
        if same || crate::same_value(&written, &source) {
            if !same {
                crate::keep_layout(d, "userData", source);
            }
            info.attrs.smart_poles = poles;
            info.user_data.0 = rest;
        }
    }
    info
}

/// The layer's data as entries of its dictionary.
pub(crate) fn push_layer_info(e: &mut Vec<(Str, Value)>, info: &LayerInfo, axes: &[Axis], version: u32, shapes: &Shapes, at: &str) -> Result<()> {
    let in_file = if version == 2 { v2_name(info) } else { None };
    if let Some(n) = in_file.as_deref().or(info.name.as_deref()).filter(|n| !n.is_empty()) {
        e.push(("name".into(), string(n)));
    }
    if version != 2 {
        if has_attr_keys(&info.attrs) {
            e.push(("attr".into(), write_attrs(&info.attrs, axes).ok_or_else(|| bad(at, "a layer attribute is not a finite number"))?));
        }
        if !info.attrs.smart_poles.is_empty() {
            e.push(("partSelection".into(), write_poles(&info.attrs.smart_poles)));
        }
    }
    if let Some(v) = info.vert_width {
        e.push(("vertWidth".into(), num(v, at)?));
    }
    if let Some(v) = info.vert_origin {
        e.push(("vertOrigin".into(), num(v, at)?));
    }
    for (key, (_, value)) in metric_keys(version).into_iter().zip(info.metrics_keys.all()) {
        if let (Some(key), Some(v)) = (key, value.as_deref().filter(|v| !v.is_empty())) {
            e.push((key.into(), string(v)));
        }
    }
    if let Some(c) = &info.color {
        e.push(("color".into(), crate::glyph::write_color(c, version)));
    }
    if info.visible {
        e.push(("visible".into(), int(1)));
    }
    let c = Content { guides: info.guides.clone(), hints: info.hints.clone(), annotations: info.annotations.clone(), image: info.image.clone() };
    push_content(e, c, version, at)?;
    if let Some(b) = &info.background {
        e.push(("background".into(), write_background(b, version, shapes, at)?));
    }
    if version == 2 {
        crate::info::push_user_data(e, &UserData(v2_user_data(info, in_file.as_deref())));
    } else {
        crate::info::push_user_data(e, &info.user_data);
    }
    Ok(())
}

/// What a version cannot hold of the layers' data, one line each.
pub(crate) fn losses(glyphs: &[std::sync::Arc<glyphcraft_model::Glyph>], version: u32) -> Vec<String> {
    let layers = || glyphs.iter().flat_map(|g| g.layers.iter());
    let mut out = Vec::new();
    if version == 2 {
        let (mut places, mut ranges, mut others) = (0usize, 0usize, 0usize);
        for l in layers() {
            let in_file = v2_name(&l.info);
            let said = in_file.as_deref().or(l.info.name.as_deref()).map(v2_attrs).unwrap_or_default();
            let has = said_by_names(&l.info.attrs);
            places += usize::from(has.coordinates != said.coordinates);
            ranges += usize::from(has.axis_rules != said.axis_rules);
            let rest = LayerAttrs { coordinates: said.coordinates.clone(), axis_rules: said.axis_rules.clone(), ..has };
            others += usize::from(rest != said || !l.info.attrs.extra.is_empty());
        }
        if places > 0 {
            out.push(format!("intermediate layers whose place version 2 cannot say: styles no longer pass through them ({places})"));
        }
        if ranges > 0 {
            out.push(format!("alternate layers whose range version 2 cannot say: styles are drawn without them ({ranges})"));
        }
        if others > 0 {
            out.push(format!("layer attributes that the layers' names do not say ({others})"));
        }
        let keys = layers().filter(|l| l.info.metrics_keys.all().iter().skip(3).any(|(_, v)| v.is_some())).count();
        if keys > 0 {
            out.push(format!("the layers' top, bottom and vertical metrics keys ({keys})"));
        }
    }
    let foreign = layers()
        .filter(|l| {
            let bg = l.info.background.as_ref();
            l.info.hints.iter().chain(bg.into_iter().flat_map(|b| b.hints.iter())).any(|h| hint_value(h, version).is_none())
        })
        .count();
    if foreign > 0 {
        out.push(format!("hints read from another format ({foreign} {layers})", layers = glyphcraft_model::noun(foreign, "layer", "layers")));
    }
    if version < 4 {
        let n = layers().filter(|l| l.info.color.as_ref().is_some_and(crate::glyph::color_rounds)).count();
        if n > 0 {
            out.push(format!("the layers' colors, rounded to 8 bits ({n})"));
        }
        let dashes = layers().filter(|l| l.info.attrs.coordinates.values().any(Option::is_none)).count();
        if dashes > 0 && version == 3 {
            out.push(format!("intermediate-layer coordinates that use the master's value ({dashes})"));
        }
    }
    out
}

#[cfg(test)]
mod tests;
