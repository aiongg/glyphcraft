//! What a written file states under keys its format version does not have. This app writes and reads
//! those keys, so nothing is lost for it and the comparison in [`crate::read_back`] sees no
//! difference; other apps look for them in the later version alone.
//!
//! The keys of each version are in the format documents' schemas
//! (`docs/spec/30-source-formats.md` § 2.16). A writer that puts a field under a key one of the
//! versions lacks needs a row in [`ROWS`].

use std::collections::BTreeSet;

use glyphcraft_plist::{Dict, Num, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Object {
    Font,
    Master,
    Instance,
    /// A property of a smart glyph.
    Part,
    Path,
    Component,
    Anchor,
    /// The drawing attributes of a path or component.
    Attr,
}

struct Row {
    of: Object,
    key: &'static str,
    /// The version without the key.
    version: u32,
    /// The value that says no more than leaving the key out.
    default: &'static str,
    what: &'static str,
}

const fn row(of: Object, key: &'static str, version: u32, default: &'static str, what: &'static str) -> Row {
    Row { of, key, version, default, what }
}

/// Not here: what a report names already (`info_losses`), keys the reference app writes without their
/// being in the schema (version 2's `vertWidth` and `vertOrigin`), and an instance's `id`, which
/// means something to version 4 alone.
const ROWS: [Row; 17] = [
    row(Object::Font, "note", 2, "", "the font's note"),
    row(Object::Font, "fontType", 2, "default", "the font's type"),
    row(Object::Font, "previewRemoveOverlap", 2, "0", "whether the preview removes overlaps"),
    row(Object::Font, "snapToObjects", 2, "0", "whether points snap to objects"),
    row(Object::Master, "properties", 2, "", "names in the font information"),
    row(Object::Instance, "type", 2, "single", "the kind of instance, such as a variable font"),
    row(Object::Instance, "visible", 2, "1", "which instances are hidden"),
    row(Object::Path, "locked", 2, "0", "locked paths"),
    row(Object::Component, "masterId", 2, "", "the masters components are taken from"),
    row(Object::Component, "orientation", 2, "0", "the side components are measured from"),
    row(Object::Anchor, "locked", 2, "0", "locked anchors"),
    row(Object::Anchor, "orientation", 2, "left", "the side anchors are measured from"),
    row(Object::Anchor, "userData", 2, "", "the user data of anchors"),
    row(Object::Attr, "opacity", 3, "1", "the opacity of shapes"),
    row(Object::Attr, "hidden", 3, "0", "hidden shapes"),
    row(Object::Part, "bottomName", 4, "", "the names of a smart glyph's lowest and highest values"),
    row(Object::Part, "topName", 4, "", "the names of a smart glyph's lowest and highest values"),
];

/// The kind of object, what is stated of it, and its name.
pub(crate) type Stated = (&'static str, &'static str, String);

/// What `root`, a file as written in format `version`, states under keys that version lacks, once per
/// object and kind of data.
pub(crate) fn without_place(root: &Dict, version: u32) -> Vec<Stated> {
    let mut out: Vec<Stated> = Vec::new();
    let mut add =
        |of: &'static str, name: &str, words: BTreeSet<&'static str>| out.extend(words.into_iter().map(|what| (of, what, name.to_string())));
    let mut words = BTreeSet::new();
    stated(Object::Font, root, version, &mut words);
    add("", "", words);
    for m in dicts(root, "fontMaster") {
        let mut words = BTreeSet::new();
        stated(Object::Master, m, version, &mut words);
        add("master", text(m, "name").or_else(|| text(m, "id")).unwrap_or_default(), words);
    }
    for i in dicts(root, "instances") {
        let mut words = BTreeSet::new();
        stated(Object::Instance, i, version, &mut words);
        add("instance", text(i, "name").unwrap_or_default(), words);
    }
    for g in dicts(root, "glyphs") {
        let mut words = BTreeSet::new();
        for part in dicts(g, "partsSettings") {
            stated(Object::Part, part, version, &mut words);
        }
        for l in dicts(g, "layers") {
            side(l, version, &mut words);
            if let Some(b) = l.get("background").and_then(Value::as_dict) {
                side(b, version, &mut words);
            }
        }
        add("glyph", text(g, "glyphname").unwrap_or_default(), words);
    }
    out
}

/// The shapes and anchors of a layer or a background.
fn side(d: &Dict, version: u32, words: &mut BTreeSet<&'static str>) {
    for (key, of) in [("shapes", None), ("paths", Some(Object::Path)), ("components", Some(Object::Component)), ("anchors", Some(Object::Anchor))] {
        for item in dicts(d, key) {
            let of = of.unwrap_or(if item.get("nodes").is_some() { Object::Path } else { Object::Component });
            stated(of, item, version, words);
            if let Some(attr) = item.get("attr").and_then(Value::as_dict).filter(|_| of != Object::Anchor) {
                stated(Object::Attr, attr, version, words);
            }
        }
    }
}

fn stated(of: Object, d: &Dict, version: u32, words: &mut BTreeSet<&'static str>) {
    for row in ROWS.iter().filter(|r| r.of == of && r.version == version) {
        if d.get(row.key).is_some_and(|v| !says_nothing(v, row.default)) {
            words.insert(row.what);
        }
    }
}

fn says_nothing(v: &Value, default: &str) -> bool {
    match v {
        Value::Array(a) => a.items.is_empty(),
        Value::Dict(d) => d.is_empty(),
        Value::String(s) => s.as_str().is_empty() || s.as_str() == default,
        v => v.as_num().map(Num::as_f64).is_some_and(|n| default.parse::<f64>().is_ok_and(|d| d == n)),
    }
}

fn dicts<'a>(d: &'a Dict, key: &str) -> impl Iterator<Item = &'a Dict> {
    d.get(key).and_then(Value::as_array).into_iter().flat_map(|a| a.items.iter()).filter_map(Value::as_dict)
}

