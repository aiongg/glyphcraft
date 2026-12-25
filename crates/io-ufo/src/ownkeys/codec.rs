//! The values of GlyphCraft's own lib keys ([`super`]) and the model data they stand for.
//!
//! Every function that reads a value is strict: a key it does not know, a value of another type, a
//! number that is not finite or a list longer than [`MAX_LIST`] gives `None`, and the caller leaves
//! the entry where it was. Dictionaries are written with their keys sorted, as fontTools writes
//! property lists, except where the order means something (kerning).

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_model::axes::design_value;
use glyphcraft_model::{
    AlignmentZone, Axis, AxisLabel, AxisRange, Extra, Family, Instance, KernFirst, LangName, Localized, MetricDef, MetricValue, NumberDef, Param,
    PerAxis, Property, PropertyValue, Settings, StemDef, StyleClass, StyleMapStated, UserData,
};
use glyphcraft_plist::{Array, Dict, Str, Value};

use crate::fontinfo::{self, number};
use crate::libkeys::sorted_keys;

/// The most entries of one list or dictionary that is read or written.
pub(super) const MAX_LIST: usize = 10_000;
/// The `.glyphs` reader's records of a file's layout, which are not data (`io-glyphs`,
/// `LAYOUT_KEY`).
const GLYPHS_LAYOUT: &str = "com.glyphcraft.glyphsLayout.";

// ── values ─────────────────────────────────────────────────────────────────────────────────────

/// A value as a lib holds it, for writing and for comparing: no spellings, sorted keys.
pub(super) fn canon(v: &Value) -> Value {
    sorted_keys(v.without_spellings())
}

pub(super) fn text(s: &str) -> Value {
    Value::String(Str::new(s))
}

pub(super) fn list(items: Vec<Value>) -> Value {
    Value::Array(Array { items, ..Default::default() })
}

pub(super) fn numbers(values: impl IntoIterator<Item = f64>) -> Value {
    list(values.into_iter().map(number).collect())
}

/// A dictionary under construction, its keys sorted.
#[derive(Default)]
pub(super) struct Fields(pub BTreeMap<&'static str, Value>);

impl Fields {
    pub(super) fn put(&mut self, key: &'static str, v: Value) {
        self.0.insert(key, v);
    }

    pub(super) fn opt(&mut self, key: &'static str, v: Option<Value>) {
        if let Some(v) = v {
            self.put(key, v);
        }
    }

    /// Writes `key` only when it is true.
    pub(super) fn flag(&mut self, key: &'static str, on: bool) {
        if on {
            self.put(key, Value::Bool(true));
        }
    }

    pub(super) fn value(self) -> Value {
        Value::Dict(Dict { entries: self.0.into_iter().map(|(k, v)| (Str::new(k), v)).collect(), ..Default::default() })
    }
}

pub(super) fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

pub(super) fn num(v: &Value) -> Option<f64> {
    v.as_num().map(|n| n.as_f64()).filter(|n| n.is_finite())
}

/// The value of `key` read by `read`: `Some(None)` when the dictionary does not have it, `None` when
/// it is not a value `read` takes.
pub(super) fn field<T>(d: &Dict, key: &str, read: impl Fn(&Value) -> Option<T>) -> Option<Option<T>> {
    match d.get(key) {
        None => Some(None),
        Some(v) => read(v).map(Some),
    }
}

pub(super) fn flag(d: &Dict, key: &str) -> Option<bool> {
    field(d, key, Value::as_bool).map(Option::unwrap_or_default)
}

/// `v` as a dictionary that has no key twice and none but `known`.
pub(super) fn dict_of<'a>(v: &'a Value, known: &[&str]) -> Option<&'a Dict> {
    let d = v.as_dict()?;
    let mut seen = HashSet::new();
    d.entries.iter().all(|(k, _)| known.contains(&k.as_str()) && seen.insert(k.as_str())).then_some(d)
}

/// The items of a list of at most [`MAX_LIST`], each read by `read`.
pub(super) fn items_of<T>(v: &Value, read: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    let a = v.as_array().filter(|a| a.items.len() <= MAX_LIST)?;
    a.items.iter().map(read).collect()
}

