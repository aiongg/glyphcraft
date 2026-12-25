//! The names that a font, its masters and its export entries state although an export would build the same ones itself:
//! full names, PostScript names, style-linked names and the like. A stated name hides the one an export builds, so a new
//! style name or family name has to reach it ([`follow`]).
//!
//! One rule decides: a stated name that is the one an export would build without it, before the edit, becomes the one an
//! export would build after it. Every other name was chosen on its own and stays; of these, the ones that a new style name
//! passed by are named to the user.
//!
//! - An export builds a name from other names that can be stated themselves (a full name from the typographic family and
//!   style), so a name is compared with what each [`Basis`] gives.
//! - Beside the names an export writes stand their usual other forms: the style without `Regular` (`News` for the Regular,
//!   and the style-linked family of a style that is its own regular), and in a full name the PostScript name.
//! - The font's own names are those of its default master. Another master or an export entry that had such a name from the
//!   font, or an entry from its master, and for which it was right keeps the one that is right for it, stated on itself, when
//!   the one above changes or its own name does. In a UFO that goes for each name its file states.
//! - The names made from the family name in any other way follow by [`crate::family_names`].
//!
//! - A copy of an export entry cannot have a chosen name that tells one font from another. Those get the ending of the copy's
//!   own name ([`FontNames::part`]).
//!
//! What an export builds is the compiler's to say, which stands above this crate: the caller hands it in ([`Build`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::master_lists::{merged_names, other_languages, records_of, states_records};
use glyphcraft_model::plist::{Str, Value};
use glyphcraft_model::{
    Family, Font, FontInfo, Instance, Master, Param, Params, Properties, Property, PropertyValue, UserData, axes, is_ufo_family, strip_instance_info,
};

use crate::MAX_FIELD_BYTES;
use crate::family_names::{
    self, FAMILY_NAMES, FOND_NAME, Form, Kept, Listed, MAX_POSTSCRIPT_NAME, NAME_ENTRY, NAME_RECORDS, NameId, Places, each, held_as, id_of, look_at,
    renamed, short_message,
};

/// The parameter that keeps a name out of an export.
const PREVENT_NAME: &str = "Prevent Name ID";
const REGULAR: &str = "Regular";
/// The parameter that names the exported file, without its extension.
const FILE_NAME: &str = "fileName";
/// Most bytes of a file name made here: file systems take 255, with the extension.
const MAX_FILE_NAME: usize = 200;
/// Bytes that hold the ending of any copy's name.
const ENDING_ROOM: usize = 32;

/// The names an export builds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// The typographic family and style, name IDs 16 and 17, also where they are not written because they repeat 1 and 2.
    pub family: String,
    pub style: String,
    /// The style-linked family and style, name IDs 1 and 2.
    pub linked_family: String,
    pub linked_style: String,
    /// Name ID 4.
    pub full: String,
    /// Name ID 6, of any length.
    pub postscript: String,
}

/// Which stated names an export builds the others from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// The stated typographic family and style, and those below.
    Typographic,
    /// Another spelling of the family or the style itself (`familyNames`, `styleNames`).
    Spelled,
    /// None: the family name of the font and the name of the master or export entry.
    Plain,
}

const BASES: [Basis; 3] = [Basis::Typographic, Basis::Spelled, Basis::Plain];

/// What the names are of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of<'a> {
    /// The master with this id.
    Master(&'a str),
    /// The export entry at this place.
    Entry(usize),
}

/// The names an export of the font builds for one of its masters or static export entries, with only the stated names of
/// the basis ([`leave_out`]). `None` for one it cannot read.
pub type Build<'a> = &'a dyn Fn(&Font, Of<'_>, Basis) -> Option<Names>;

/// What a stated name stands for in an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// The style name under another key.
    StyleName,
    Family,
    Style,
    WwsFamily,
    WwsStyle,
    LinkedFamily,
    LinkedStyle,
    Full,
    PostScript,
    Unique,
}

impl Kind {
    /// Whether an export builds other names from this one.
    fn is_basis(self) -> bool {
        matches!(self, Kind::StyleName | Kind::Family | Kind::Style)
    }
}

/// What the name under `key`, or in the entry of the name table with the name ID `id`, stands for.
fn kind_of(key: &str, id: u16) -> Option<Kind> {
    Some(match (id, key) {
        (1, _) | (0, "styleMapFamilyNames" | "styleMapFamilyName") => Kind::LinkedFamily,
        (2, _) | (0, "styleMapStyleNames" | "styleMapStyleName") => Kind::LinkedStyle,
        (3, _) | (0, "uniqueID" | "openTypeNameUniqueID") => Kind::Unique,
        (4 | 18, _)
        | (
            0,
            "postscriptFullNames"
            | "postscriptFullName"
            | "compatibleFullNames"
            | "compatibleFullName"
            | "openTypeNameCompatibleFullName"
            | FOND_NAME,
        ) => Kind::Full,
        (6 | 20, _) | (0, "postscriptFontName" | "postscriptFontNames" | "variablePostscriptFontName") => Kind::PostScript,
        (16, _) | (0, "preferredFamilyNames" | "preferredFamilyName" | "openTypeNamePreferredFamilyName") => Kind::Family,
        (17, _) | (0, "preferredSubfamilyNames" | "preferredSubfamilyName" | "openTypeNamePreferredSubfamilyName") => Kind::Style,
        (21, _) | (0, "WWSFamilyName" | "openTypeNameWWSFamilyName") => Kind::WwsFamily,
        (22, _) | (0, "WWSSubfamilyName" | "openTypeNameWWSSubfamilyName") => Kind::WwsStyle,
        (0, "styleNames" | "styleName") => Kind::StyleName,
        _ => return None,
    })
}

