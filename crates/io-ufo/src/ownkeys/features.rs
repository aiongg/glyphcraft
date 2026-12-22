//! The feature data `features.fea` has no place for: the notes of prefixes and classes, labels that
//! make no name record, a code or note text the comment markers do not give back, and the keys the
//! model keeps as written.
//!
//! The entry lists only the snippets the text does not give back, each with its `index` and `name`
//! and the fields that differ. When the text does not split back into the same snippets at all, it
//! lists every snippet with all its fields (`whole`).

use glyphcraft_model::{Features, Snippet, feature_text};
use glyphcraft_plist::{Dict, Value};

use super::codec::{Fields, MAX_LIST, extra_of, extra_value, items_of, labels_of, labels_value, list, num, string, text};
use crate::fontinfo::number;

const LISTS: [&str; 3] = ["prefixes", "classes", "features"];

fn lists(f: &Features) -> [&Vec<Snippet>; 3] {
    [&f.prefixes, &f.classes, &f.features]
}

/// Every field of a snippet but its name.
fn fields(s: &Snippet) -> Fields {
    let mut f = Fields::default();
    f.put("automatic", Value::Bool(s.automatic));
    f.put("code", text(&s.code));
    f.put("disabled", Value::Bool(s.disabled));
    f.put("extra", extra_value(&s.extra).unwrap_or_else(|| list(Vec::new())));
    f.put("fileName", s.file_name.as_deref().map_or(Value::Bool(false), text));
    f.put("labels", labels_value(&s.labels));
    f.put("notes", text(&s.notes));
    f
}

/// Takes one of [`fields`]; `None` when it is not one.
fn set(s: &mut Snippet, key: &str, v: &Value) -> Option<()> {
    match key {
        "automatic" => s.automatic = v.as_bool()?,
        "code" => s.code = string(v)?,
        "disabled" => s.disabled = v.as_bool()?,
        "extra" => s.extra = extra_of(v)?,
        "fileName" => s.file_name = if v.as_bool() == Some(false) { None } else { Some(string(v)?) },
        "labels" => s.labels = labels_of(v)?,
        "notes" => s.notes = string(v)?,
        _ => return None,
    }
    Some(())
}

/// What a snippet has that `visible` does not say; `None` when that is nothing.
fn differing(s: &Snippet, visible: &Snippet) -> Option<Fields> {
    let (mut mine, theirs) = (fields(s), fields(visible));
    mine.0.retain(|k, v| theirs.0.get(k) != Some(&*v));
    (!mine.0.is_empty()).then_some(mine)
}

/// What the files give back of `f`. A document without feature data gets no `features.fea`; one with
/// an empty text in it is another ([`crate::features::read`]).
pub(super) fn read_back(f: &Features) -> Features {
    if f.is_empty() { Features::default() } else { crate::features::read(&feature_text::write(f)) }
}

/// The entry for `f`; `None` when its text gives it back.
pub(super) fn record(f: &Features) -> Option<Value> {
    let visible = read_back(f);
    let aligned = lists(f).iter().zip(lists(&visible)).all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.name == b.name));
    let plain = Snippet::default();
    let mut out = Fields::default();
    for ((key, mine), theirs) in LISTS.into_iter().zip(lists(f)).zip(lists(&visible)) {
        let mut items = Vec::new();
        for (i, s) in mine.iter().enumerate() {
            let base = if aligned { theirs.get(i).unwrap_or(&plain) } else { &plain };
            let entry = match differing(s, base) {
                None if aligned => continue,
                d => d.unwrap_or_default(),
            };
            let mut entry = entry;
            if aligned {
                entry.put("index", number(f64::from(u32::try_from(i).ok()?)));
            }
            entry.put("name", text(&s.name));
            items.push(entry.value());
        }
        if items.len() > MAX_LIST {
            return None;
        }
        if !items.is_empty() {
            out.put(key, list(items));
        }
    }
    if out.0.is_empty() && aligned {
        return None;
    }
    out.flag("whole", !aligned);
    Some(out.value())
}