fn pair_of(v: &Value) -> Option<(f64, f64)> {
    match v.as_array()?.items.as_slice() {
        [a, b] => Some((num(a)?, num(b)?)),
        _ => None,
    }
}

// ── what the model keeps as written ────────────────────────────────────────────────────────────

/// The entries another format's reader or a newer GlyphCraft left on an object, and the mark of a
/// font information value written as it is; not the records of how a file was laid out.
pub(super) fn extra_value(x: &Extra) -> Option<Value> {
    let items: Vec<Value> = x
        .iter()
        .filter_map(|e| {
            let key = e.key.as_str();
            let family = match e.family {
                Family::Glyphs => "glyphs",
                Family::Native => "native",
                Family::Ufo if key == fontinfo::RAW => "ufo",
                _ => return None,
            };
            if key.starts_with(GLYPHS_LAYOUT) {
                return None;
            }
            let mut f = Fields::default();
            f.put("family", text(family));
            f.put("key", text(key));
            f.put("value", canon(&e.value));
            Some(f.value())
        })
        .collect();
    (!items.is_empty()).then(|| list(items))
}

pub(super) fn extra_of(v: &Value) -> Option<Extra> {
    let mut out = Extra::new();
    let entries = items_of(v, |v| {
        let d = dict_of(v, &["family", "key", "value"])?;
        let key = d.get("key")?.as_str()?.to_string();
        let family = match d.get("family")?.as_str()? {
            "glyphs" => Family::Glyphs,
            "native" => Family::Native,
            "ufo" if key == fontinfo::RAW => Family::Ufo,
            _ => return None,
        };
        Some((family, key, d.get("value")?.without_spellings()))
    })?;
    for (family, key, value) in entries {
        out.push(family, key, value);
    }
    Some(out)
}

pub(super) fn extra_field(d: &Dict) -> Option<Extra> {
    field(d, "extra", extra_of).map(Option::unwrap_or_default)
}

// ── named lists: parameters and properties ─────────────────────────────────────────────────────

/// An item of an ordered list whose items have names that may repeat.
pub(super) trait Item: Clone {
    fn name(&self) -> &str;
    /// Whether the files other tools read hold it (a switched-off parameter is only in our key).
    fn on(&self) -> bool;
    fn same(&self, other: &Self) -> bool;
    /// The entry of a list; without the value when the file says it elsewhere under this name.
    fn encode(&self, by_name: bool) -> Value;
    /// An entry, and whether it states the value.
    fn decode(v: &Value) -> Option<(Self, bool)>;
}

impl Item for Param {
    fn name(&self) -> &str {
        &self.name
    }

    fn on(&self) -> bool {
        !self.disabled
    }

    fn same(&self, other: &Self) -> bool {
        self.name == other.name
            && self.disabled == other.disabled
            && canon(&self.value) == canon(&other.value)
            && extra_value(&self.extra) == extra_value(&other.extra)
    }

    fn encode(&self, by_name: bool) -> Value {
        let mut f = Fields::default();
        f.put("name", text(&self.name));
        if !by_name {
            f.flag("disabled", self.disabled);
            f.opt("extra", extra_value(&self.extra));
            f.put("value", canon(&self.value));
        }
        f.value()
    }

    fn decode(v: &Value) -> Option<(Self, bool)> {
        let d = dict_of(v, &["disabled", "extra", "name", "value"])?;
        let value = d.get("value").map(Value::without_spellings);
        let stated = value.is_some();
        // An entry without a value stands for the file's own, which is switched on.
        if !stated && d.len() != 1 {
            return None;
        }
        let p = Param {
            name: d.get("name")?.as_str()?.to_string(),
            value: value.unwrap_or_else(|| text("")),
            disabled: flag(d, "disabled")?,
            extra: extra_field(d)?,
        };
        Some((p, stated))
    }
}

