//! What the window compares, worked out on copies of the fonts so that it can be done beside the window: the engine's
//! differences between the first column and each other one, and for every glyph what each column has of it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer, Shape};
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Label, Value, count, fill, json, ours, own, plain};
use kurbo::{Affine, Shape as _};

/// The most fonts side by side.
pub const MOST_COLUMNS: usize = 16;
/// The longest text of a value that is kept for a row.
const MOST_LETTERS: usize = 400;

/// The sections at the left.
pub const SECTIONS: [(&str, &str); 5] =
    [("Font Info", "info"), ("Masters", "weights"), ("Glyphs", "view-grid"), ("Kerning", "kerning"), ("Features", "ligature")];
pub const INFO: usize = 0;
pub const MASTERS: usize = 1;
pub const GLYPHS: usize = 2;
pub const KERNING: usize = 3;
pub const FEATURES: usize = 4;

/// What can differ in a glyph, each a switch: its name and icon. The switch of [`GROUPS`] has a mark of its own.
pub const KINDS: [(&str, &str); 6] =
    [("Outline", "shapes"), ("Width", "one-width"), ("Sides", "sides"), ("Components", "part"), ("Anchors", "anchor"), ("Groups", "")];
pub const OUTLINE: usize = 0;
pub const WIDTH: usize = 1;
pub const SIDES: usize = 2;
pub const COMPONENTS: usize = 3;
pub const ANCHORS: usize = 4;
pub const GROUPS: usize = 5;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum From {
    /// An open font, by its id.
    Open(u64),
    File(PathBuf),
}

#[derive(Clone)]
pub struct Column {
    pub from: From,
    pub font: Arc<Font>,
    /// The id of the master.
    pub master: String,
}

impl Column {
    pub fn layer(&self, name: &str) -> Option<(&Glyph, &Layer)> {
        let glyph = self.font.glyph(name)?;
        Some((glyph, glyph.layer(&self.master)?))
    }

    /// The scale from the units of this font to a thousand to the em.
    pub fn to_em(&self) -> f64 {
        1000.0 / f64::from(self.font.units_per_em.max(1))
    }
}

/// What a row or a cell says, as it is kept: the language may change while the window is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Words {
    /// Out of the font.
    Own(String),
    /// A word of the app.
    Ours(String),
    Groups(String),
    Instance(String),
    Master(String),
    Stem(String),
    /// One number of a version, where the fonts agree in the other.
    Major(u32),
    Minor(u32),
}

impl Words {
    /// In the language of the window.
    pub fn label(&self) -> Label<'_> {
        match self {
            Words::Own(words) => own(words),
            Words::Ours(words) => ours(words),
            Words::Groups(name) => fill!("Groups of {name}", name),
            Words::Instance(name) => fill!("Instance {name}", name),
            Words::Master(name) => fill!("Master {name}", name),
            Words::Stem(number) => fill!("Stem {number}", number),
            Words::Major(number) => fill!("Major {number}", number = number.to_string()),
            Words::Minor(number) => fill!("Minor {number}", number = format!("{number:03}")),
        }
    }

    /// For a file.
    pub fn english(&self) -> String {
        self.label().english().to_owned()
    }
}

/// A row of values: one for each column.
pub struct Row {
    /// Tells the rows of a section apart.
    pub id: String,
    pub label: Words,
    /// The text of each column; `None` where the font has no such value.
    pub cells: Vec<Option<Words>>,
    /// For each column the first one with the same value.
    pub same: Vec<usize>,
    /// The letters of a kerning pair in each column, with the value.
    pub pairs: Vec<Option<(String, String, f64)>>,
    /// The rows of the engine that take this one over.
    pub takes: Vec<Value>,
    /// A font that lacks the value can't give that: a value isn't deleted by taking over.
    pub needs_source: bool,
}

impl Row {
    /// Whether column `from` can give this row.
    pub fn gives(&self, from: usize) -> bool {
        !self.takes.is_empty() && (!self.needs_source || self.cells.get(from).is_some_and(Option::is_some))
    }
}

