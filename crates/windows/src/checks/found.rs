//! What a run found, as the window shows it: the results of each check, and each thing a person repairs once.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Instance};
use glyphcraft_kit::{Value, count, fill, json, plain, sentence, t, told};

/// What good fonts have as well: what is usual with several masters and what is a matter of taste. The marks in the letter
/// leave the same ones out.
const USUAL: [&str; 12] = [
    "check.outlines.overlap",
    "check.outlines.flatCurve",
    "check.outlines.almostStraightCurve",
    "check.outlines.collinearLines",
    "check.outlines.nodesOffGrid",
    "check.outlines.missingExtremes",
    "check.outlines.almostOrthogonalHandle",
    "check.outlines.nearAlignmentZone",
    "check.outlines.jaggySegments",
    "check.outlines.shortSegments",
    "check.anchors.missing",
    "check.variations.*",
];

fn usual(check: &str) -> bool {
    USUAL.iter().any(|one| one.strip_suffix('*').map_or(*one == check, |start| check.starts_with(start)))
}

/// The repairs that need no look first: they change no outline, spacing or name.
const UNLOOKED: [&str; 6] = ["patchTable", "dropTables", "sortZones", "recompileCff", "recompile", "clearInfoFields"];

pub const ERROR: u8 = 0;
pub const WARNING: u8 = 1;
pub const HINT: u8 = 2;

/// A glyph with a problem, and where in its drawing the problem is.
#[derive(Clone, Default)]
pub struct Spot {
    pub glyph: String,
    /// The masters that have it, by their ids; none for a problem of the glyph itself.
    pub masters: Vec<String>,
    /// The layer, when it is not that of the master.
    pub layer: Option<String>,
    pub point: Option<[f64; 2]>,
    /// The height the point should be on.
    pub metric: Option<f64>,
    /// The faulty nodes and shapes.
    pub nodes: Vec<(usize, usize)>,
    pub shapes: Vec<usize>,
}

/// A value of a style that another one is held against.
#[derive(Clone)]
pub struct StyleValue {
    pub style: String,
    /// Its place among the instances of the font, when one alone has this name.
    pub instance: Option<usize>,
    /// The field of the exported font, and the parameter that sets it for a style.
    pub field: String,
    pub param: Option<String>,
    pub value: f64,
    pub expected: f64,
}

pub enum Shows {
    Glyph(Spot),
    /// The two sides of a kerning pair as the font names them.
    Pair {
        sides: [String; 2],
        /// The letter each side is shown with: its own, or of a group the one named like it, else the first. `None` for a side
        /// the font lacks.
        letters: [Option<String>; 2],
        masters: Vec<String>,
    },
    Style(StyleValue),
    /// The master, by its id, or the style it is about, and what the check says.
    Words {
        master: Option<String>,
        style: String,
        /// It is about the space between lines of text.
        metrics: bool,
        /// The field of Font Info › Font a name record comes from.
        name: Option<&'static str>,
        words: Says,
    },
}

/// What a row says of a problem.
#[derive(Debug)]
pub enum Says {
    App(&'static str),
    /// How many ligatures have no carets.
    NoCarets(usize),
    /// A zone without a metric line, by its two heights.
    NoMetric(f64, f64),
    /// A message of the engine in English, with the marks around its names.
    Engine(String),
}

impl Says {
    /// The words in the language of the window.
    pub fn shown(&self) -> String {
        match self {
            Says::App(words) => t(words).to_owned(),
            Says::NoCarets(n) => count!(*n, "{n} ligature without carets", "{n} ligatures without carets").shown().to_owned(),
            Says::NoMetric(low, high) => fill!("No metric line in {low}–{high}", low, high).shown().to_owned(),
            Says::Engine(words) => translated(words).unwrap_or_else(|| sentence(&bare(words))),
        }
    }
}

/// A message of the engine in the language of the window; `None` where it has none for it, and in English.
fn translated(words: &str) -> Option<String> {
    Some(told(words)).filter(|shown| shown != words)
}

/// A message without the marks around its names.
fn bare(words: &str) -> String {
    words.replace('`', "")
}

/// Why a problem is ignored.
#[derive(Clone)]
pub struct Why {
    pub reason: String,
    pub date: String,
    /// The glyph the entry names; `None` for an entry about the whole font.
    pub glyph: Option<String>,
}

/// One thing a person repairs.
pub struct Unit {
    pub shows: Shows,
    /// What the check says of it, in full: English, with the engine's marks around names, by which the catalogs know it.
    pub told: String,
    pub ignored: Option<Why>,
}

impl Unit {
    /// The glyph it is a problem of.
    pub fn glyph(&self) -> Option<&str> {
        match &self.shows {
            Shows::Glyph(spot) => Some(&spot.glyph),
            _ => None,
        }
    }