fn localized_value(l: &Localized) -> Value {
    let mut f = Fields::default();
    f.opt("extra", extra_value(&l.extra));
    f.put("language", text(&l.language));
    f.put("value", text(&l.value));
    f.value()
}

fn localized_of(v: &Value) -> Option<Localized> {
    let d = dict_of(v, &["extra", "language", "value"])?;
    Some(Localized { language: string(d.get("language")?)?, value: string(d.get("value")?)?, extra: extra_field(d)? })
}

pub(super) fn labels_value(labels: &[Localized]) -> Value {
    list(labels.iter().map(localized_value).collect())
}

pub(super) fn labels_of(v: &Value) -> Option<Vec<Localized>> {
    items_of(v, localized_of)
}

impl Item for Property {
    fn name(&self) -> &str {
        &self.key
    }

    fn on(&self) -> bool {
        true
    }

    fn same(&self, other: &Self) -> bool {
        self.encode(false) == other.encode(false)
    }

    fn encode(&self, by_name: bool) -> Value {
        let mut f = Fields::default();
        f.put("key", text(&self.key));
        if !by_name {
            f.opt("extra", extra_value(&self.extra));
            match &self.value {
                PropertyValue::Single(s) => f.put("value", text(s)),
                PropertyValue::Localized(l) => f.put("values", labels_value(l)),
            }
        }
        f.value()
    }

    fn decode(v: &Value) -> Option<(Self, bool)> {
        let d = dict_of(v, &["extra", "key", "value", "values"])?;
        let value = match (d.get("value"), d.get("values")) {
            (Some(v), None) => Some(PropertyValue::Single(string(v)?)),
            (None, Some(v)) => Some(PropertyValue::Localized(labels_of(v)?)),
            (None, None) if d.len() == 1 => None,
            _ => return None,
        };
        let stated = value.is_some();
        let p =
            Property { key: string(d.get("key")?)?, value: value.unwrap_or_else(|| PropertyValue::Single(String::new())), extra: extra_field(d)? };
        Some((p, stated))
    }
}

/// The items a file states, by name; `None` for a name it states more than once.
fn by_name<T: Item>(items: &[T]) -> HashMap<&str, Option<&T>> {
    let mut out: HashMap<&str, Option<&T>> = HashMap::new();
    for i in items.iter().filter(|i| i.on()) {
        out.entry(i.name()).and_modify(|slot| *slot = None).or_insert(Some(i));
    }
    out
}

/// Whether two lists hold the same items in the same order; for the names in `elsewhere`, whose
/// value another part of the file holds, any value.
pub(super) fn same_list<T: Item>(a: &[T], b: &[T], elsewhere: &[&str]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b) || a.name() == b.name() && a.on() && b.on() && elsewhere.contains(&a.name()))
}

/// The list as an entry of ours, given what the reader makes of the file without it; `None` when it
/// is longer than [`MAX_LIST`].
pub(super) fn list_value<T: Item>(ours: &[T], visible: &[T], elsewhere: &[&str]) -> Option<Value> {
    if ours.len() > MAX_LIST {
        return None;
    }
    let (mine, theirs) = (by_name(ours), by_name(visible));
    let stated = |i: &T| {
        i.on()
            && mine.get(i.name()).is_some_and(Option::is_some)
            && theirs.get(i.name()).copied().flatten().is_some_and(|v| v.same(i) || elsewhere.contains(&i.name()))
    };
    Some(list(ours.iter().map(|i| i.encode(stated(i))).collect()))
}

/// The list an entry of ours stands for. An item without a value takes the file's; one the file no
/// longer has was taken out by another tool.
pub(super) fn list_of<T: Item>(v: &Value, visible: &[T]) -> Option<Vec<T>> {
    let theirs = by_name(visible);
    let items = items_of(v, T::decode)?;
    Some(
        items
            .into_iter()
            .filter_map(|(item, stated)| if stated { Some(item) } else { theirs.get(item.name()).copied().flatten().cloned() })
            .collect(),
    )
}