/// Takes the names out that an export has to build itself on `basis`. The style-linked family that a field of an export
/// entry states stays: it belongs to the entry's Link Style.
pub fn leave_out(properties: &mut Properties, params: &mut Params, of: Of<'_>, basis: Basis) {
    let stays = |key: &str| match kind_of(key, 0) {
        Some(Kind::LinkedFamily) => matches!(of, Of::Entry(_)),
        Some(Kind::Family | Kind::Style) => basis == Basis::Typographic,
        Some(Kind::StyleName) => basis != Basis::Plain,
        Some(_) => false,
        None if matches!(key, NAME_ENTRY | PREVENT_NAME) => false,
        None => basis != Basis::Plain || !matches!(key, FAMILY_NAMES | "familyName"),
    };
    properties.0.retain(|p| stays(&p.key));
    params.0.retain(|p| stays(&p.name));
}

/// A name that has to tell one font from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Distinct {
    /// Full names and unique identifiers.
    Full,
    PostScript,
    File,
}

impl Distinct {
    /// What `name` is; `None` for a family or a style name, which several fonts share.
    fn of(name: &Kept<'_>) -> Option<Self> {
        match kind_of(name.key, name.id)? {
            Kind::PostScript => Some(Distinct::PostScript),
            Kind::Full if name.key != FOND_NAME => Some(Distinct::Full),
            Kind::Unique => Some(Distinct::Full),
            _ => None,
        }
    }

    /// Most bytes of a new name.
    fn most(self) -> usize {
        match self {
            Distinct::Full => MAX_FIELD_BYTES,
            Distinct::PostScript => MAX_POSTSCRIPT_NAME,
            Distinct::File => MAX_FILE_NAME,
        }
    }

    /// The start of `text` that leaves `room` bytes free.
    fn cut(self, text: &str, room: usize) -> &str {
        let mut end = text.len().min(self.most().saturating_sub(room));
        while !text.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        text.get(..end).unwrap_or(text)
    }

    /// `text` with ` copy` or ` copy 2` at its end, cut to have room for it.
    fn with_ending(self, text: &str, ending: &str) -> String {
        let ending = if self == Distinct::Full { ending.to_string() } else { ending.replace(' ', "") };
        format!("{}{ending}", self.cut(text, ending.len()))
    }
}

/// The names stated by the export entries of a font that have to tell one font from another.
#[derive(Debug)]
pub struct FontNames {
    used: HashSet<(Distinct, String)>,
    /// The number to go on with for the names that begin alike.
    next: HashMap<(Distinct, String), usize>,
}

impl FontNames {
    pub fn of(font: &Font) -> Self {
        let mut names = HashSet::new();
        for entry in font.instances.iter() {
            look_at(&entry.properties, &entry.params, &entry.user_data, &mut |name| {
                names.extend(Distinct::of(name).map(|kind| (kind, name.text.clone())));
            });
            let files = entry.params.0.iter().filter(|p| p.name == FILE_NAME).filter_map(|p| p.value.as_str());
            names.extend(files.map(|file| (Distinct::File, file.to_string())));
        }
        FontNames { used: names, next: HashMap::new() }
    }

    /// Gives `copy`, a copy of the export entry `original` under a name of its own, new names in place of the chosen ones that
    /// have to tell one font from another: the old text with the ending of the copy's name. `followed` is the copy after
    /// [`follow`], where the names an export builds are new already; a name that it still shares with `original` was chosen.
    /// A name with text tokens says itself what it is made from and stays; a file name is exported as it is written, tokens
    /// too. Returns whether a name changed.
    pub fn part(&mut self, original: &Instance, followed: &Instance, copy: &mut Instance) -> bool {
        let ids = |entry: &Instance| {
            let mut ids = HashSet::new();
            look_at(&entry.properties, &entry.params, &entry.user_data, &mut |name| {
                if Distinct::of(name).is_some() && !name.text.trim().is_empty() && !name.text.contains("{{{") {
                    ids.insert(id_of(name));
                }
            });
            ids
        };
        let (theirs, still) = (ids(original), ids(followed));
        let own = crate::target::instance_name(copy).to_string();
        let ending = own.rfind(" copy").and_then(|at| own.get(at..)).unwrap_or(" copy");
        // A text that stands in several places gets one new text.
        let mut new: HashMap<(Distinct, String), String> = HashMap::new();
        let mut parted = |kind: Distinct, text: &str| -> Option<String> {
            let key = (kind, text.to_string());
            if let Some(text) = new.get(&key) {
                return Some(text.clone());
            }
            let first = kind.with_ending(text, ending);
            let text = if self.used.contains(&(kind, first.clone())) {
                let next = self.next.entry((kind, kind.cut(text, ENDING_ROOM).to_string())).or_insert(2);
                // One more number than there are names: one of them is free.
                let mut numbers = *next..=next.saturating_add(self.used.len());
                let (n, text) = numbers.find_map(|n| {
                    let text = kind.with_ending(text, &format!(" copy {n}"));
                    (!self.used.contains(&(kind, text.clone()))).then_some((n, text))
                })?;
                *next = n.saturating_add(1);
                text
            } else {
                first
            };
            self.used.insert((kind, text.clone()));
            new.insert(key, text.clone());
            Some(text)
        };
        let mut any = false;
        each(&mut copy.properties, &mut copy.params, &mut copy.user_data, &mut |name| {
            let id = id_of(name);
            let text = Distinct::of(name).filter(|_| theirs.contains(&id) && still.contains(&id)).and_then(|kind| parted(kind, &name.text));
            any |= text.is_some();
            text
        });
        for p in copy.params.0.iter_mut().filter(|p| p.name == FILE_NAME) {
            if let Some(text) = p.value.as_str().filter(|text| !text.trim().is_empty()).and_then(|text| parted(Distinct::File, text)) {
                p.set_value(Value::String(Str::new(text)));
                any = true;
            }
        }
        any
    }
}

