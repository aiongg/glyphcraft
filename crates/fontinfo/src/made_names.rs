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
//! - The font's own names are those of its default master. A master of a UFO or a source that has the same name in its own
//!   right keeps the one that is right for it, stated on the master, when the font's changes.
//! - The names made from the family name in any other way follow by [`crate::family_names`].
//!
//! What an export builds is the compiler's to say, which stands above this crate: the caller hands it in ([`Build`]).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::plist::Value;
use glyphcraft_model::{Family, Font, Instance, Master, Param, Params, Properties, Property, UserData, axes, is_ufo_family};

use crate::MAX_FIELD_BYTES;
use crate::family_names::{
    self, FAMILY_NAMES, FOND_NAME, Form, Kept, Listed, MAX_POSTSCRIPT_NAME, NAME_ENTRY, NAME_RECORDS, NameId, Places, each, held_as, id_of, look_at,
    renamed, short_message,
};

/// The parameter that keeps a name out of an export.
const PREVENT_NAME: &str = "Prevent Name ID";
const REGULAR: &str = "Regular";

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

    /// The names of `kind`, `None` for one that cannot be stated. Two [`Made`] have the same forms at the same places.
    fn names(&self, kind: Kind) -> Vec<Option<String>> {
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
            Kind::Full => [all(&|n| Some(n.full.clone())), all(&|n| Some(as_regular(n))), self.names(Kind::PostScript)].concat(),
            Kind::PostScript | Kind::Unique => {
                [all(&|n| fitted(&n.postscript, &n.family)), all(&|n| fitted(&as_regular_postscript(n)?, &n.family))].concat()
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
        let (old, new) = (before.names(kind), after.names(kind));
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
}

impl Edit<'_> {
    /// The new text of the name `text`; `None` where it stays.
    fn rename(&self, kind: Kind, form: Form, text: &str) -> Option<String> {
        let (from, to) = self.family;
        let by_family = || if from == to { None } else { renamed(form, text, from, to) };
        next(kind, text, self.before, self.after).or_else(by_family)
    }

    /// Whether the new style name gives an export another name of `kind` than `text`, which stays.
    fn passes_by(&self, kind: Kind, text: &str) -> bool {
        let styles = |made: &Made| -> Vec<String> { made.on.iter().map(|n| n.style.clone()).chain([made.own.clone()]).collect() };
        if kind == Kind::Unique || text.trim().is_empty() || text.contains("{{{") || styles(self.before) == styles(self.after) {
            return false;
        }
        let now = self.after.names(kind);
        self.before.names(kind) != now && !now.iter().any(|name| is_name(kind, name.as_deref(), text))
    }

    /// The new texts of the names in `now` that stood in `old`. `basis` says whether those are meant that others are built
    /// from. In an `entry`, the style-linked family that a field states is left out: Link Style keeps it.
    fn renames(&self, old: Places<'_>, now: Places<'_>, basis: bool, entry: bool, of: &str, said: &mut Said) -> HashMap<NameId, String> {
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
            let built = next(kind, &name.text, self.before, self.after);
            let new = self.rename(kind, name.form, &name.text);
            let text = new.as_ref().unwrap_or(&name.text);
            if built.is_none() && !name.off && self.passes_by(kind, text) {
                said.stay.add(&Kept { text: text.clone(), ..*name }, of);
            }
            let Some(new) = new.filter(|new| *new != name.text) else { return };
            let mut families = self.after.on.iter().map(|n| n.family.as_str()).chain([self.family.1]);
            if kind == Kind::PostScript && !families.any(|family| new.starts_with(&held_as(name.form, family))) {
                said.short.add(&Kept { text: new.clone(), ..*name }, of);
            }
            out.insert(id_of(name), new);
        });
        out
    }

    /// Renames the names in copies of the font's fields or parameters. Whether an export would build one of them.
    fn rename_copies(&self, properties: &mut Properties, params: &mut Params) -> bool {
        let mut built = false;
        each(properties, params, &mut UserData::default(), &mut |name| {
            let kind = kind_of(name.key, name.id)?;
            built |= next(kind, &name.text, self.before, self.after).is_some();
            self.rename(kind, name.form, &name.text)
        });
        built
    }
}

fn write(new: &HashMap<NameId, String>, properties: &mut Properties, params: &mut Params, user_data: &mut UserData) {
    each(properties, params, user_data, &mut |name| new.get(&id_of(name)).cloned());
}

/// Whether the keys `a` and `b` state the same name.
fn is_same_name(a: &str, b: &str) -> bool {
    let entries = |key: &str| matches!(key, NAME_ENTRY | NAME_RECORDS);
    if entries(b) { entries(a) } else { kind_of(a, 0).is_some() && kind_of(a, 0) == kind_of(b, 0) }
}

/// Whether the UFO the master was read from states the name of `key`; `None` for a master that has no UFO.
fn file_states(font: &Font, master: &Master, key: &str) -> Option<bool> {
    if !is_ufo_family(font.source.format) {
        return None;
    }
    master.extra.get(Family::Ufo, "metainfo.plist")?;
    let info = master.extra.get(Family::Ufo, "fontinfo.plist").and_then(Value::as_dict);
    Some(info.is_some_and(|info| info.entries.iter().any(|(stated, _)| is_same_name(stated.as_str(), key))))
}