/// The names whose items differ between what our data gives a file (`base`) and what the file says
/// (`theirs`): another tool changed them.
pub(super) fn changed_names<T: Item>(base: &[T], theirs: &[T], elsewhere: &[&str]) -> Vec<String> {
    fn grouped<T: Item>(items: &[T]) -> HashMap<&str, Vec<&T>> {
        let mut out: HashMap<&str, Vec<&T>> = HashMap::new();
        for i in items {
            out.entry(i.name()).or_default().push(i);
        }
        out
    }
    let (b, t) = (grouped(base), grouped(theirs));
    let mut seen = HashSet::new();
    let names = theirs.iter().chain(base).map(T::name).filter(|n| seen.insert(*n));
    let same = |n: &str| match (b.get(n), t.get(n)) {
        (Some(x), Some(y)) => elsewhere.contains(&n) || x.len() == y.len() && x.iter().zip(y).all(|(x, y)| x.same(y)),
        _ => false,
    };
    names.filter(|n| !same(n)).map(str::to_string).collect()
}

/// Puts the file's items called `name` in the place of ours that are switched on.
pub(super) fn take_theirs<T: Item>(ours: &mut Vec<T>, theirs: &[T], name: &str) {
    let mine = |i: &T| i.on() && i.name() == name;
    let at = ours.iter().position(mine);
    ours.retain(|i| !mine(i));
    let at = at.unwrap_or(ours.len()).min(ours.len());
    for (n, i) in theirs.iter().filter(|i| i.name() == name).enumerate() {
        ours.insert((at + n).min(ours.len()), i.clone());
    }
}

// ── settings ───────────────────────────────────────────────────────────────────────────────────

/// Every setting that is stated.
pub(super) fn settings_fields(s: &Settings) -> Fields {
    let mut f = Fields::default();
    let on = |b: Option<bool>| b.map(Value::Bool);
    f.opt("disablesAutomaticAlignment", on(s.disables_automatic_alignment));
    f.opt("disablesNiceNames", on(s.disables_nice_names));
    f.opt("extra", extra_value(&s.extra));
    f.opt("fontType", s.font_type.as_deref().map(text));
    f.opt("gridLength", s.grid_length.map(number));
    f.opt("gridSubDivision", s.grid_sub_division.map(number));
    f.opt("keepAlternatesTogether", on(s.keep_alternates_together));
    f.opt("keyboardIncrement", s.keyboard_increment.map(number));
    f.opt("keyboardIncrementBig", s.keyboard_increment_big.map(number));
    f.opt("keyboardIncrementHuge", s.keyboard_increment_huge.map(number));
    f.opt("previewRemoveOverlap", on(s.preview_remove_overlap));
    f.opt("snapToObjects", on(s.snap_to_objects));
    f
}

/// Takes one setting; `false` when it is not one. A setting the file states elsewhere stays.
pub(super) fn set_setting(s: &mut Settings, key: &str, v: &Value) -> bool {
    fn keep<T>(slot: &mut Option<T>, v: Option<T>) -> bool {
        let ok = v.is_some();
        if slot.is_none() {
            *slot = v;
        }
        ok
    }
    match key {
        "disablesAutomaticAlignment" => keep(&mut s.disables_automatic_alignment, v.as_bool()),
        "disablesNiceNames" => keep(&mut s.disables_nice_names, v.as_bool()),
        "extra" => extra_of(v).map(|x| s.extra = x).is_some(),
        "fontType" => keep(&mut s.font_type, string(v)),
        "gridLength" => keep(&mut s.grid_length, num(v)),
        "gridSubDivision" => keep(&mut s.grid_sub_division, num(v)),
        "keepAlternatesTogether" => keep(&mut s.keep_alternates_together, v.as_bool()),
        "keyboardIncrement" => keep(&mut s.keyboard_increment, num(v)),
        "keyboardIncrementBig" => keep(&mut s.keyboard_increment_big, num(v)),
        "keyboardIncrementHuge" => keep(&mut s.keyboard_increment_huge, num(v)),
        "previewRemoveOverlap" => keep(&mut s.preview_remove_overlap, v.as_bool()),
        "snapToObjects" => keep(&mut s.snap_to_objects, v.as_bool()),
        _ => false,
    }
}