    /// What the check says of it, in the language of the window.
    pub fn said(&self) -> String {
        translated(&self.told).unwrap_or_else(|| bare(&self.told))
    }
}

/// All results of one check.
#[derive(Default)]
pub struct Kind {
    pub check: String,
    pub label: String,
    pub severity: u8,
    /// Each thing to repair once, however many of the exported fonts show it; those that are ignored come last.
    pub units: Vec<Unit>,
    /// The styles the others are held against. They are right, and not counted.
    pub right: Vec<StyleValue>,
    /// Whether a repair is offered.
    pub repairable: bool,
    /// Whether Repair All takes it.
    pub safe: bool,
}

impl Kind {
    /// The glyphs that have it, each once.
    pub fn glyphs(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let open = self.units.iter().filter(|unit| unit.ignored.is_none()).filter_map(Unit::glyph);
        open.filter(|glyph| seen.insert(*glyph)).map(str::to_owned).collect()
    }

    pub fn open(&self) -> usize {
        self.units.iter().filter(|unit| unit.ignored.is_none()).count()
    }

    pub fn ignored(&self) -> usize {
        self.units.len() - self.open()
    }
}

#[derive(Default)]
pub struct Found {
    pub revision: u64,
    pub kinds: Vec<Kind>,
    /// The result document. The engine keeps the last run of anyone, such as the marks in an open letter, so this one
    /// stays here.
    pub report: Rc<Value>,
    /// The checks the run could not do.
    pub missed: Vec<Missed>,
}

/// A check that did not run.
pub struct Missed {
    pub name: String,
    pub why: String,
    /// The error of the feature code that is the cause, which a click opens.
    pub error: Option<Value>,
}

/// The engine's reasons that say there was no exported font to read.
const UNBUILT: [&str; 2] = ["there is no compiled font", "could be compiled"];

/// The checks of `report` that apply to the font and did not run. Where no font could be built and the feature code has an error, that is said.
fn missed(session: &mut Session, report: &Value, labels: &HashMap<&str, &str>) -> Vec<Missed> {
    let skipped = || list(report, "checks").filter(|one| word(one, "status") == "skipped" && one.get("notApplicable") != Some(&Value::Bool(true)));
    let unbuilt = |one: &Value| UNBUILT.iter().any(|words| word(one, "reason").contains(words));
    let error = skipped().any(unbuilt).then(|| {
        session.execute("font.features.compile", &json!({})).ok()?;
        let said = session.query("font.features.listErrors", &json!({})).ok()?;
        list(&said, "diagnostics").find(|one| word(one, "severity") == "error").cloned()
    });
    let error = error.flatten();
    skipped()
        .map(|one| {
            let id = word(one, "id");
            let name = labels.get(id).map_or_else(|| id.rsplit('.').next().unwrap_or(id), |label| label);
            let (why, error) = match &error {
                Some(error) if unbuilt(one) => ("Features have an error".to_owned(), Some(error.clone())),
                None if unbuilt(one) => ("The font doesn't build".to_owned(), None),
                _ => (sentence(word(one, "reason")), None),
            };
            Missed { name: name.to_owned(), why, error }
        })
        .collect()
}

impl Found {
    /// How many errors, warnings and hints there are, and how many problems are ignored.
    pub fn counts(&self) -> [usize; 4] {
        let of = |severity: u8| self.kinds.iter().filter(|kind| kind.severity == severity).map(Kind::open).sum();
        [of(ERROR), of(WARNING), of(HINT), self.kinds.iter().map(Kind::ignored).sum()]
    }
}

pub fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

pub fn word<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// What a run came to, with the ignore list.
pub fn read(session: &mut Session, report: Value) -> Result<Found, String> {
    let checks = session.query("audit.list", &json!({})).map_err(|e| plain(&e))?;
    let labels: HashMap<&str, &str> = list(&checks, "checks").map(|one| (word(one, "id"), word(one, "label"))).collect();
    let ignored = session.query("audit.listIgnored", &json!({})).map_err(|e| plain(&e))?;
    let doc = session.doc().map_err(|e| plain(&e))?;
    let kinds = kinds(&report, &labels, &doc.font, &ignored);
    let revision = doc.revision;
    let missed = missed(session, &report, &labels);
    Ok(Found { revision, kinds, missed, report: Rc::new(report) })
}

/// The exported fonts of a run by their ids in it, with the names of their styles.
struct Styles<'a> {
    font: &'a Font,
    of: HashMap<&'a str, &'a str>,
    /// The ids that stand for the font itself, not for an exported one.
    sources: HashSet<&'a str>,
    /// A letter of each kerning group, by the side of the letter the group is for: right, left, bottom, top.
    groups: HashMap<(usize, &'a str), &'a str>,
}

impl<'a> Styles<'a> {
    fn new(font: &'a Font, report: &'a Value) -> Styles<'a> {
        let fonts = || report.get("target").into_iter().flat_map(|target| list(target, "fonts"));
        let name = |one: &'a Value| Some(word(one, "instance")).filter(|name| !name.is_empty()).unwrap_or_else(|| word(one, "name"));
        let mut groups: HashMap<(usize, &str), &str> = HashMap::new();
        for glyph in font.glyphs.iter() {
            let own = &glyph.kern_groups;
            for (side, group) in [&own.right, &own.left, &own.bottom, &own.top].into_iter().enumerate() {
                let Some(group) = group.as_deref() else { continue };
                let letter = groups.entry((side, group)).or_insert(&glyph.name);
                if glyph.name == group {
                    *letter = &glyph.name;
                }
            }
        }
        Styles {
            groups,
            font,
            of: fonts().map(|one| (word(one, "id"), name(one))).collect(),
            sources: fonts().filter(|one| word(one, "format") == "source").map(|one| word(one, "id")).collect(),
        }
    }