fn text<'a>(d: &'a Dict, key: &str) -> Option<&'a str> {
    d.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_plist::openstep;

    /// What a file with `entry` in its one object of the kind `of` states without a place, in `version`.
    fn found(of: Object, entry: &str, version: u32) -> Vec<Stated> {
        let layer = |body: String| format!("{{glyphs = ({{glyphname = N; layers = ({{{body}}});}});}}");
        let text = match of {
            Object::Font => format!("{{{entry}}}"),
            Object::Master => format!("{{fontMaster = ({{name = N; {entry}}});}}"),
            Object::Instance => format!("{{instances = ({{name = N; {entry}}});}}"),
            Object::Part => format!("{{glyphs = ({{glyphname = N; partsSettings = ({{{entry}}});}});}}"),
            Object::Path if version == 2 => layer(format!("paths = ({{nodes = (); {entry}}});")),
            Object::Path => layer(format!("shapes = ({{nodes = (); {entry}}});")),
            Object::Component if version == 2 => layer(format!("components = ({{name = B; {entry}}});")),
            Object::Component => layer(format!("shapes = ({{ref = B; {entry}}});")),
            Object::Anchor => layer(format!("background = {{anchors = ({{name = top; {entry}}});}};")),
            Object::Attr => layer(format!("background = {{shapes = ({{ref = B; attr = {{{entry}}};}});}};")),
        };
        let Value::Dict(root) = openstep::parse(&text).unwrap().root else { panic!("{text}") };
        without_place(&root, version)
    }

    #[test]
    fn each_key_a_version_lacks_is_named_there_unless_it_states_the_default() {
        for Row { of, key, version, default, what } in ROWS {
            let object = match of {
                Object::Font => ("", ""),
                Object::Master => ("master", "N"),
                Object::Instance => ("instance", "N"),
                _ => ("glyph", "N"),
            };
            let expected = vec![(object.0, what, object.1.to_string())];
            assert_eq!(found(of, &format!("{key} = odd;"), version), expected, "{key}");
            for says_nothing in [format!("{key} = \"{default}\";"), format!("{key} = ();"), format!("{key} = {{}};"), String::new()] {
                assert!(found(of, &says_nothing, version).is_empty(), "{says_nothing}");
            }
            for other in [2, 3, 4].into_iter().filter(|v| *v != version) {
                assert!(found(of, &format!("{key} = odd;"), other).is_empty(), "{key} in {other}");
            }
        }
        // The flags are numbers in the file.
        for (of, entry, version, named) in [
            (Object::Path, "locked = 0;", 2, 0),
            (Object::Path, "locked = 1;", 2, 1),
            (Object::Instance, "visible = 1;", 2, 0),
            (Object::Instance, "visible = 0;", 2, 1),
            (Object::Attr, "opacity = 1.0;", 3, 0),
            (Object::Attr, "opacity = 0.5;", 3, 1),
        ] {
            assert_eq!(found(of, entry, version).len(), named, "{entry}");
        }
    }
}