// ── metrics, zones, stems and numbers ──────────────────────────────────────────────────────────

/// A font-level definition with one master's value: a metric, a stem or a number.
pub(super) trait Def: Clone + Default {
    type Value: Copy + Default + PartialEq;
    fn fields(&self) -> Fields;
    fn of(d: &Dict) -> Option<Self>;
    fn value(v: &Self::Value) -> Value;
    fn value_of(v: &Value) -> Option<Self::Value>;
    const KEYS: &'static [&'static str];

    fn same(&self, other: &Self) -> bool {
        self.fields().0 == other.fields().0
    }
}

/// [`MetricDef`] has no default of its own.
#[derive(Clone)]
pub(super) struct Metric(pub MetricDef);

impl Default for Metric {
    fn default() -> Self {
        Metric(MetricDef::new(""))
    }
}

impl Def for Metric {
    type Value = MetricValue;
    const KEYS: &'static [&'static str] = &["extra", "filter", "name", "type", "value"];

    fn fields(&self) -> Fields {
        let mut f = Fields::default();
        f.opt("extra", extra_value(&self.0.extra));
        f.opt("filter", self.0.filter.as_deref().map(text));
        f.opt("name", self.0.name.as_deref().map(text));
        f.put("type", text(&self.0.kind));
        f
    }

    fn of(d: &Dict) -> Option<Self> {
        Some(Metric(MetricDef {
            kind: string(d.get("type")?)?,
            name: field(d, "name", string)?,
            filter: field(d, "filter", string)?,
            extra: extra_field(d)?,
            id: Default::default(),
        }))
    }

    fn value(v: &MetricValue) -> Value {
        numbers([v.pos, v.over])
    }

    fn value_of(v: &Value) -> Option<MetricValue> {
        pair_of(v).map(|(pos, over)| MetricValue { pos, over })
    }
}

impl Def for StemDef {
    type Value = f64;
    const KEYS: &'static [&'static str] = &["extra", "filter", "horizontal", "name", "value"];

    fn fields(&self) -> Fields {
        let mut f = Fields::default();
        f.opt("extra", extra_value(&self.extra));
        f.opt("filter", self.filter.as_deref().map(text));
        f.flag("horizontal", self.horizontal);
        f.opt("name", (!self.name.is_empty()).then(|| text(&self.name)));
        f
    }

    fn of(d: &Dict) -> Option<Self> {
        Some(StemDef {
            name: field(d, "name", string)?.unwrap_or_default(),
            horizontal: flag(d, "horizontal")?,
            filter: field(d, "filter", string)?,
            extra: extra_field(d)?,
            id: Default::default(),
        })
    }

    fn value(v: &f64) -> Value {
        number(*v)
    }

    fn value_of(v: &Value) -> Option<f64> {
        num(v)
    }
}

impl Def for NumberDef {
    type Value = f64;
    const KEYS: &'static [&'static str] = &["extra", "name", "value"];

    fn fields(&self) -> Fields {
        let mut f = Fields::default();
        f.opt("extra", extra_value(&self.extra));
        f.put("name", text(&self.name));
        f
    }

    fn of(d: &Dict) -> Option<Self> {
        Some(NumberDef { name: string(d.get("name")?)?, extra: extra_field(d)?, id: Default::default() })
    }

    fn value(v: &f64) -> Value {
        number(*v)
    }

    fn value_of(v: &Value) -> Option<f64> {
        num(v)
    }
}

pub(super) fn same_defs<T: Def>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b))
}

/// The definitions, each with the master's value; those after the master's last value have none.
/// `None` when there are more than [`MAX_LIST`].
pub(super) fn defs_value<T: Def>(defs: &[T], values: &[T::Value]) -> Option<Value> {
    if defs.len() > MAX_LIST {
        return None;
    }
    let item = |(i, d): (usize, &T)| {
        let mut f = d.fields();
        f.opt("value", values.get(i).map(T::value));
        f.value()
    };
    Some(list(defs.iter().enumerate().map(item).collect()))
}