pub struct GlyphRow {
    pub name: String,
    /// Which columns have the glyph.
    pub has: Vec<bool>,
    /// For each kind and column the first column that is the same in it.
    pub same: [Vec<usize>; 6],
    /// What else differs, such as the code points or the export switch.
    pub other: Vec<&'static str>,
}

impl GlyphRow {
    pub fn differs(&self, kind: usize) -> bool {
        let Some(same) = self.same.get(kind) else { return false };
        let mut seen = same.iter().zip(&self.has).filter(|(_, has)| **has).map(|(class, _)| *class);
        let first = seen.next();
        seen.any(|class| Some(class) != first)
    }

    pub fn missing(&self) -> bool {
        self.has.iter().any(|has| !has)
    }

    /// Whether two columns differ with these switches. What has no switch counts while all are on.
    pub fn listed(&self, on: [bool; 6]) -> bool {
        self.missing() || on.iter().enumerate().any(|(kind, on)| *on && self.differs(kind)) || (on == [true; 6] && !self.other.is_empty())
    }
}

/// The column that most others agree with, the first of them where two are as many.
pub fn most(same: &[usize], has: impl Fn(usize) -> bool) -> Option<usize> {
    let count = |class: usize| same.iter().enumerate().filter(|(at, other)| **other == class && has(*at)).count();
    let classes = same.iter().enumerate().filter(|(at, class)| *at == **class || has(*at)).map(|(_, class)| *class);
    classes
        .fold(None, |best: Option<(usize, usize)>, class| match best {
            Some((_, most)) if most >= count(class) => best,
            _ => Some((class, count(class))),
        })
        .map(|best| best.0)
}

#[derive(Default)]
pub struct Made {
    pub columns: Vec<Column>,
    /// The rows of each section; that of the glyphs is empty.
    pub rows: [Vec<Row>; 5],
    pub glyphs: Vec<GlyphRow>,
    /// Not all differences are listed.
    pub more: bool,
    drawn: RefCell<HashMap<(usize, String), Option<Arc<BezPath>>>>,
    shared: RefCell<HashMap<String, Arc<BezPath>>>,
}

impl Made {
    /// The outline of a glyph of a column, a thousand units to the em.
    pub fn outline(&self, at: usize, name: &str) -> Option<Arc<BezPath>> {
        let made = || {
            let column = self.columns.get(at)?;
            let (glyph, layer) = column.layer(name)?;
            let path = column.font.layer_outline_of(glyph, layer).ok()?;
            Some(Arc::new(Affine::scale(column.to_em()) * path))
        };
        self.drawn.borrow_mut().entry((at, name.to_owned())).or_insert_with(made).clone()
    }

    /// What the glyph of the first two columns have in common.
    pub fn common(&self, name: &str) -> Arc<BezPath> {
        if let Some(path) = self.shared.borrow().get(name) {
            return Arc::clone(path);
        }
        let both = self.outline(0, name).zip(self.outline(1, name));
        let parts = both.and_then(|(a, b)| glyphcraft_pathops::intersection(&[(*a).clone()], &[(*b).clone()]).ok()).unwrap_or_default();
        let path = Arc::new(parts.into_iter().flatten().collect::<BezPath>());
        self.shared.borrow_mut().insert(name.to_owned(), Arc::clone(&path));
        path
    }
}