/// The names built for one master or export entry.
struct Made {
    /// Its own name.
    own: String,
    /// The names on each of [`BASES`].
    on: Vec<Names>,
}

impl Made {
    fn of(font: &Font, of: Of<'_>, build: Build<'_>) -> Option<Made> {
        let own = match of {
            Of::Master(id) => font.masters.iter().find(|m| m.id == id).map(|m| font.master_name(m).to_string())?,
            Of::Entry(i) => font.instances.get(i)?.name.clone(),
        };
        let on = BASES.into_iter().map(|basis| build(font, of, basis)).collect::<Option<Vec<_>>>()?;
        Some(Made { own, on })
    }

    /// The names of `kind`, `None` for one that cannot be stated. Two [`Made`] have the same forms at the same places. A
    /// PostScript name may be stated as long as an export builds it (`any_length`), but none is written so.
    fn names(&self, kind: Kind, any_length: bool) -> Vec<Option<String>> {
        let all = |of: &dyn Fn(&Names) -> Option<String>| -> Vec<Option<String>> { self.on.iter().map(of).collect() };
        // What states the typographic names themselves is not in the names they are compared with.
        let below = |of: &dyn Fn(&Names) -> Option<String>| -> Vec<Option<String>> { self.on.iter().skip(1).map(of).collect() };
        let mut out = match kind {
            Kind::StyleName => vec![Some(self.own.clone())],
            Kind::Family => below(&|n| Some(n.family.clone())),
            Kind::Style => below(&|n| Some(n.style.clone())),
            Kind::WwsFamily => all(&|n| Some(n.family.clone())),
            Kind::WwsStyle => all(&|n| Some(n.style.clone())),
            Kind::LinkedStyle => all(&|n| Some(n.linked_style.clone())),
            Kind::LinkedFamily => [all(&|n| Some(n.linked_family.clone())), all(&|n| Some(as_regular(n)))].concat(),
            Kind::Full => [all(&|n| Some(n.full.clone())), all(&|n| Some(as_regular(n))), self.names(Kind::PostScript, any_length)].concat(),
            Kind::PostScript | Kind::Unique => {
                let short = |n: &Names| fitted(&n.postscript, &n.family);
                let whole = |n: &Names| if any_length { Some(n.postscript.clone()) } else { short(n) };
                [all(&short), all(&|n| fitted(&as_regular_postscript(n)?, &n.family)), all(&whole)].concat()
            }
        };
        for name in &mut out {
            *name = name.take().filter(|name| !name.trim().is_empty() && name.len() <= MAX_FIELD_BYTES);
        }
        out
    }
}

/// The words of a style without its last `Regular`.
fn without_regular(style: &str) -> Vec<&str> {
    let mut words: Vec<&str> = style.split_whitespace().collect();
    if let Some(at) = words.iter().rposition(|word| *word == REGULAR) {
        words.remove(at);
    }
    words
}

/// The full name without `Regular`, which is also the style-linked family of a style that is its own regular.
fn as_regular(names: &Names) -> String {
    let mut words = vec![names.family.as_str()];
    words.extend(without_regular(&names.style));
    words.join(" ")
}

/// The PostScript name without `Regular`; `None` for another style that has nothing a PostScript name can hold.
fn as_regular_postscript(names: &Names) -> Option<String> {
    let words = without_regular(&names.style).concat();
    let (family, style) = (held_as(Form::PostScript, &names.family), held_as(Form::PostScript, &words));
    if words.is_empty() { Some(family) } else { (!style.is_empty()).then(|| format!("{family}-{style}")) }
}

/// The PostScript name `name` of a style of `family` with the family cut short to the greatest length; `None` where the
/// family or the style has nothing a PostScript name can hold, or the style alone is too long.
fn fitted(name: &str, family: &str) -> Option<String> {
    let family = held_as(Form::PostScript, family);
    let rest = name.strip_prefix(family.as_str())?;
    if family.is_empty() || rest == "-" {
        return None;
    }
    let room = MAX_POSTSCRIPT_NAME.checked_sub(rest.chars().count()).filter(|room| *room > 0)?;
    Some(format!("{}{rest}", family.chars().take(room).collect::<String>()))
}