/// The definitions of an entry and the master's values, which have no gaps.
pub(super) fn defs_of<T: Def>(v: &Value) -> Option<(Vec<T>, Vec<T::Value>)> {
    let items = items_of(v, |v| {
        let d = dict_of(v, T::KEYS)?;
        Some((T::of(d)?, field(d, "value", T::value_of)?))
    })?;
    let stated = items.iter().take_while(|(_, v)| v.is_some()).count();
    if items.iter().skip(stated).any(|(_, v)| v.is_some()) {
        return None;
    }
    let values = items.iter().filter_map(|(_, v)| *v).collect();
    Some((items.into_iter().map(|(d, _)| d).collect(), values))
}

/// The values of a master whose entry lists `own` for the font's definitions `defs`: by place where
/// the two lists are the same, else each from the first unused definition that is the same.
pub(super) fn values_for<T: Def>(defs: &[T], own: &[T], values: &[T::Value]) -> Vec<T::Value> {
    if same_defs(defs, own) {
        return values.to_vec();
    }
    let mut used = vec![false; own.len()];
    let mut out: Vec<Option<T::Value>> = Vec::with_capacity(defs.len());
    for d in defs {
        let at = own.iter().zip(&used).position(|(o, used)| !*used && o.same(d));
        if let Some(slot) = at.and_then(|i| used.get_mut(i)) {
            *slot = true;
        }
        out.push(at.and_then(|i| values.get(i)).copied());
    }
    let stated = out.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    out.into_iter().take(stated).map(Option::unwrap_or_default).collect()
}

pub(super) fn zones_value(zones: &[AlignmentZone]) -> Option<Value> {
    (zones.len() <= MAX_LIST).then(|| list(zones.iter().map(|z| numbers([z.pos, z.size])).collect()))
}

pub(super) fn zones_of(v: &Value) -> Option<Vec<AlignmentZone>> {
    items_of(v, |v| pair_of(v).map(|(pos, size)| AlignmentZone { pos, size }))
}

// ── kerning ────────────────────────────────────────────────────────────────────────────────────

/// Pairs as `kerning.plist` has them: first side → second side → value, in the model's order.
pub(super) fn pairs_value(firsts: &[KernFirst]) -> Value {
    let seconds = |f: &KernFirst| {
        let entries = f.seconds.iter().map(|(s, v)| (Str::new(s.as_str()), number(*v))).collect();
        Value::Dict(Dict { entries, ..Default::default() })
    };
    Value::Dict(Dict { entries: firsts.iter().map(|f| (Str::new(f.first.as_str()), seconds(f))).collect(), ..Default::default() })
}

pub(super) fn pairs_of(v: &Value) -> Option<Vec<KernFirst>> {
    v.as_dict()?
        .entries
        .iter()
        .map(|(first, seconds)| {
            let seconds = seconds.as_dict()?.entries.iter().map(|(s, v)| Some((s.as_str().to_string(), num(v)?))).collect::<Option<Vec<_>>>()?;
            Some(KernFirst { first: first.as_str().to_string(), seconds })
        })
        .collect()
}

// ── axes and instances ─────────────────────────────────────────────────────────────────────────

fn names_value(names: &[LangName]) -> Option<Value> {
    let item = |n: &LangName| {
        let mut f = Fields::default();
        f.put("language", text(&n.language));
        f.put("name", text(&n.name));
        f.value()
    };
    (!names.is_empty()).then(|| list(names.iter().map(item).collect()))
}

fn names_of(v: &Value) -> Option<Vec<LangName>> {
    items_of(v, |v| {
        let d = dict_of(v, &["language", "name"])?;
        Some(LangName { language: string(d.get("language")?)?, name: string(d.get("name")?)? })
    })
}

fn label_value(l: &AxisLabel) -> Value {
    let mut f = Fields::default();
    f.flag("elidable", l.elidable);
    f.opt("linkedUserValue", l.linked_user_value.map(number));
    f.put("name", text(&l.name));
    f.opt("names", names_value(&l.names));
    f.flag("olderSibling", l.older_sibling);
    f.opt("userMaximum", l.user_maximum.map(number));
    f.opt("userMinimum", l.user_minimum.map(number));
    f.put("userValue", number(l.user_value));
    f.value()
}