    /// The letter a side of a kerning pair is shown with. A group with no glyphs on the side that faces the pair has
    /// none, whatever else bears its name. `direction`: 0 left to right, 1 right to left, 2 vertical.
    fn letter(&self, side: &str, first: bool, direction: f64) -> Option<String> {
        let Some(group) = group_of(side) else { return self.font.glyph(side).map(|glyph| glyph.name.to_string()) };
        let slot = match direction as i32 {
            1 => usize::from(first),
            2 => 2 + usize::from(!first),
            _ => usize::from(!first),
        };
        self.groups.get(&(slot, group)).map(|letter| (*letter).to_owned())
    }

    /// The place of the only instance of this name that makes a font.
    fn instance(&self, name: &str) -> Option<usize> {
        let mut same = self.font.instances.iter().enumerate().filter(|(_, one)| one.makes_static_font() && one.name == name);
        same.next().map(|(at, _)| at).filter(|_| same.next().is_none())
    }

    /// Whether the exported font of this name is the variable one, which has the same tables as the styles beside it.
    fn is_variable(&self, name: &str) -> bool {
        let mut styles = self.font.instances.iter().filter(|one| Instance::makes_static_font(one)).peekable();
        styles.peek().is_some() && !styles.any(|one| one.name == name)
    }
}

/// The results of one check while they are read.
#[derive(Default)]
struct Reading {
    /// Where the unit of each key stands. An ignored one is another than an open one.
    places: HashMap<(bool, String), usize>,
    /// What the styles have, by the field and the kind of mistake.
    in_styles: HashSet<String>,
    /// What only the variable font showed so far.
    variable: Vec<(String, bool, String, Unit)>,
}

