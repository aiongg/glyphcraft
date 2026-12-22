//! Decoded values of a table and how they are compared: texts, and numbers with their deltas by
//! variation region, whatever way the item variation store groups them.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use skrifa::MetadataProvider;
use skrifa::raw::FontRef;
use skrifa::raw::tables::variations::ItemVariationStore;
use skrifa::raw::types::GlyphId;

use crate::Difference;
use crate::compare::MAX_KEPT;

/// Most axes named in a region.
const MAX_AXES: usize = 64;
/// Most regions of one number listed in a difference.
const MAX_LISTED: usize = 8;

/// The glyphs both fonts have: name, id in ours, id in theirs.
pub(crate) type Common = [(String, GlyphId, GlyphId)];

/// The differences of one comparison: one more than [`MAX_KEPT`] at most, which says that some
/// were left out, so the table does not pass as allowed.
#[derive(Default)]
pub(crate) struct Found(pub Vec<Difference>);

impl Found {
    pub fn push(&mut self, key: String, ours: String, theirs: String) {
        if self.0.len() <= MAX_KEPT {
            self.0.push(Difference { key, ours, theirs });
        }
    }

    /// Adds a difference where the two values are not the same.
    pub fn values(&mut self, key: impl FnOnce() -> String, a: Option<&Value>, b: Option<&Value>) {
        if a != b {
            let (ours, theirs) = Value::texts(a, b);
            self.push(key(), ours, theirs);
        }
    }

    /// Every key of either map whose values are not the same.
    pub fn maps(&mut self, a: &BTreeMap<String, Value>, b: &BTreeMap<String, Value>) {
        let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for k in keys {
            self.values(|| k.clone(), a.get(k), b.get(k));
        }
    }
}

/// A number and what each variation region adds to it; regions that add nothing are left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Varied {
    pub value: f64,
    pub deltas: BTreeMap<Rc<str>, f64>,
}

impl Varied {
    pub fn fixed(value: f64) -> Self {
        Varied { value, deltas: BTreeMap::new() }
    }

    /// Adds `delta` in `region`.
    pub fn vary(&mut self, region: &Rc<str>, delta: f64) {
        if delta == 0.0 {
            return;
        }
        let sum = self.deltas.entry(region.clone()).or_default();
        *sum += delta;
        if *sum == 0.0 {
            self.deltas.remove(region);
        }
    }

    /// Adds `other`, value and deltas.
    pub fn add(&mut self, other: &Varied) {
        self.value += other.value;
        for (region, delta) in &other.deltas {
            self.vary(region, *delta);
        }
    }

    /// The number as text, beside `other`: with many regions, the ones that differ.
    fn text(&self, other: Option<&Varied>) -> String {
        if self.deltas.is_empty() {
            return number(self.value);
        }
        let all = self.deltas.len() <= MAX_LISTED;
        let mut shown = self.deltas.iter().filter(|(r, d)| all || other.is_none_or(|o| o.deltas.get(*r) != Some(*d)));
        let mut parts: Vec<String> =
            shown.by_ref().take(MAX_LISTED).map(|(r, d)| format!("{r}: {}{}", if *d > 0.0 { "+" } else { "" }, number(*d))).collect();
        if shown.next().is_some() || !all {
            parts.push(format!("… of {} regions", self.deltas.len()));
        }
        format!("{} ({})", number(self.value), parts.join("; "))
    }
}

/// The shortest text that reads back as `v`.
pub(crate) fn number(v: f64) -> String {
    // No minus sign on zero.
    if v == 0.0 { "0".into() } else { v.to_string() }
}

/// A decoded value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Text(String),
    Numbers(Vec<Varied>),
}

impl Value {
    pub fn text(s: impl Into<String>) -> Self {
        Value::Text(s.into())
    }

    /// Both values as a report prints them.
    pub fn texts(a: Option<&Value>, b: Option<&Value>) -> (String, String) {
        (Value::show(a, b), Value::show(b, a))
    }

    fn show(v: Option<&Value>, beside: Option<&Value>) -> String {
        match v {
            None => "absent".into(),
            Some(Value::Text(t)) => t.clone(),
            Some(Value::Numbers(n)) if n.is_empty() => "none".into(),
            Some(Value::Numbers(n)) => {
                let other = if let Some(Value::Numbers(o)) = beside { o.as_slice() } else { &[] };
                n.iter().enumerate().map(|(i, v)| v.text(other.get(i))).collect::<Vec<_>>().join(" ")
            }
        }
    }
}

/// The font's axis tags, in `fvar` order.
pub(crate) fn axis_tags(font: &FontRef) -> Vec<String> {
    font.axes().iter().take(MAX_AXES).map(|a| a.tag().to_string().trim_end().to_string()).collect()
}

/// Each region of `store` as text, such as `wght 0..1..1`; an axis whose peak is 0 has no part.
pub(crate) fn region_names(store: &ItemVariationStore, axes: &[String]) -> Result<Vec<Rc<str>>, String> {
    let list = store.variation_region_list().map_err(|e| format!("the variation regions: {e}"))?;
    let mut out = Vec::new();
    for region in list.variation_regions().iter() {
        let region = region.map_err(|e| format!("a variation region: {e}"))?;
        let parts: Vec<String> = region
            .region_axes()
            .iter()
            .take(MAX_AXES)
            .enumerate()
            .filter(|(_, c)| c.peak_coord().to_bits() != 0)
            .map(|(i, c)| {
                let tag = axes.get(i).cloned().unwrap_or_else(|| format!("axis {i}"));
                let at = |v: f32| number(f64::from(v));
                format!("{tag} {}..{}..{}", at(c.start_coord().to_f32()), at(c.peak_coord().to_f32()), at(c.end_coord().to_f32()))
            })
            .collect();
        out.push(Rc::from(if parts.is_empty() { "everywhere".to_string() } else { parts.join(", ") }));
    }
    Ok(out)
}