fn label_of(v: &Value) -> Option<AxisLabel> {
    let d = dict_of(v, &["elidable", "linkedUserValue", "name", "names", "olderSibling", "userMaximum", "userMinimum", "userValue"])?;
    Some(AxisLabel {
        name: string(d.get("name")?)?,
        user_value: num(d.get("userValue")?)?,
        user_minimum: field(d, "userMinimum", num)?,
        user_maximum: field(d, "userMaximum", num)?,
        linked_user_value: field(d, "linkedUserValue", num)?,
        elidable: flag(d, "elidable")?,
        older_sibling: flag(d, "olderSibling")?,
        names: field(d, "names", names_of)?.unwrap_or_default(),
    })
}

/// The axes, for a UFO of its own.
pub(super) fn axes_value(axes: &[Axis]) -> Option<Value> {
    let item = |a: &Axis| {
        let mut f = Fields::default();
        f.opt("extra", extra_value(&a.extra));
        f.flag("hidden", a.hidden);
        f.opt("labelNames", names_value(&a.label_names));
        f.opt("labels", (!a.labels.is_empty()).then(|| list(a.labels.iter().map(label_value).collect())));
        f.put("name", text(&a.name));
        f.opt("ordering", a.ordering.map(|o| number(f64::from(o))));
        f.opt("range", a.range.map(|r| numbers([r.minimum, r.default, r.maximum])));
        f.put("tag", text(&a.tag));
        f.opt("values", (!a.values.is_empty()).then(|| numbers(a.values.iter().copied())));
        f.value()
    };
    (axes.len() <= MAX_LIST).then(|| list(axes.iter().map(item).collect()))
}

fn ordering_of(v: &Value) -> Option<u32> {
    let n = num(v).filter(|n| n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(n))?;
    // In range and whole, so the conversion is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(n as u32)
}

pub(super) fn axes_of(v: &Value) -> Option<Vec<Axis>> {
    items_of(v, |v| {
        let d = dict_of(v, &["extra", "hidden", "labelNames", "labels", "name", "ordering", "range", "tag", "values"])?;
        let range = field(d, "range", |v| match items_of(v, num)?.as_slice() {
            [minimum, default, maximum] => Some(AxisRange { minimum: *minimum, default: *default, maximum: *maximum }),
            _ => None,
        })?;
        Some(Axis {
            name: string(d.get("name")?)?,
            tag: string(d.get("tag")?)?,
            hidden: flag(d, "hidden")?,
            range,
            values: field(d, "values", |v| items_of(v, num))?.unwrap_or_default(),
            label_names: field(d, "labelNames", names_of)?.unwrap_or_default(),
            labels: field(d, "labels", |v| items_of(v, label_of))?.unwrap_or_default(),
            ordering: field(d, "ordering", ordering_of)?,
            extra: extra_field(d)?,
            ..Axis::default()
        })
    })
}

/// A location with a value for each of `axes` axes: the format's default where it has none.
pub(super) fn location_value(location: &[f64], axes: usize) -> Value {
    numbers(location.iter().copied().chain((location.len()..axes).map(|i| design_value(location, i))))
}

pub(super) fn location_of(v: &Value) -> Option<Vec<f64>> {
    items_of(v, num)
}

/// The keys of an instance entry that hold lists of their own, and its place in the document.
pub(super) const INSTANCE_PARAMS: &str = "customParameters";
pub(super) const INSTANCE_PROPERTIES: &str = "properties";
pub(super) const INSTANCE_ORDER: &str = "order";