/// Compares the columns. It reads nothing but them.
pub fn make(columns: Vec<Column>) -> Result<Made, String> {
    let mut session = Session::new();
    for column in &columns {
        session.push_document((*column.font).clone(), None);
    }
    let first = columns.first().ok_or("There is no font to compare.")?;
    let mut diffs = Vec::new();
    let mut more = false;
    for (at, column) in columns.iter().enumerate().skip(1) {
        let asked = json!({ "left": { "document": 0, "master": first.master }, "right": { "document": at, "master": column.master } });
        let reply = session.query("compareFonts.diff", &asked).map_err(|e| plain(&e))?;
        more |= reply.get("truncated").and_then(Value::as_bool) == Some(true);
        diffs.push(reply);
    }

    // The rows of all comparisons, by what they are about, in the order they come.
    let mut order: Vec<(String, String)> = Vec::new();
    let mut found: HashMap<(String, String), Vec<Option<&Value>>> = HashMap::new();
    for (at, diff) in diffs.iter().enumerate() {
        for row in diff.get("rows").and_then(Value::as_array).into_iter().flatten() {
            let about = (text(row, "category").to_owned(), text(row, "key").to_owned());
            let all = found.entry(about.clone()).or_insert_with(|| {
                order.push(about);
                vec![None; diffs.len()]
            });
            if let Some(slot) = all.get_mut(at) {
                *slot = Some(row);
            }
        }
    }

    let mut rows: [Vec<Row>; 5] = Default::default();
    let mut others: HashMap<String, Vec<&'static str>> = HashMap::new();
    let groups = Representatives::of(&columns);
    for about in &order {
        let Some(all) = found.get(about) else { continue };
        let (category, key) = (about.0.as_str(), about.1.as_str());
        let Some(one) = all.iter().flatten().next() else { continue };
        if category == "glyph" {
            let listed = all.iter().flatten().filter_map(|row| row.get("differences")?.as_array()).flatten();
            let other = others.entry(key.to_owned()).or_default();
            for name in listed.filter_map(Value::as_str) {
                let known = ["unicodes", "category", "export", "metricsKeys", "guides", "specialLayers"];
                if let Some(name) = known.into_iter().find(|known| *known == name)
                    && !other.contains(&name)
                {
                    other.push(name);
                }
            }
            continue;
        }
        let value = |side: &str, row: &Value| row.get(side).filter(|value| !value.is_null()).cloned();
        let base = value("left", one);
        let values: Vec<Option<Value>> =
            std::iter::once(base.clone()).chain(all.iter().map(|row| row.map_or_else(|| base.clone(), |row| value("right", row)))).collect();
        let same = values.iter().map(|value| values.iter().position(|other| other == value).unwrap_or(0)).collect();
        let take = json!({ "category": category, "key": key, "first": one.get("first"), "second": one.get("second") });
        let section = match category {
            "fontInfo" => INFO,
            "masterMetrics" | "master" | "instance" => MASTERS,
            "kerning" | "kerningGroup" => KERNING,
            _ => FEATURES,
        };
        let mut row = Row {
            id: format!("{category}\u{1}{key}"),
            label: label_of(category, key, text(one, "label")),
            cells: values.iter().map(|value| value.as_ref().map(|value| said(category, key, value))).collect(),
            same,
            pairs: Vec::new(),
            takes: if category == "master" { Vec::new() } else { vec![take] },
            needs_source: !matches!(category, "fontInfo" | "kerning" | "kerningGroup"),
        };
        if category == "kerning" {
            let (first, second) = (text(one, "first"), text(one, "second"));
            row.label = Words::Own(format!("{}  {}", short(first), short(second)));
            row.pairs = (0..columns.len())
                .zip(&values)
                .map(|(at, value)| {
                    let value = value.as_ref()?.as_f64()?;
                    Some((groups.glyph(at, true, first), groups.glyph(at, false, second), value))
                })
                .collect();
        }
        if let Some(rows) = rows.get_mut(section) {
            rows.push(row);
        }
    }
    merge_version(&mut rows[INFO]);

    let glyphs = glyphs(&columns, others);
    Ok(Made { columns, rows, glyphs, more, drawn: RefCell::default(), shared: RefCell::default() })
}