/// The results by check: errors first, then warnings, then hints, each in the order the engine gives them.
pub fn kinds(report: &Value, labels: &HashMap<&str, &str>, font: &Font, ignored: &Value) -> Vec<Kind> {
    let styles = Styles::new(font, report);
    let mut kinds: Vec<(Kind, Reading)> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut of_check = |kinds: &mut Vec<(Kind, Reading)>, check: &str| {
        *places.entry(check.to_owned()).or_insert_with(|| {
            let label = labels.get(check).map_or(check, |label| label).to_owned();
            kinds.push((Kind { check: check.to_owned(), label, severity: HINT, ..Kind::default() }, Reading::default()));
            kinds.len() - 1
        })
    };
    // The entries of the ignore list that a result of this run falls under.
    let mut used: HashSet<(String, Option<String>)> = HashSet::new();
    let entries: HashSet<(&str, Option<&str>)> =
        list(ignored, "entries").map(|one| (word(one, "check"), one.get("glyph").and_then(Value::as_str))).collect();
    for result in list(report, "results") {
        let check = word(result, "check");
        let at = of_check(&mut kinds, check);
        let Some((kind, reading)) = kinds.get_mut(at) else { continue };
        let told = readable(word(result, "message"), font);
        let glyph = result.get("location").map(|place| word(place, "glyph")).filter(|glyph| !glyph.is_empty());
        let why = (result.get("ignored").and_then(Value::as_bool) == Some(true)).then(|| {
            let glyph = glyph.filter(|glyph| entries.contains(&(check, Some(glyph)))).map(str::to_owned);
            used.insert((check.to_owned(), glyph.clone()));
            Why { reason: word(result, "ignoredReason").to_owned(), date: word(result, "ignoredDate").to_owned(), glyph }
        });
        kind.severity = kind.severity.min(match word(result, "severity") {
            _ if usual(check) => HINT,
            "fail" => ERROR,
            "warn" => WARNING,
            _ => HINT,
        });
        if why.is_none() {
            let fix = result.get("fix");
            let is = |key: &str| fix.and_then(|fix| fix.get(key)).and_then(Value::as_bool) == Some(true);
            kind.repairable |= is("available");
            kind.safe |= is("available") && is("safe") && fix.is_some_and(|fix| UNLOOKED.contains(&word(fix, "id")));
        }
        let open = why.is_none();
        let One { key, shows, style, tag, right } = one(result, &styles, &told);
        if let Some(right) = right
            && !kind.right.iter().any(|other| other.style == right.style && other.field == right.field)
        {
            kind.right.push(right);
        }
        let unit = Unit { shows, told, ignored: why };
        match style {
            Some(style) if styles.is_variable(&style) => reading.variable.push((tag, open, key, unit)),
            style => {
                if style.is_some() {
                    reading.in_styles.insert(tag);
                }
                add(kind, reading, (open, key), unit);
            }
        }
    }
    // An entry that nothing falls under any more is still there to be taken away.
    for entry in list(ignored, "entries") {
        let (check, glyph) = (word(entry, "check"), entry.get("glyph").and_then(Value::as_str).map(str::to_owned));
        if used.contains(&(check.to_owned(), glyph.clone())) {
            continue;
        }
        let shows = match &glyph {
            Some(glyph) => {
                let masters = entry.get("master").and_then(Value::as_str).map(str::to_owned).into_iter().collect();
                Shows::Glyph(Spot { glyph: glyph.clone(), masters, ..Spot::default() })
            }
            None => Shows::Words { master: None, style: String::new(), metrics: false, name: None, words: Says::App("Whole font") },
        };
        let why = Why { reason: word(entry, "reason").to_owned(), date: word(entry, "date").to_owned(), glyph: glyph.clone() };
        let at = of_check(&mut kinds, check);
        if let Some((kind, reading)) = kinds.get_mut(at) {
            add(kind, reading, (false, format!("entry {}", glyph.unwrap_or_default())), Unit { shows, told: String::new(), ignored: Some(why) });
        }
    }
    let mut kinds: Vec<Kind> = kinds
        .into_iter()
        .map(|(mut kind, mut reading)| {
            for (tag, open, key, unit) in std::mem::take(&mut reading.variable) {
                if !reading.in_styles.contains(&tag) {
                    add(&mut kind, &mut reading, (open, key), unit);
                }
            }
            kind.units.sort_by_key(|unit| unit.ignored.is_some());
            kind
        })
        .collect();
    kinds.sort_by_key(|kind| kind.severity);
    kinds
}

/// Adds a unit, or only its master to the one that is there already.
fn add(kind: &mut Kind, reading: &mut Reading, key: (bool, String), unit: Unit) {
    let Some(before) = reading.places.get(&key).and_then(|at| kind.units.get_mut(*at)) else {
        reading.places.insert(key, kind.units.len());
        kind.units.push(unit);
        return;
    };
    let (Shows::Glyph(Spot { masters: before, .. }) | Shows::Pair { masters: before, .. }) = &mut before.shows else { return };
    let (Shows::Glyph(Spot { masters: more, .. }) | Shows::Pair { masters: more, .. }) = unit.shows else { return };
    for master in more {
        if !before.contains(&master) {
            before.push(master);
        }
    }
}

/// What one result comes to.
struct One {
    /// What tells it from the others of its kind. Two results with the same one are the same thing.
    key: String,
    shows: Shows,
    /// The exported font it was found in.
    style: Option<String>,
    /// What the variable font has in common with a style.
    tag: String,
    /// The style that a value is held against.
    right: Option<StyleValue>,
}

