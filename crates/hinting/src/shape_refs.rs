//! The shapes that stored hints name, in whatever form a file writes them.

use glyphcraft_model::Hint;
use glyphcraft_model::plist::{Num, Number, Str, Value};

/// The hint keys that hold node references: `(path, node)`, or `(path, node, path, node)` for an
/// intersection.
const NODE_REF_KEYS: [&str; 4] = ["origin", "target", "other1", "other2"];

/// Where the shape indices sit in a node reference of `len` numbers.
fn shape_slots(len: usize) -> &'static [usize] {
    match len {
        2 => &[0],
        4 => &[0, 2],
        _ => &[],
    }
}

/// The numbers of a node reference: a list (format version 3) or a `{a, b}` string (version 2).
fn ref_numbers(v: &Value) -> Option<Vec<usize>> {
    let index = |f: f64| (f.is_finite() && f >= 0.0 && f.fract() == 0.0 && f <= f64::from(u32::MAX)).then_some(f as usize);
    match v {
        Value::Array(a) if a.items.len() <= 4 => a.items.iter().map(|i| i.as_num().map(Num::as_f64).and_then(index)).collect(),
        Value::String(s) => {
            let inner = s.as_str().trim().strip_prefix('{')?.strip_suffix('}')?;
            let parts: Vec<&str> = inner.split(',').collect();
            if parts.len() > 4 {
                return None;
            }
            parts.iter().map(|p| p.trim().parse::<f64>().ok().and_then(index)).collect()
        }
        _ => None,
    }
}

/// The shape indices `hint` points at.
pub fn hint_shapes(hint: &Hint) -> Vec<usize> {
    let Some(d) = hint.value.as_dict() else { return Vec::new() };
    let mut out = Vec::new();
    for key in NODE_REF_KEYS {
        if let Some(nums) = d.get(key).and_then(ref_numbers) {
            out.extend(shape_slots(nums.len()).iter().filter_map(|&i| nums.get(i).copied()));
        }
    }
    out
}

/// `hint` with each shape index it points at replaced by what `map` gives; `None` when `map`
/// drops one of them. A hint without node references comes back unchanged.
pub fn move_hint_shapes(hint: &Hint, map: &impl Fn(usize) -> Option<usize>) -> Option<Hint> {
    let mut out = hint.clone();
    let Value::Dict(d) = &mut out.value else { return Some(out) };
    for key in NODE_REF_KEYS {
        let Some(v) = d.get_mut(key) else { continue };
        let Some(nums) = ref_numbers(v) else { continue };
        let mut new = nums.clone();
        for &slot in shape_slots(nums.len()) {
            if let Some(n) = new.get_mut(slot) {
                *n = map(*n)?;
            }
        }
        if new != nums {
            write_ref(v, &nums, &new);
        }
    }
    Some(out)
}

/// `hint` with its `origin`, a path and a node, replaced by what `map` gives; `None` when it has
/// no such origin, or when `map` drops it.
pub fn move_hint_origin(hint: &Hint, map: &impl Fn(usize, usize) -> Option<(usize, usize)>) -> Option<Hint> {
    let mut out = hint.clone();
    let Value::Dict(d) = &mut out.value else { return None };
    let v = d.get_mut("origin")?;
    let old = ref_numbers(v)?;
    let &[shape, node] = old.as_slice() else { return None };
    let (shape, node) = map(shape, node)?;
    write_ref(v, &old, &[shape, node]);
    Some(out)
}

/// Writes `new` into the node reference `v`, which held `old`, in its own syntax.
fn write_ref(v: &mut Value, old: &[usize], new: &[usize]) {
    let int = |n: usize| Value::Number(Number::int(i64::try_from(n).unwrap_or(i64::MAX)));
    match v {
        Value::Array(a) => {
            for ((slot, &was), &now) in a.items.iter_mut().zip(old).zip(new) {
                if was != now {
                    *slot = int(now);
                }
            }
        }
        Value::String(s) => {
            let parts: Vec<String> = new.iter().map(usize::to_string).collect();
            *s = Str::new(format!("{{{}}}", parts.join(", ")));
        }
        _ => {}
    }
}