/// Whether `text` is a name of `kind` in `names`. Files write the style-linked style with or without capitals.
fn is_name(kind: Kind, name: Option<&str>, text: &str) -> bool {
    name.is_some_and(|name| if kind == Kind::LinkedStyle { name.eq_ignore_ascii_case(text) } else { name == text })
}

/// The name an export builds after the edit in place of the stated name `text` of `kind`, where it built that very name
/// before; `None` for a name that was not built.
fn next(kind: Kind, text: &str, before: &Made, after: &Made) -> Option<String> {
    // A name with text tokens says itself what it is made from.
    if text.contains("{{{") {
        return None;
    }
    let find = |kind: Kind, text: &str| {
        let (old, new) = (before.names(kind, true), after.names(kind, false));
        old.iter().zip(new).find_map(|(old, new)| new.filter(|_| is_name(kind, old.as_deref(), text)))
    };
    match kind {
        Kind::Unique => {
            let parts: Vec<Option<String>> = text.split(';').map(|part| find(Kind::Full, part)).collect();
            parts.iter().any(Option::is_some).then(|| {
                let texts: Vec<String> = text.split(';').zip(parts).map(|(old, new)| new.unwrap_or_else(|| old.to_string())).collect();
                texts.join(";")
            })
        }
        Kind::LinkedStyle => {
            let small = !text.chars().any(char::is_uppercase);
            find(kind, text).map(|name| if small { name.to_lowercase() } else { name })
        }
        _ => find(kind, text),
    }
}

/// What to tell the user.
#[derive(Default)]
struct Said {
    stay: Listed,
    short: Listed,
}

/// One edit as the names of one font, master or export entry see it.
struct Edit<'a> {
    before: &'a Made,
    after: &'a Made,
    /// The family name of the font before and after.
    family: (&'a str, &'a str),
    /// What the names are of, for the user.
    of: &'a str,
}

impl Edit<'_> {
    /// The new text of the name `text`; `None` where it stays.
    fn rename(&self, kind: Kind, form: Form, text: &str) -> Option<String> {
        let (from, to) = self.family;
        let by_family = || if from == to { None } else { renamed(form, text, from, to) };
        next(kind, text, self.before, self.after).or_else(by_family)
    }

    /// Whether `text` was a name of `kind` that an export built before the edit.
    fn was_built(&self, kind: Kind, text: &str) -> bool {
        self.before.names(kind, true).iter().any(|name| is_name(kind, name.as_deref(), text))
    }

    /// Whether the PostScript name `text`, one of those after the edit, has a family that had to be shortened.
    fn is_short(&self, kind: Kind, form: Form, text: &str) -> bool {
        let mut families = self.after.on.iter().map(|n| n.family.as_str()).chain([self.family.1]);
        kind == Kind::PostScript && !families.any(|family| text.starts_with(&held_as(form, family)))
    }

    /// Whether the new style name gives an export another name of `kind` than `text`, which stays.
    fn passes_by(&self, kind: Kind, text: &str) -> bool {
        let styles = |made: &Made| -> Vec<String> { made.on.iter().map(|n| n.style.clone()).chain([made.own.clone()]).collect() };
        let of_style = !matches!(kind, Kind::Unique | Kind::Family | Kind::WwsFamily);
        if !of_style || text.trim().is_empty() || text.contains("{{{") || styles(self.before) == styles(self.after) {
            return false;
        }
        let now = self.after.names(kind, true);
        self.before.names(kind, true) != now && !now.iter().any(|name| is_name(kind, name.as_deref(), text))
    }

    /// The new texts of the names in `now` that stood in `old`. `basis` says whether those are meant that others are built
    /// from. In an `entry`, the style-linked family that a field states is left out: Link Style keeps it.
    fn renames(&self, old: Places<'_>, now: Places<'_>, basis: bool, entry: bool, said: &mut Said) -> HashMap<NameId, String> {
        let mut stood = HashSet::new();
        look_at(old.0, old.1, old.2, &mut |name| {
            stood.insert(id_of(name));
        });
        let mut out = HashMap::new();
        look_at(now.0, now.1, now.2, &mut |name| {
            let Some(kind) = kind_of(name.key, name.id).filter(|kind| kind.is_basis() == basis) else { return };
            // A name the edit wrote anew is the user's word.
            if entry && kind == Kind::LinkedFamily && name.id == 0 || !stood.contains(&id_of(name)) {
                return;
            }
            let new = self.rename(kind, name.form, &name.text);
            if new.is_none() && !name.off && self.passes_by(kind, &name.text) {
                said.stay.add(name, self.of);
            }
            let Some(new) = new.filter(|new| *new != name.text) else { return };
            if self.is_short(kind, name.form, &new) {
                said.short.add(&Kept { text: new.clone(), ..*name }, self.of);
            }
            out.insert(id_of(name), new);
        });
        out
    }

    /// Renames the names in copies of the fields or parameters above; where Link Style keeps them (`linked`), by the family
    /// name alone. Whether they are the ones that are right here. One that was right and has no new form is named to the user.
    fn rename_copies(&self, properties: &mut Properties, params: &mut Params, linked: bool, said: &mut Said) -> bool {
        let (from, to) = self.family;
        let mut built = linked;
        each(properties, params, &mut UserData::default(), &mut |name| {
            if linked {
                return renamed(name.form, &name.text, from, to);
            }
            let kind = kind_of(name.key, name.id)?;
            let was_built = self.was_built(kind, &name.text);
            // One that was right and has no new form stays, also where the one above changes.
            built |= was_built || next(kind, &name.text, self.before, self.after).is_some();
            let new = self.rename(kind, name.form, &name.text);
            if new.is_none() && was_built && self.passes_by(kind, &name.text) {
                said.stay.add(name, self.of);
            }
            new
        });
        built
    }
}