fn one(result: &Value, styles: &Styles<'_>, told: &str) -> One {
    let nothing = Value::Null;
    let place = result.get("location").unwrap_or(&nothing);
    let text = |key: &str| Some(word(place, key)).filter(|one| !one.is_empty());
    let numbers = |key: &str| list(place, key).filter_map(Value::as_f64).filter(|number| number.is_finite()).collect::<Vec<f64>>();
    let data = |key: &str| result.get("data").and_then(|data| data.get(key)).and_then(Value::as_f64).filter(|number| number.is_finite());
    let master = text("master").map(str::to_owned);
    let exported = text("font").filter(|id| !styles.sources.contains(id)).and_then(|id| styles.of.get(id).copied());
    let style = text("instance").or(exported).map(str::to_owned);
    let made = |key: String, shows: Shows| {
        // A glyph and a pair of an exported font are those of the font, whichever style they were found in.
        let own = matches!(shows, Shows::Glyph(_) | Shows::Pair { .. });
        let tag = format!("{} {} {}", word(result, "code"), word(place, "field"), place.get("nameId").map(Value::to_string).unwrap_or_default());
        One { key, shows, style: style.clone().filter(|_| !own), tag, right: None }
    };

    let sides: Vec<&str> = list(place, "pair").filter_map(Value::as_str).collect();
    if let [first, second] = sides.as_slice() {
        let direction = data("direction").unwrap_or(0.0);
        let letters = [styles.letter(first, true, direction), styles.letter(second, false, direction)];
        let sides = [(*first).to_owned(), (*second).to_owned()];
        return made(sides.join(" "), Shows::Pair { sides, letters, masters: master.into_iter().collect() });
    }

    let field = text("field");
    let setting = field.is_some() || place.get("nameId").is_some();
    if let Some(glyph) = text("glyph").filter(|_| !setting) {
        let point = match (numbers("point").as_slice(), numbers("bounds").as_slice()) {
            ([x, y], _) => Some([*x, *y]),
            (_, [x0, y0, x1, y1]) => Some([(x0 + x1) / 2.0, (y0 + y1) / 2.0]),
            _ => None,
        };
        let layer = text("layer").filter(|layer| master.as_deref() != Some(*layer)).map(str::to_owned);
        let index = |value: Option<&Value>| value.and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
        let pairs = |key: &str| list(place, key).filter_map(|pair| Some((index(pair.get(0))?, index(pair.get(1))?))).collect::<Vec<_>>();
        let spot = Spot {
            glyph: glyph.to_owned(),
            masters: master.iter().cloned().collect(),
            point,
            metric: data("metric"),
            nodes: pairs("points").into_iter().chain(pairs("segments")).collect(),
            shapes: list(place, "shapes").filter_map(|shape| index(Some(shape))).collect(),
            layer: layer.clone(),
        };
        // A place in a drawing is one of its own; what the glyph as a whole has is counted once, in however many masters.
        let key = match point {
            Some([x, y]) => format!("{glyph} {} {} {x} {y}", master.unwrap_or_default(), layer.unwrap_or_default()),
            None => glyph.to_owned(),
        };
        return made(key, Shows::Glyph(spot));
    }

    if let (Some(field), Some(name), Some(value), Some(expected)) = (field, &style, data("value").or(data("actual")), data("expected")) {
        let source = text("sourceField").and_then(|field| field.split_once("customParameters.")).map(|(_, param)| param);
        let param = source.or(Some(field).filter(|field| field.starts_with("underline"))).map(str::to_owned);
        let of = |name: &str, value: f64| StyleValue {
            style: name.to_owned(),
            instance: styles.instance(name),
            field: field.to_owned(),
            param: param.clone(),
            value,
            expected,
        };
        let against = list(place, "fonts").filter_map(Value::as_str).next().filter(|id| text("font") != Some(id));
        let right = against.and_then(|id| styles.of.get(id)).map(|name| of(name, expected));
        let shows = Shows::Style(of(name, value));
        return One { right, ..made(format!("{field} {name}"), shows) };
    }

    let whole = |key: &str| data(key).unwrap_or_default();
    // The words of the engine are for a report; a row has room for a few.
    let words = match word(result, "code") {
        "lacks-smart-dropout" => Says::App("Not switched on in prep"),
        "no-carets" => Says::NoCarets(whole("ligatures") as usize),
        "zone-without-metric" => Says::NoMetric(whole("bottom"), whole("top")),
        _ => Says::Engine(short(told)),
    };
    let key = format!("{} {} {words:?}", master.as_deref().unwrap_or_default(), style.as_deref().unwrap_or_default());
    let metrics = field.is_some_and(|field| {
        let field = field.to_ascii_lowercase();
        ["ascen", "descen", "linegap"].iter().any(|part| field.contains(part))
    });
    let name = place.get("nameId").and_then(Value::as_u64).and_then(name_field);
    made(key, Shows::Words { master, style: style.clone().unwrap_or_default(), metrics, name, words })
}