/// Every field of an instance but its parameters and properties; `false` stands for one that is
/// not set. Its location, in the order of `axes`, has a value for each of them if it is to be `whole`.
pub(super) fn instance_fields(i: &Instance, axes: &[Axis], whole: bool) -> Fields {
    let mut f = Fields::default();
    let unset = || Value::Bool(false);
    let class = |c: &Option<StyleClass>| match c {
        Some(StyleClass::Number(n)) => number(*n),
        Some(StyleClass::Name(n)) => text(n),
        None => unset(),
    };
    let optional = |t: &Option<String>| t.as_deref().map_or_else(unset, text);
    f.put("exports", Value::Bool(i.exports));
    f.put("extra", extra_value(&i.extra).unwrap_or_else(|| list(Vec::new())));
    f.put("id", optional(&i.id));
    let weights = i.interpolation.iter().map(|(m, w)| (Str::new(m.as_str()), number(*w))).collect();
    // A lib keeps them sorted by master.
    f.put("interpolation", canon(&Value::Dict(Dict { entries: weights, ..Default::default() })));
    f.put("isBold", Value::Bool(i.is_bold));
    f.put("isItalic", Value::Bool(i.is_italic));
    f.put("linkStyle", optional(&i.link_style));
    f.put("location", location_value(&i.location.in_order(axes), if whole { axes.len() } else { 0 }));
    f.put("manualInterpolation", Value::Bool(i.manual_interpolation));
    f.put("name", text(&i.name));
    f.put("styleMapStated", i.style_map_stated.map_or_else(unset, |s| list(vec![Value::Bool(s.family), Value::Bool(s.style)])));
    f.put("type", optional(&i.kind));
    f.put("userData", Value::Dict(i.user_data.0.clone()).without_spellings());
    f.put("visible", Value::Bool(i.visible));
    f.put("weightClass", class(&i.weight_class));
    f.put("widthClass", class(&i.width_class));
    f
}

/// Takes one of [`instance_fields`]; `false` when it is not one.
pub(super) fn set_instance_field(i: &mut Instance, key: &str, v: &Value) -> bool {
    let unset = v.as_bool() == Some(false);
    let class = |v: &Value| match v {
        Value::Number(_) => num(v).map(StyleClass::Number),
        Value::String(s) => Some(StyleClass::Name(s.as_str().to_string())),
        _ => None,
    };
    fn optional<T>(slot: &mut Option<T>, unset: bool, v: Option<T>) -> bool {
        let ok = unset || v.is_some();
        if ok {
            *slot = v;
        }
        ok
    }
    fn plain<T>(slot: &mut T, v: Option<T>) -> bool {
        v.map(|v| *slot = v).is_some()
    }
    match key {
        "exports" => plain(&mut i.exports, v.as_bool()),
        "extra" => plain(&mut i.extra, extra_of(v)),
        "id" => optional(&mut i.id, unset, string(v)),
        "interpolation" => {
            let weights = v.as_dict().filter(|d| d.len() <= MAX_LIST);
            plain(&mut i.interpolation, weights.and_then(|d| d.entries.iter().map(|(k, v)| Some((k.as_str().to_string(), num(v)?))).collect()))
        }
        "isBold" => plain(&mut i.is_bold, v.as_bool()),
        "isItalic" => plain(&mut i.is_italic, v.as_bool()),
        "linkStyle" => optional(&mut i.link_style, unset, string(v)),
        "location" => plain(&mut i.location, location_of(v).map(PerAxis::as_read)),
        "manualInterpolation" => plain(&mut i.manual_interpolation, v.as_bool()),
        "name" => plain(&mut i.name, string(v)),
        "styleMapStated" => {
            let stated = match v.as_array().map(|a| a.items.as_slice()) {
                Some([Value::Bool(family), Value::Bool(style)]) => Some(StyleMapStated { family: *family, style: *style }),
                _ => None,
            };
            optional(&mut i.style_map_stated, unset, stated)
        }
        "type" => optional(&mut i.kind, unset, string(v)),
        "userData" => plain(&mut i.user_data, v.as_dict().map(|d| UserData(d.clone()))),
        "visible" => plain(&mut i.visible, v.as_bool()),
        "weightClass" => optional(&mut i.weight_class, unset, class(v)),
        "widthClass" => optional(&mut i.width_class, unset, class(v)),
        _ => false,
    }
}