fn write(new: &HashMap<NameId, String>, properties: &mut Properties, params: &mut Params, user_data: &mut UserData) {
    each(properties, params, user_data, &mut |name| new.get(&id_of(name)).cloned());
}

/// What tells the names of one [`Kind`] apart that do not hide each other in an export.
fn variant(key: &str) -> u8 {
    match key {
        "compatibleFullNames" | "compatibleFullName" | "openTypeNameCompatibleFullName" => 1,
        FOND_NAME => 2,
        "variablePostscriptFontName" => 3,
        _ => 0,
    }
}

/// Whether the keys `a` and `b` state the same name.
fn is_same_name(a: &str, b: &str) -> bool {
    kind_of(a, 0).is_some() && kind_of(a, 0) == kind_of(b, 0) && variant(a) == variant(b)
}

/// The numbers of an entry of the name table (name ID, platform, encoding, language), those it leaves out as an export
/// reads them. Of two entries with the same numbers the later one counts.
type Row = [u16; 4];

fn row_of(p: &Param) -> Option<Row> {
    if p.disabled || p.name != NAME_ENTRY {
        return None;
    }
    let (head, _) = p.value.as_str()?.split_once(';')?;
    let numbers: Vec<u16> = head.split_whitespace().filter_map(crate::value::entry_number).take(5).collect();
    Some(match *numbers.as_slice() {
        [id] | [id, 3] => [id, 3, 1, 0x409],
        [id, 1] => [id, 1, 0, 0],
        [id, platform, encoding] => [id, platform, encoding, 0],
        [id, platform, encoding, language] => [id, platform, encoding, language],
        _ => return None,
    })
}

/// The names a font, a master or an export entry states in its fields and parameters.
#[derive(Clone, Debug, Default, PartialEq)]
struct Stated {
    properties: Properties,
    params: Params,
}

impl Stated {
    fn of(properties: &Properties, params: &Params) -> Self {
        Stated {
            properties: Properties(properties.0.iter().filter(|p| kind_of(&p.key, 0).is_some()).cloned().collect()),
            params: Params(params.0.iter().filter(|p| !p.disabled && (p.name == NAME_ENTRY || kind_of(&p.name, 0).is_some())).cloned().collect()),
        }
    }

    fn is_empty(&self) -> bool {
        self.properties.0.is_empty() && self.params.0.is_empty()
    }

    fn has(&self, key: &str) -> bool {
        self.properties.0.iter().any(|p| is_same_name(&p.key, key)) || self.params.0.iter().any(|p| is_same_name(&p.name, key))
    }

    fn row(&self, row: Row) -> Option<&Param> {
        self.params.0.iter().rfind(|p| row_of(p) == Some(row))
    }

    /// These names with those of `own` in their place.
    fn under(mut self, own: Stated) -> Self {
        self.properties.0.retain(|p| !own.has(&p.key));
        self.params.0.retain(|p| row_of(p).map_or_else(|| !own.has(&p.name), |row| own.row(row).is_none()));
        self.properties.0.extend(own.properties.0);
        self.params.0.extend(own.params.0);
        self
    }
}

/// Whether the UFO the master was read from states the name of `key`, or in its name records the one of `row`; `None` for
/// a master that has no UFO.
fn file_states(font: &Font, master: &Master, key: &str, row: Option<Row>) -> Option<bool> {
    if !is_ufo_family(font.source.format) {
        return None;
    }
    master.extra.get(Family::Ufo, "metainfo.plist")?;
    let Some(info) = master.extra.get(Family::Ufo, "fontinfo.plist").and_then(Value::as_dict) else { return Some(false) };
    let Some(row) = row else { return Some(info.entries.iter().any(|(stated, _)| is_same_name(stated.as_str(), key))) };
    let numbers = ["nameID", "platformID", "encodingID", "languageID"].into_iter().zip(row);
    let is_row = |record: &Value| {
        let number = |key: &str| record.as_dict().and_then(|record| record.get(key)).and_then(Value::as_num).map(|n| n.as_f64());
        numbers.clone().all(|(key, n)| number(key) == Some(f64::from(n)))
    };
    Some(info.get(NAME_RECORDS).and_then(Value::as_array).is_some_and(|records| records.items.iter().any(is_row)))
}

/// The names a master or an export entry takes from above.
struct Above<'a> {
    before: &'a Stated,
    /// As the edit left them. One that differs from `before` is the user's word, for all below.
    edited: &'a Stated,
    /// With what [`follow`] did to them since.
    now: &'a Stated,
}