/// The field of Font Info › Font that the name record `id` is made from. The style and full names (2, 4) are those of
/// an instance.
fn name_field(id: u64) -> Option<&'static str> {
    Some(match id {
        0 => "copyrights",
        1 => "familyName",
        6 => "postscriptFontName",
        7 => "trademarks",
        8 => "manufacturers",
        9 => "designers",
        10 => "descriptions",
        11 => "manufacturerURL",
        12 => "designerURL",
        13 => "licenses",
        14 => "licenseURL",
        19 => "sampleTexts",
        _ => return None,
    })
}

/// A message without the engine's ids: masters by their names, kerning groups as groups.
fn readable(message: &str, font: &Font) -> String {
    let mut words = message.to_owned();
    for master in font.masters.iter() {
        words = words.replace(&format!("`{}`", master.id), &format!("`{}`", master.name));
    }
    for start in ["`public.kern1.", "`public.kern2.", "`@MMK_L_", "`@MMK_R_"] {
        words = words.replace(start, "`@");
    }
    words
}

/// What stands on a row whose start names the master or the style: the first sentence without that name and without what
/// follows from it.
fn short(told: &str) -> String {
    let first = told.split_once(". ").map_or(told, |(first, _)| first).trim_end_matches('.');
    let first = first.split_once(", so ").map_or(first, |(what, _)| what);
    first.strip_prefix("In master ").and_then(|rest| rest.split_once(", ")).map_or(first, |(_, rest)| rest).to_owned()
}

/// A side of a kerning pair as a person knows it.
pub fn side_name(side: &str) -> String {
    group_of(side).map_or_else(|| side.to_owned(), |group| format!("@{group}"))
}

/// The group a side names.
pub fn group_of(side: &str) -> Option<&str> {
    ["public.kern1.", "public.kern2.", "@MMK_L_", "@MMK_R_", "@"].iter().find_map(|start| side.strip_prefix(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thing that every exported font shows is one thing to repair: a glyph, and a value of the variable font beside the
    /// same one of its styles. Two places in one drawing are two.
    #[test]
    fn a_thing_is_counted_once() {
        let mut font = Font::new("Test");
        for name in ["Light", "Bold"] {
            std::sync::Arc::make_mut(&mut font.instances).push(Instance { name: name.to_owned(), ..Instance::default() });
        }
        let fonts = [("f0", "source", "Test"), ("f1", "ttf", "Light"), ("f2", "ttf", "Bold"), ("f3", "ttf", "TestVF"), ("f4", "otf", "Light")];
        let fonts: Vec<Value> = fonts.iter().map(|(id, format, name)| json!({ "id": id, "format": format, "name": name })).collect();
        let mut results = Vec::new();
        for id in ["f1", "f2", "f3", "f4"] {
            results.push(json!({ "check": "a.glyph", "severity": "warn", "location": { "font": id, "glyph": "CR" } }));
            let place = json!({ "font": id, "field": "typoAscender" });
            results.push(json!({ "check": "a.value", "severity": "fail", "code": "low", "location": place, "data": { "actual": 1, "expected": 2 } }));
        }
        for y in [10, 20] {
            let place = json!({ "font": "f0", "glyph": "a", "layer": "m0", "master": "m0", "point": [0, y] });
            results.push(json!({ "check": "a.place", "severity": "warn", "location": place }));
        }
        // Only the variable font has it.
        results.push(json!({ "check": "a.table", "severity": "warn", "message": "No table.", "location": { "font": "f3", "table": "fvar" } }));
        let report = json!({ "target": { "fonts": fonts }, "results": results });
        let kinds = kinds(&report, &HashMap::new(), &font, &json!({}));
        let counted: Vec<(&str, usize)> = kinds.iter().map(|kind| (kind.check.as_str(), kind.open())).collect();
        assert_eq!(counted, [("a.value", 2), ("a.glyph", 1), ("a.place", 2), ("a.table", 1)]);
    }
}