/// The two numbers of a version are one row, taken over together.
fn merge_version(rows: &mut Vec<Row>) {
    let is = |row: &Row, key: &str| row.id == format!("fontInfo\u{1}{key}");
    let major = rows.iter().position(|row| is(row, "versionMajor"));
    let minor = rows.iter().position(|row| is(row, "versionMinor"));
    let Some(at) = major.into_iter().chain(minor).min() else { return };
    let cells = |found: Option<usize>| found.and_then(|at| rows.get(at)).map(|row| row.cells.clone());
    let (major_cells, minor_cells) = (cells(major), cells(minor));
    let takes: Vec<Value> = major.into_iter().chain(minor).filter_map(|at| rows.get(at)).flat_map(|row| row.takes.clone()).collect();
    let Some(columns) = rows.get(at).map(|row| row.cells.len()) else { return };
    let number = |cells: &Option<Vec<Option<Words>>>, column: usize| match cells.as_ref()?.get(column)?.as_ref()? {
        Words::Own(words) => words.parse::<u32>().ok(),
        _ => None,
    };
    // A number that is the same in all fonts has no row of its own.
    let text: Vec<Option<Words>> = (0..columns)
        .map(|column| {
            Some(match (number(&major_cells, column), number(&minor_cells, column)) {
                (Some(major), Some(minor)) => Words::Own(format!("{major}.{minor:03}")),
                (Some(major), None) => Words::Major(major),
                (None, Some(minor)) => Words::Minor(minor),
                (None, None) => return None,
            })
        })
        .collect();
    let same = text.iter().map(|value| text.iter().position(|other| other == value).unwrap_or(0)).collect();
    if let (Some(_), Some(minor)) = (major, minor) {
        rows.remove(minor.max(at));
    }
    if let Some(row) = rows.get_mut(at) {
        (row.label, row.cells, row.same, row.takes) = (Words::Ours("Version".to_owned()), text, same, takes);
    }
}