/// The names that a master or an export entry, which states `own` itself, had from above and has to state itself from here
/// on, because the ones above are no longer right for it, or never were for its new name. `file` says whether its file states
/// a name ([`file_states`]). An `entry` keeps the style-linked family of a field but for the family name in it.
fn own_names(
    above: &Above<'_>,
    own: &Stated,
    edit: &Edit<'_>,
    basis: bool,
    entry: bool,
    file: &dyn Fn(&str, Option<Row>) -> Option<bool>,
    said: &mut Said,
) -> Stated {
    let mut out = Stated::default();
    let linked = |key: &str| entry && kind_of(key, 0) == Some(Kind::LinkedFamily);
    // What an entry has as its style-linked family goes into its other names.
    let meant = |key: &str| if linked(key) { basis } else { kind_of(key, 0).is_some_and(|kind| kind.is_basis() == basis) };
    for p in above.before.properties.0.iter().filter(|p| meant(&p.key) && !own.has(&p.key)) {
        let (in_file, Some(theirs)) = (file(&p.key, None), above.now.properties.get(&p.key)) else { continue };
        if in_file == Some(false) || above.edited.properties.get(&p.key).is_none_or(|edited| edited.value != p.value) {
            continue;
        }
        let mut copy = Properties(vec![p.clone()]);
        let built = edit.rename_copies(&mut copy, &mut Params::default(), linked(&p.key), said);
        out.properties.0.extend(copy.0.into_iter().filter(|copy| (built || in_file == Some(true)) && copy.value != theirs.value));
    }
    for p in above.before.params.0.iter().filter(|p| meant(&p.name) && !own.has(&p.name)) {
        let named = |stated: &Stated| stated.params.0.iter().find(|q| q.name == p.name).cloned();
        let (in_file, Some(theirs)) = (file(&p.name, None), named(above.now)) else { continue };
        if in_file == Some(false) || named(above.edited).is_none_or(|edited| edited.value != p.value) {
            continue;
        }
        let mut copy = Params(vec![p.clone()]);
        let built = edit.rename_copies(&mut Properties::default(), &mut copy, linked(&p.name), said);
        out.params.0.extend(copy.0.into_iter().filter(|copy| (built || in_file == Some(true)) && copy.value != theirs.value));
    }
    // An export builds no name from the entries of the name table.
    for p in above.before.params.0.iter().filter(|_| !basis) {
        let Some(row) = row_of(p).filter(|row| own.row(*row).is_none()) else { continue };
        let (in_file, Some(theirs)) = (file(NAME_ENTRY, Some(row)), above.now.row(row)) else { continue };
        if in_file == Some(false) || above.edited.row(row).is_none_or(|edited| edited.value != p.value) {
            continue;
        }
        let mut copy = Params(vec![p.clone()]);
        let built = edit.rename_copies(&mut Properties::default(), &mut copy, false, said);
        out.params.0.extend(copy.0.into_iter().filter(|copy| (built || in_file == Some(true)) && copy.value != theirs.value));
    }
    look_at(&out.properties, &out.params, &UserData::default(), &mut |name| {
        let is_new = |kind: &Kind| !edit.was_built(*kind, &name.text) && edit.is_short(*kind, name.form, &name.text);
        if kind_of(name.key, name.id).filter(is_new).is_some() {
            said.short.add(name, edit.of);
        }
    });
    out
}

/// Whether the master `m` of a UFO or a designspace states name records, which then take the place of all of the font's
/// ([`glyphcraft_model::master_lists`]).
fn has_records(font: &Font, m: &Master) -> bool {
    is_ufo_family(font.source.format) && states_records(&m.properties, &m.params)
}

/// What a UFO's master, which states `own` so far, states from here on: `new`, names it had from the font (`info` and `now`).
/// Where it has name records of its own (`has_records`), or none of the new names differs in a record, their other languages
/// are left out. Else it states every record it had from the font.
fn with_records(info: &FontInfo, now: &Stated, own: &Stated, has_records: bool, mut new: Stated) -> Stated {
    let same = |p: &Property| now.properties.get(&p.key).is_some_and(|q| other_languages(p).eq(other_languages(q)));
    if !has_records && (new.params.0.iter().any(|p| p.name == NAME_ENTRY) || !new.properties.0.iter().all(same)) {
        let states = |names: &Stated, key: &str| names.properties.get(key).is_some_and(|p| other_languages(p).next().is_some());
        let rows = records_of(info, |key| states(own, key) || states(&new, key));
        return Stated { params: Params(rows), ..Stated::default() }.under(new);
    }
    for p in &mut new.properties.0 {
        let others: Vec<String> = other_languages(p).map(|l| l.language.clone()).collect();
        if let PropertyValue::Localized(values) = &mut p.value {
            values.retain(|l| !others.contains(&l.language));
        }
    }
    new.properties.0.retain(|p| p.default_value().is_some() && now.properties.value(&p.key) != p.default_value());
    new
}

fn states_names(properties: &Properties, params: &Params, user_data: &UserData) -> bool {
    let mut any = false;
    look_at(properties, params, user_data, &mut |name| any |= kind_of(name.key, name.id).is_some());
    any
}