/// One entry of a list: the snippet's place, its name and the fields it states.
struct Entry<'a> {
    index: Option<usize>,
    name: String,
    fields: Vec<(&'a str, &'a Value)>,
}

fn entry(v: &Value) -> Option<Entry<'_>> {
    let d = v.as_dict()?;
    let index = match d.get("index") {
        None => None,
        Some(v) => {
            let n = num(v).filter(|n| n.fract() == 0.0 && (0.0..1e9).contains(n))?;
            // In range and whole, so the conversion is exact.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Some(n as usize)
        }
    };
    let fields: Vec<(&str, &Value)> = d.entries.iter().map(|(k, v)| (k.as_str(), v)).filter(|(k, _)| !["index", "name"].contains(k)).collect();
    // Each value is one its field takes.
    let mut trial = Snippet::default();
    for (k, v) in &fields {
        set(&mut trial, k, v)?;
    }
    Some(Entry { index, name: d.get("name")?.as_str()?.to_string(), fields })
}

fn entries<'a>(d: &'a Dict, key: &str) -> Option<Vec<Entry<'a>>> {
    match d.get(key) {
        None => Some(Vec::new()),
        Some(v) => {
            items_of(v, |_| Some(()))?;
            v.as_array()?.items.iter().map(entry).collect()
        }
    }
}