fn glyphs(columns: &[Column], mut others: HashMap<String, Vec<&'static str>>) -> Vec<GlyphRow> {
    let mut seen = HashSet::new();
    let names: Vec<&str> =
        columns.iter().flat_map(|column| column.font.glyphs.iter()).map(|glyph| glyph.name.as_str()).filter(|name| seen.insert(*name)).collect();
    let styles: Vec<String> = columns
        .iter()
        .map(|column| {
            let master = column.font.masters.iter().find(|master| *master.id == *column.master);
            master.map_or_else(String::new, |master| column.font.master_label(master).trim().to_lowercase())
        })
        .collect();
    names
        .into_iter()
        .map(|name| {
            let all: Vec<Option<(&Column, &Glyph, &Layer)>> =
                columns.iter().map(|column| column.layer(name).map(|(glyph, layer)| (column, glyph, layer))).collect();
            let has: Vec<bool> = all.iter().map(Option::is_some).collect();
            // For each column the first one that is equal by `equal`.
            let classes = |equal: &dyn Fn((&Column, &Glyph, &Layer), (&Column, &Glyph, &Layer)) -> bool| -> Vec<usize> {
                all.iter()
                    .enumerate()
                    .map(|(at, one)| {
                        let found = one.and_then(|one| all.iter().position(|other| other.is_some_and(|other| equal(other, one))));
                        found.unwrap_or(at)
                    })
                    .collect()
            };
            let outline = classes(&|a, b| paths(a.2).eq(paths(b.2)));
            let components = classes(&|a, b| parts(a.2).eq(parts(b.2)));
            let width = classes(&|a, b| a.2.width == b.2.width);
            // Sides are worked out from the drawing, only where the drawing or the width differs.
            let alike = [&outline, &components, &width].iter().all(|classes| classes.windows(2).all(|pair| pair.first() == pair.last()));
            let sides = if alike {
                width.clone()
            } else {
                let bearings: Vec<Option<(f64, f64)>> = all.iter().map(|one| one.and_then(|one| bearings(one.0, one.1, one.2))).collect();
                let near = |a: Option<(f64, f64)>, b: Option<(f64, f64)>| match (a, b) {
                    (Some(a), Some(b)) => (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5,
                    (a, b) => a == b,
                };
                bearings.iter().map(|one| bearings.iter().position(|other| near(*other, *one)).unwrap_or(0)).collect()
            };
            let anchors = classes(&|a, b| anchors_of(a.2) == anchors_of(b.2));
            let groups = classes(&|a, b| a.1.kern_groups == b.1.kern_groups);
            let mut same = [outline, width, sides, components, anchors, groups];
            // Fonts of one style are compared exactly, however many there are. Between two styles of a family the
            // drawings and the places differ by design: there what is shown is compared.
            if columns.len() > 2 {
                for (kind, same) in same.iter_mut().enumerate() {
                    let words: Vec<String> = columns.iter().map(|column| shown(column, name, kind).english().to_owned()).collect();
                    let alike = |a: usize, b: usize| {
                        if styles.get(a) != styles.get(b) {
                            return words.get(a) == words.get(b);
                        }
                        // A glyph that two fonts both lack is alike in them.
                        match (has.get(a), has.get(b)) {
                            (Some(true), Some(true)) => same.get(a) == same.get(b),
                            (a, b) => a == b,
                        }
                    };
                    let classes: Vec<usize> = (0..columns.len()).map(|at| (0..at).find(|other| alike(*other, at)).unwrap_or(at)).collect();
                    *same = classes;
                }
            }
            GlyphRow { name: name.to_owned(), has, same, other: others.remove(name).unwrap_or_default() }
        })
        .collect()
}

/// The chosen value of a glyph in the font of a column, as a family shows it.
pub fn shown(of: &Column, name: &str, value: usize) -> Label<'static> {
    let Some((glyph, layer)) = of.layer(name) else { return own("") };
    let paths = || paths(layer).count();
    let parts = || {
        let names = parts(layer).filter_map(|shape| match shape {
            Shape::Component(part) => Some(part.glyph.to_string()),
            _ => None,
        });
        names.take(20).collect::<Vec<_>>().join(", ")
    };
    let words = match value {
        OUTLINE => match paths() {
            0 => String::new(),
            count => return count!(count, "{n} path", "{n} paths"),
        },
        WIDTH => number(layer.width),
        SIDES => bearings(of, glyph, layer).map_or_else(String::new, |(left, right)| format!("{} · {}", number(left), number(right))),
        COMPONENTS => match parts() {
            parts if parts.is_empty() && paths() > 0 => return "Paths".into(),
            parts => parts,
        },
        ANCHORS => anchors_of(layer).iter().map(|anchor| anchor.0).collect::<Vec<_>>().join(", "),
        GROUPS => {
            let group = |group: &Option<_>| group.as_ref().map_or_else(|| "–".to_owned(), ToString::to_string);
            if glyph.kern_groups.left.is_none() && glyph.kern_groups.right.is_none() {
                String::new()
            } else {
                format!("{} · {}", group(&glyph.kern_groups.left), group(&glyph.kern_groups.right))
            }
        }
        _ => String::new(),
    };
    own(if words.is_empty() { "–".to_owned() } else { words })
}

pub fn paths(layer: &Layer) -> impl Iterator<Item = &Shape> {
    layer.shapes.iter().filter(|shape| matches!(shape, Shape::Path(_)))
}

pub fn parts(layer: &Layer) -> impl Iterator<Item = &Shape> {
    layer.shapes.iter().filter(|shape| matches!(shape, Shape::Component(_)))
}

pub fn anchors_of(layer: &Layer) -> Vec<(&str, f64, f64)> {
    let mut all: Vec<(&str, f64, f64)> = layer.anchors.iter().map(|anchor| (anchor.name.as_str(), anchor.x, anchor.y)).collect();
    all.sort_by(|a, b| a.0.cmp(b.0));
    all
}

/// The space left and right of the outline; `None` without one.
pub fn bearings(column: &Column, glyph: &Glyph, layer: &Layer) -> Option<(f64, f64)> {
    let path = column.font.layer_outline_of(glyph, layer).ok()?;
    (!path.elements().is_empty()).then(|| {
        let bounds = path.bounding_box();
        (bounds.x0, layer.width - bounds.x1)
    })
}