/// The names the master `now` had from the font and has to state itself from here on, because the font's became others than
/// are right for it. `renamed` are the keys of the font's names that were renamed; one the edit itself gave the font is
/// every master's.
fn own_names(before: &Font, font: &Font, now: &Master, edit: &Edit<'_>, basis: bool, renamed: &HashSet<String>) -> (Vec<Property>, Vec<Param>) {
    let (mut properties, mut params) = (Vec::new(), Vec::new());
    // Whether the master has the font's name of `key`: `None` if not, else whether its file states it.
    let has = |key: &str| {
        let own =
            now.properties.0.iter().any(|p| is_same_name(&p.key, key)) || now.params.0.iter().any(|p| !p.disabled && is_same_name(&p.name, key));
        let states = file_states(font, now, key);
        (!own && states != Some(false)).then_some(states == Some(true))
    };
    let meant = |key: &str| if key == NAME_ENTRY { !basis } else { kind_of(key, 0).is_some_and(|kind| kind.is_basis() == basis) };
    for p in before.info.properties.0.iter().filter(|p| meant(&p.key)) {
        let (Some(in_file), Some(theirs)) = (has(&p.key), font.info.properties.get(&p.key)) else { continue };
        if theirs.value != p.value && !renamed.contains(&p.key) {
            continue;
        }
        let mut copy = Properties(vec![p.clone()]);
        let built = edit.rename_copies(&mut copy, &mut Params::default());
        properties.extend(copy.0.into_iter().filter(|own| (built || in_file) && own.value != theirs.value));
    }
    let mut seen = HashSet::new();
    for p in before.info.params.0.iter().filter(|p| meant(&p.name)) {
        // The entries of the name table share a key, and a master that states one states them all.
        if !seen.insert(p.name.as_str()) {
            continue;
        }
        let Some(in_file) = has(&p.name) else { continue };
        let rows = |font: &Font| Params(font.info.params.0.iter().filter(|q| q.name == p.name).cloned().collect());
        let (mut copy, theirs) = (rows(before), rows(font));
        if copy != theirs && !renamed.contains(&p.name) {
            continue;
        }
        let built = edit.rename_copies(&mut Properties::default(), &mut copy);
        if (built || in_file) && !theirs.0.is_empty() && copy != theirs {
            params.extend(copy.0);
        }
    }
    (properties, params)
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
    for basis in [true, false] {
        let mut renamed: HashSet<String> = HashSet::new();
        if let Some(old) = was.get(default.as_str())
            && let Some(now) = Made::of(font, Of::Master(&default), build)
        {
            let edit = Edit { before: old, after: &now, family };
            let (old, now) = (&before.info, &font.info);
            let old = (&old.properties, &old.params, &old.user_data);
            let new = edit.renames(old, (&now.properties, &now.params, &now.user_data), basis, false, "the font", said);
            if !new.is_empty() {
                renamed.extend(new.keys().map(|(_, _, key, _, _)| key.clone()));
                let info = Arc::make_mut(&mut font.info);
                write(&new, &mut info.properties, &mut info.params, &mut info.user_data);
            }
        }
        for (i, id) in ids.iter().enumerate() {
            let (Some(old), Some(now)) = (before.masters.iter().find(|m| m.id == *id), font.masters.get(i)) else { continue };
            if same(old, now) && before.info == font.info && from == to {
                continue;
            }
            let (Some(was), Some(made)) = (was.get(id.as_str()), Made::of(font, Of::Master(id), build)) else { continue };
            let edit = Edit { before: was, after: &made, family };
            let of = format!("the master `{}`", now.name);
            let places = (&now.properties, &now.params, &now.user_data);
            let new = edit.renames((&old.properties, &old.params, &old.user_data), places, basis, false, &of, said);
            let own = if *id == default { (Vec::new(), Vec::new()) } else { own_names(before, font, now, &edit, basis, &renamed) };
            if (!new.is_empty() || !own.0.is_empty() || !own.1.is_empty())
                && let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i)
            {
                write(&new, &mut m.properties, &mut m.params, &mut m.user_data);
                m.properties.0.extend(own.0);
                m.params.0.extend(own.1);
            }
        }
    }
}

/// The style names that export entries state under another key, for the entries that got a new name: Link Style reads them,
/// so they go before it. [`follow`] does the rest.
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
    }
}

/// The names of the static export entries. A variable font takes those of the default master.
fn follow_entries(before: &Font, font: &mut Font, build: Build<'_>, said: &mut Said) {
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
        if same_font && says(old) == says(now) || !states_names(&now.properties, &now.params, &now.user_data) {
            continue;
        }
        let Some(was) = Made::of(before, Of::Entry(i), build) else { continue };
        let of = format!("the export entry `{}`", crate::target::instance_name(now));
        for basis in [true, false] {
            let (Some(made), Some(now)) = (Made::of(font, Of::Entry(i), build), font.instances.get(i)) else { continue };
            let edit = Edit { before: &was, after: &made, family: (&from, &to) };
            let places = (&now.properties, &now.params, &now.user_data);
            let new = edit.renames((&old.properties, &old.params, &old.user_data), places, basis, true, &of, said);
            if !new.is_empty()
                && let Some(entry) = Arc::make_mut(&mut font.instances).get_mut(i)
            {
                write(&new, &mut entry.properties, &mut entry.params, &mut entry.user_data);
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
    follow_masters(before, font, build, &mut said);
    follow_entries(before, font, build, &mut said);
    let stay = said.stay.message("these names are not made from the old style name and stay as they are");
    let mut out: Vec<String> = stay.into_iter().chain(short_message(said.short)).collect();
    out.extend(family_names::follow(before, font));
    out
}