/// The features `v` and the text's own reading `visible` give together, and whether every part of
/// the entry was used. The text wins: an entry whose snippet another tool changed gives only what
/// the text cannot say (notes of a prefix or class, kept keys). `None` for a malformed entry.
pub(super) fn apply(v: &Value, visible: &Features) -> Option<(Features, bool)> {
    let d = v.as_dict()?;
    if d.entries.iter().any(|(k, _)| k.as_str() != "whole" && !LISTS.contains(&k.as_str())) {
        return None;
    }
    let read: Vec<Vec<Entry<'_>>> = LISTS.iter().map(|k| entries(d, k)).collect::<Option<_>>()?;
    let file = feature_text::write(visible);
    let gives_file = |f: &Features| feature_text::write(f) == file;
    let whole = match d.get("whole") {
        None => false,
        Some(v) => v.as_bool()?,
    };
    if whole {
        let mut made = Features::default();
        for (target, list) in [&mut made.prefixes, &mut made.classes, &mut made.features].into_iter().zip(&read) {
            for e in list {
                let mut s = Snippet { name: e.name.clone(), ..Default::default() };
                e.fields.iter().try_for_each(|(k, v)| set(&mut s, k, v))?;
                target.push(s);
            }
        }
        return Some(if gives_file(&made) { (made, true) } else { (visible.clone(), false) });
    }
    let mut made = visible.clone();
    let mut placed = true;
    for (target, list) in [&mut made.prefixes, &mut made.classes, &mut made.features].into_iter().zip(&read) {
        for e in list {
            let Some(s) = e.index.and_then(|i| target.get_mut(i)).filter(|s| s.name == e.name) else {
                placed = false;
                continue;
            };
            e.fields.iter().try_for_each(|(k, v)| set(s, k, v))?;
        }
    }
    if placed && gives_file(&made) {
        return Some((made, true));
    }
    // The text was edited: each entry goes to the snippet of its name, where only one has it.
    let mut made = visible.clone();
    let mut all = true;
    for (feature, (target, list)) in [&mut made.prefixes, &mut made.classes, &mut made.features].into_iter().zip(&read).enumerate() {
        let feature = feature == 2;
        for e in list {
            let mut named = target.iter_mut().filter(|s| s.name == e.name);
            let (Some(s), None) = (named.next(), named.next()) else {
                all = false;
                continue;
            };
            for (k, v) in &e.fields {
                let unseen = matches!(*k, "extra" | "fileName") || !feature && *k == "notes";
                if unseen {
                    set(s, k, v)?;
                } else {
                    all = false;
                }
            }
        }
    }
    Some(if gives_file(&made) { (made, all) } else { (visible.clone(), false) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::ANONYMOUS;
    use glyphcraft_model::{Extra, Family, Localized};

    fn snippet(name: &str, code: &str, notes: &str) -> Snippet {
        Snippet { name: name.into(), code: code.into(), notes: notes.into(), ..Default::default() }
    }

    fn sample() -> Features {
        let mut kept = Extra::new();
        kept.push(Family::Glyphs, "future", text("yes"));
        let label = |language: &str, value: &str| Localized { language: language.into(), value: value.into(), extra: Default::default() };
        Features {
            prefixes: vec![snippet("Languagesystems", "languagesystem DFLT dflt;", "why this order")],
            classes: vec![snippet("Upper", "A B", ""), Snippet { extra: kept, ..snippet("Lower", "a b", "two\nlines") }],
            features: vec![
                Snippet { automatic: true, labels: vec![label("dflt", "Alternates"), label("XYZ", "No id")], ..snippet("ss01", "sub a by b;", "") },
                Snippet { disabled: true, ..snippet("liga", "sub a b by A;\n", "ends with a break\n") },
            ],
        }
    }

    #[test]
    fn what_the_text_cannot_say_comes_back_and_is_all_the_entry_holds() {
        let f = sample();
        let v = record(&f).unwrap();
        let visible = crate::features::read(&feature_text::write(&f));
        assert_ne!(visible, f);
        assert_eq!(apply(&v, &visible), Some((f, true)));
        let d = v.as_dict().unwrap();
        assert_eq!(d.get("classes").unwrap().as_array().unwrap().items.len(), 1, "`Upper` has nothing to say: {v:?}");
        assert!(!format!("{v:?}").contains("languagesystem DFLT"), "code the text holds is not repeated: {v:?}");
        let plain = Features { classes: vec![snippet("Upper", "A B", "")], ..Default::default() };
        assert_eq!(record(&plain), None);
        assert_eq!(record(&Features::default()), None);
    }

    #[test]
    fn the_text_wins_where_another_tool_edited_it() {
        let f = sample();
        let v = record(&f).unwrap();
        let edited = feature_text::write(&f).replace("DFLT dflt", "latn dflt").replace("#sub a b by A;", "#sub b a by B;");
        let visible = crate::features::read(&edited);
        let (got, all) = apply(&v, &visible).unwrap();
        assert!(!all, "parts of the entry no longer fit");
        assert_eq!(feature_text::write(&got), edited);
        assert_eq!(got.prefixes[0].notes, "why this order");
        assert_eq!((got.classes[1].notes.as_str(), got.classes[1].extra.is_empty()), ("two\nlines", false));
        assert_eq!(got.features[1].code, "sub b a by B;");
    }

    #[test]
    fn snippets_the_text_does_not_split_into_come_back_whole() {
        // A prefix that looks like a class definition reads as a class.
        let f = Features { prefixes: vec![snippet("Odd", "@Upper = [ A\n];", ""), snippet(ANONYMOUS, "# end", "")], ..Default::default() };
        let visible = crate::features::read(&feature_text::write(&f));
        assert_ne!(visible, f);
        let v = record(&f).unwrap();
        assert_eq!(v.as_dict().unwrap().get("whole"), Some(&Value::Bool(true)));
        assert_eq!(apply(&v, &visible), Some((f, true)));
        let other = crate::features::read("feature liga {\nsub a by b;\n} liga;\n");
        assert_eq!(apply(&v, &other), Some((other.clone(), false)), "another text keeps its own reading");
    }

    #[test]
    fn malformed_entries_are_refused() {
        let visible = Features::default();
        for bad in ["yes", "{classes = 3;}", "{future = 1;}", "{classes = ({index = 0;});}", "{classes = ({index = 0; name = A; code = (1);});}"] {
            let v = glyphcraft_plist::openstep::parse(bad).unwrap().root;
            assert_eq!(apply(&v, &visible), None, "{bad}");
        }
    }
}