/// The glyph that stands for a kerning group in each font.
struct Representatives {
    /// For each column: whether it is the first letter of a pair, the group, the glyph.
    all: Vec<HashMap<(bool, String), String>>,
}

impl Representatives {
    fn of(columns: &[Column]) -> Representatives {
        let all = columns
            .iter()
            .map(|column| {
                let mut found: HashMap<(bool, String), String> = HashMap::new();
                for glyph in column.font.glyphs.iter() {
                    // The first letter of a pair meets the second with its right side.
                    for (first, group) in [(true, &glyph.kern_groups.right), (false, &glyph.kern_groups.left)] {
                        let Some(group) = group.as_ref().map(ToString::to_string) else { continue };
                        let name = glyph.name.to_string();
                        if name == group {
                            found.insert((first, group), name);
                        } else {
                            found.entry((first, group)).or_insert(name);
                        }
                    }
                }
                found
            })
            .collect();
        Representatives { all }
    }

    fn glyph(&self, column: usize, first: bool, side: &str) -> String {
        if !side.starts_with('@') {
            return side.to_owned();
        }
        let group = group_name(side);
        let found = self.all.get(column).and_then(|all| all.get(&(first, group.to_owned())));
        found.cloned().unwrap_or_else(|| group.to_owned())
    }
}

fn group_name(side: &str) -> &str {
    side.strip_prefix("@MMK_L_").or_else(|| side.strip_prefix("@MMK_R_")).or_else(|| side.strip_prefix('@')).unwrap_or(side)
}

fn short(side: &str) -> String {
    if side.starts_with('@') { format!("@{}", group_name(side)) } else { side.to_owned() }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The name of a row as Font Info has it; a key of a font table is written out as words.
fn label_of(category: &str, key: &str, label: &str) -> Words {
    let name = match label {
        "copyrights" => "Copyright",
        "designers" => "Designer",
        "designerURL" => "Designer URL",
        "licenses" => "License",
        "licenseURL" => "License URL",
        "manufacturers" => "Manufacturer",
        "manufacturerURL" => "Manufacturer URL",
        "trademarks" => "Trademark",
        "vendorID" => "Vendor ID",
        "Date" => "Created",
        other => other,
    };
    match category {
        "kerningGroup" => Words::Groups(key.to_owned()),
        "instance" => Words::Instance(name.to_owned()),
        "master" => Words::Master(name.to_owned()),
        "feature" => Words::Own(capital(name)),
        _ => {
            let words = capital(&name.strip_prefix("openType").map_or_else(|| name.to_owned(), spaced));
            // A stem without a name is called by its number; names of stems and of numbers are the font's.
            let number = words.strip_prefix("Stem ").filter(|_| key.starts_with("stem:#"));
            match number {
                Some(number) => Words::Stem(number.to_owned()),
                None if key.starts_with("stem:") || key.starts_with("number:") => Words::Own(words),
                None => Words::Ours(words),
            }
        }
    }
}

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// `HheaCaretOffset` as `Hhea Caret Offset`: a space before a capital that starts a word.
fn spaced(key: &str) -> String {
    let mut out = String::new();
    let mut letters = key.chars().peekable();
    let mut before: Option<char> = None;
    while let Some(letter) = letters.next() {
        let starts =
            letter.is_uppercase() && before.is_some_and(|before| !before.is_uppercase() || letters.peek().is_some_and(|next| next.is_lowercase()));
        if starts {
            out.push(' ');
        }
        out.push(letter);
        before = Some(letter);
    }
    out
}

/// A value as it is read.
fn said(category: &str, key: &str, value: &Value) -> Words {
    let words = match category {
        "kerning" => number(value.as_f64().unwrap_or_default()),
        "kerningGroup" => {
            let group = |side: &str| value.get(side).and_then(Value::as_str).unwrap_or("–").to_owned();
            format!("{} · {}", group("left"), group("right"))
        }
        "masterMetrics" => match value.get("pos").and_then(Value::as_f64) {
            Some(pos) => match value.get("over").and_then(Value::as_f64).filter(|over| *over != 0.0) {
                Some(over) => format!("{} · {}", number(pos), number(over)),
                None => number(pos),
            },
            None => plain_value(value),
        },
        "master" | "instance" => match place(value.get("location")) {
            Some(place) => place,
            None => return Words::Ours("Yes".to_owned()),
        },
        "feature" => text(value, "code").split_whitespace().take(120).collect::<Vec<_>>().join(" "),
        "fontInfo" if key == "date" => value.as_str().map_or_else(|| plain_value(value), date),
        _ => match yes_or_no(value) {
            Some(word) => return Words::Ours(word.to_owned()),
            None => plain_value(value),
        },
    };
    // One line: stored lists have line breaks and tabs.
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    Words::Own(match words.char_indices().nth(MOST_LETTERS) {
        Some((end, _)) => format!("{}…", words.get(..end).unwrap_or_default()),
        None => words,
    })
}

/// The word for a value that is on or off, alone or as that of one custom parameter.
fn yes_or_no(value: &Value) -> Option<&'static str> {
    match value {
        Value::Bool(on) => Some(if *on { "Yes" } else { "No" }),
        Value::Array(all) => match all.as_slice() {
            [one] => yes_or_no(one),
            _ => None,
        },
        Value::Object(map) if map.contains_key("name") => map.get("value").and_then(yes_or_no),
        _ => None,
    }
}