/// The names of the font and of its masters.
fn follow_masters(before: &Font, font: &mut Font, build: Build<'_>, said: &mut Said) {
    let info = |font: &Font| states_names(&font.info.properties, &font.info.params, &font.info.user_data);
    if !info(before) && !before.masters.iter().any(|m| states_names(&m.properties, &m.params, &m.user_data)) {
        return;
    }
    let (from, to) = (before.family_name.trim().to_string(), font.family_name.trim().to_string());
    let same = |a: &Master, b: &Master| (&a.id, &a.name, &a.properties, &a.params) == (&b.id, &b.name, &b.properties, &b.params);
    let same_masters = before.masters.len() == font.masters.len() && before.masters.iter().zip(font.masters.iter()).all(|(a, b)| same(a, b));
    if same_masters && from == to && before.info == font.info {
        return;
    }
    let Some(default) = axes::default_source(font).or_else(|| font.masters.first()).map(|m| m.id.clone()) else { return };
    let ids: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
    let was: HashMap<&str, Made> = ids.iter().filter_map(|id| Some((id.as_str(), Made::of(before, Of::Master(id), build)?))).collect();
    let family = (from.as_str(), to.as_str());
    let above = Stated::of(&before.info.properties, &before.info.params);
    let edited = Stated::of(&font.info.properties, &font.info.params);
    for basis in [true, false] {
        if let Some(old) = was.get(default.as_str())
            && let Some(now) = Made::of(font, Of::Master(&default), build)
        {
            let edit = Edit { before: old, after: &now, family, of: "the font" };
            let (old, now) = (&before.info, &font.info);
            let old = (&old.properties, &old.params, &old.user_data);
            let new = edit.renames(old, (&now.properties, &now.params, &now.user_data), basis, false, said);
            if !new.is_empty() {
                let info = Arc::make_mut(&mut font.info);
                write(&new, &mut info.properties, &mut info.params, &mut info.user_data);
            }
        }
        let now_above = Stated::of(&font.info.properties, &font.info.params);
        let above = Above { before: &above, edited: &edited, now: &now_above };
        for (i, id) in ids.iter().enumerate() {
            let (Some(old), Some(now)) = (before.masters.iter().find(|m| m.id == *id), font.masters.get(i)) else { continue };
            if same(old, now) && before.info == font.info && from == to {
                continue;
            }
            let (Some(was), Some(made)) = (was.get(id.as_str()), Made::of(font, Of::Master(id), build)) else { continue };
            let of = format!("the master `{}`", now.name);
            let edit = Edit { before: was, after: &made, family, of: &of };
            let places = (&now.properties, &now.params, &now.user_data);
            let new = edit.renames((&old.properties, &old.params, &old.user_data), places, basis, false, said);
            let mut own = Stated::default();
            if *id != default {
                let states = Stated::of(&now.properties, &now.params);
                // Beside entries of its own it has none of the font's.
                let has_records = has_records(font, now);
                let file = |key: &str, row: Option<Row>| if has_records && row.is_some() { Some(false) } else { file_states(font, now, key, row) };
                own = own_names(&above, &states, &edit, basis, false, &file, said);
                if is_ufo_family(font.source.format) {
                    own = with_records(&font.info, above.now, &states, has_records, own);
                }
            }
            if (!new.is_empty() || !own.is_empty())
                && let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i)
            {
                write(&new, &mut m.properties, &mut m.params, &mut m.user_data);
                m.properties.0.extend(own.properties.0);
                m.params.0.extend(own.params.0);
            }
        }
    }
}

/// The names the static export entry `i` of `now` takes from the font and its master in `font`: that font itself, or the
/// one before the edit. An entry between masters takes the font's.
fn above_entry(font: &Font, now: &Font, i: usize) -> Stated {
    let mut out = Stated::of(&font.info.properties, &font.info.params);
    let (ufo, lone) = (is_ufo_family(font.source.format), font.masters.len() == 1);
    let place = now.instances.get(i).and_then(|entry| now.master_at(&entry.location.in_order(&now.axes)));
    if (lone || !ufo)
        && let Some(master) = place.and_then(|place| font.masters.iter().find(|m| m.id == place.id))
    {
        if has_records(font, master) {
            out.params.0.retain(|p| p.name != NAME_ENTRY);
            out.properties = merged_names(&out.properties, &Properties::default(), true);
        }
        out = out.under(Stated::of(&master.properties, &master.params));
    }
    if ufo {
        strip_instance_info(&mut out.properties, &mut out.params, lone);
    }
    out
}

/// The style names called `from` that an entry has from above under another key, called `to`. One the edit changed is the
/// user's word.
fn style_names_from_above(before: &Stated, now: &Stated, from: &str, to: &str) -> Stated {
    let is_style = |key: &str| kind_of(key, 0) == Some(Kind::StyleName);
    let mut new = Stated {
        properties: Properties(now.properties.0.iter().filter(|p| is_style(&p.key) && before.properties.0.contains(p)).cloned().collect()),
        params: Params(now.params.0.iter().filter(|p| is_style(&p.name) && before.params.0.contains(p)).cloned().collect()),
    };
    let old = new.clone();
    each(&mut new.properties, &mut new.params, &mut UserData::default(), &mut |name| (name.text == from).then(|| to.to_string()));
    new.properties.0.retain(|p| !old.properties.0.contains(p));
    new.params.0.retain(|p| !old.params.0.contains(p));
    new
}