/// A number with a true minus sign, without a point where it is whole.
pub fn number(value: f64) -> String {
    let words = if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.1}") };
    words.replace('-', "−")
}

/// Where a master or an instance lies: `wght 400`. `None` in a font without axes.
fn place(location: Option<&Value>) -> Option<String> {
    let axes = match location {
        Some(Value::Object(map)) => map.iter().map(|(tag, at)| format!("{tag} {}", plain_value(at))).collect::<Vec<_>>(),
        Some(Value::Array(all)) => all.iter().map(plain_value).collect(),
        _ => Vec::new(),
    };
    (!axes.is_empty()).then(|| axes.join(", "))
}

/// `2026-12-28 21:40:00 +0000` as `28 Dec 2026, 21:40`; anything else as it is.
fn date(words: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let read = || {
        let (day, time) = words.split_once([' ', 'T'])?;
        let mut day = day.split(['-', '/']);
        let (year, month, day) = (day.next()?, day.next()?.parse::<usize>().ok()?, day.next()?.parse::<u8>().ok()?);
        let month = MONTHS.get(month.checked_sub(1)?)?;
        Some(format!("{day} {month} {year}, {}", time.get(..5)?))
    };
    read().unwrap_or_else(|| words.to_owned())
}

/// A list with commas; never the data as it is stored.
fn plain_value(value: &Value) -> String {
    match value {
        Value::Null => "–".to_owned(),
        Value::String(words) => words.clone(),
        Value::Array(all) => all.iter().take(40).map(plain_value).collect::<Vec<_>>().join(", "),
        // A text of Font Info: one for all languages, or one per language.
        Value::Object(map) if map.contains_key("single") => map.get("single").map_or_else(|| "–".to_owned(), plain_value),
        Value::Object(map) if map.contains_key("localized") => {
            let first = map.get("localized").and_then(Value::as_array).and_then(|all| all.first());
            first.and_then(|one| one.get("value")).map_or_else(|| "–".to_owned(), plain_value)
        }
        // A custom parameter; its name is the label of the row.
        Value::Object(map) if map.contains_key("name") && map.contains_key("value") => match map.get("value") {
            // A text with spaces is stored in quotes.
            Some(Value::String(words)) => words.strip_prefix('"').and_then(|words| words.strip_suffix('"')).unwrap_or(words).to_owned(),
            value => value.map_or_else(|| "–".to_owned(), plain_value),
        },
        Value::Bool(on) => if *on { "Yes" } else { "No" }.to_owned(),
        Value::Object(map) => map.values().take(40).map(plain_value).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}