/// The style names that export entries state under another key, for the entries that got a new name: Link Style reads them,
/// so they go before it. An entry that takes such a name from the font or its master states the new one itself. [`follow`]
/// does the rest.
pub fn follow_style_names(before: &Font, font: &mut Font) {
    if before.instances.len() != font.instances.len() {
        return;
    }
    for i in 0..font.instances.len() {
        let (Some(old), Some(now)) = (before.instances.get(i), font.instances.get(i)) else { continue };
        if old.name == now.name || old.name.trim().is_empty() || now.name.trim().is_empty() {
            continue;
        }
        let (from, to) = (old.name.clone(), now.name.clone());
        let mut stood = HashSet::new();
        look_at(&old.properties, &old.params, &old.user_data, &mut |name| {
            stood.insert(id_of(name));
        });
        let goes = |name: &Kept<'_>| kind_of(name.key, name.id) == Some(Kind::StyleName) && name.text == from && stood.contains(&id_of(name));
        let mut any = false;
        look_at(&now.properties, &now.params, &now.user_data, &mut |name| any |= goes(name));
        if any && let Some(entry) = Arc::make_mut(&mut font.instances).get_mut(i) {
            each(&mut entry.properties, &mut entry.params, &mut entry.user_data, &mut |name| goes(name).then(|| to.clone()));
        }
        let new = style_names_from_above(&above_entry(before, font, i), &above_entry(font, font, i), &from, &to);
        if !new.is_empty()
            && let Some(entry) = Arc::make_mut(&mut font.instances).get_mut(i)
        {
            let own = Stated::of(&entry.properties, &entry.params);
            entry.properties.0.extend(new.properties.0.into_iter().filter(|p| !own.has(&p.key)));
            entry.params.0.extend(new.params.0.into_iter().filter(|p| !own.has(&p.name)));
        }
    }
}

/// The names of the static export entries. `edited` is the font as the edit left it, before [`follow_masters`]. A variable
/// font takes the names of the default master.
fn follow_entries(before: &Font, edited: &Font, font: &mut Font, build: Build<'_>, said: &mut Said) {
    // Entries that were added or taken out are not told apart from the others by their place.
    if before.instances.len() != font.instances.len() {
        return;
    }
    let (from, to) = (before.family_name.trim().to_string(), font.family_name.trim().to_string());
    let same_font = from == to && before.info == font.info;
    fn says(i: &Instance) -> impl PartialEq + '_ {
        (&i.name, i.is_bold, i.is_italic, &i.link_style, &i.properties, &i.params, &i.user_data)
    }
    for i in 0..font.instances.len() {
        let (Some(old), Some(now)) = (before.instances.get(i), font.instances.get(i)) else { continue };
        let (above, edited, now_above) = (above_entry(before, font, i), above_entry(edited, font, i), above_entry(font, font, i));
        let above = Above { before: &above, edited: &edited, now: &now_above };
        if same_font && above.before == above.now && says(old) == says(now) {
            continue;
        }
        if above.before.is_empty() && !states_names(&now.properties, &now.params, &now.user_data) {
            continue;
        }
        let Some(was) = Made::of(before, Of::Entry(i), build) else { continue };
        let of = format!("the instance `{}`", crate::target::instance_name(now));
        for basis in [true, false] {
            let (Some(made), Some(now)) = (Made::of(font, Of::Entry(i), build), font.instances.get(i)) else { continue };
            let edit = Edit { before: &was, after: &made, family: (&from, &to), of: &of };
            let places = (&now.properties, &now.params, &now.user_data);
            let new = edit.renames((&old.properties, &old.params, &old.user_data), places, basis, true, said);
            let own = own_names(&above, &Stated::of(&now.properties, &now.params), &edit, basis, true, &|_, _| None, said);
            if (!new.is_empty() || !own.is_empty())
                && let Some(entry) = Arc::make_mut(&mut font.instances).get_mut(i)
            {
                write(&new, &mut entry.properties, &mut entry.params, &mut entry.user_data);
                entry.properties.0.extend(own.properties.0);
                entry.params.0.extend(own.params.0);
            }
        }
    }
}

/// After an edit that gave the font, a master or an export entry another name: every stated name that an export would have
/// built itself becomes the one it builds now ([`crate::made_names`]), and those made from the family name follow it
/// ([`family_names::follow`]). `before` is the font before the edit, its export entries in the order they have in `font`;
/// its drawings are not read.
///
/// Returns what to tell the user: the names that stay and do not go with the new name, and the PostScript names whose
/// family had to be shortened.
#[must_use]
pub fn follow(before: &Font, font: &mut Font, build: Build<'_>) -> Vec<String> {
    let mut said = Said::default();
    follow_style_names(before, font);
    let edited = font.clone();
    follow_masters(before, font, build, &mut said);
    follow_entries(before, &edited, font, build, &mut said);
    let stay = said.stay.message("these names are not made from the old style name and stay as they are");
    let mut out: Vec<String> = stay.into_iter().chain(short_message(said.short)).collect();
    out.extend(family_names::follow(before, font));
    out
}
