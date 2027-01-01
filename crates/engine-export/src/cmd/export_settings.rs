//! The Export dialog's kept settings: `file.exportSettings`. Rows: `file.export`, `file.exportAll`,
//! `dialog.exportOtf`, `dialog.exportVariable`, `export.destinationFolder`.
//!
//! After a successful `file.exportStatic` or `file.exportVariable` the settings it ran with are kept
//! for the document, one set per tab of the Export dialog (`otf`, `variable`), under the dialog's
//! field keys. A saved document keeps them in the user settings under
//! [`Reserved::ExportSettings`], keyed by its path, newest first and at most
//! [`MAX_KEPT_DOCUMENTS`]; an unsaved one keeps them in a session slot keyed by its document id
//! until it is saved and exported again. A failing export keeps what was there.
//!
//! What was chosen in the window Export (`file.keepExportChoices`) is kept beside the two sets as `window`.
//!
//! The settings file is untrusted, so every kept set is checked when it is read; one that fails is
//! reported and not used. It stays in the file as it is, for whoever wrote it: an export writes the set of its own
//! document and tab, and no other.

use serde_json::{Map, Value, json};

use super::compile::{Container, Dest};
use super::*;
use crate::DocState;
use crate::params::Params;
use crate::settings::Reserved;

/// Most documents whose settings the user settings keep.
pub const MAX_KEPT_DOCUMENTS: usize = 64;
/// Most unsaved documents whose settings the session keeps.
const MAX_SESSION_DOCUMENTS: usize = 256;
/// Longest kept path, in bytes.
pub const MAX_PATH_BYTES: usize = 4096;
/// Most names one choice of the window lists, and the longest of them, in bytes.
const MAX_CHOSEN_NAMES: usize = 4096;
const MAX_NAME_BYTES: usize = 1024;
/// Where a document's entry holds the choices of the window.
const WINDOW: &str = "window";

/// The tabs of the Export dialog whose settings are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// Static fonts (`file.exportStatic`).
    Otf,
    /// Variable fonts (`file.exportVariable`).
    Variable,
}

impl Tab {
    pub const ALL: [Tab; 2] = [Tab::Otf, Tab::Variable];

    pub fn id(self) -> &'static str {
        match self {
            Tab::Otf => "otf",
            Tab::Variable => "variable",
        }
    }

    fn parse(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| t.id() == id)
    }

    /// The outline formats the tab's command takes.
    fn outlines(self) -> &'static [&'static str] {
        match self {
            Tab::Otf => &["truetype", "cff"],
            Tab::Variable => &["truetype", "cff2"],
        }
    }

    /// The keys a kept set of this tab holds.
    fn keys(self) -> &'static [&'static str] {
        match self {
            Tab::Otf => &["outlines", "containers", "removeOverlap", "autohint", "cbdt", "destination", "useDestination"],
            Tab::Variable => &["outlines", "containers", "autohint", "destination", "useDestination"],
        }
    }
}

/// One document's kept settings, by tab.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    otf: Option<Map<String, Value>>,
    variable: Option<Map<String, Value>>,
    window: Option<Map<String, Value>>,
}

impl Kept {
    fn tab(&self, tab: Tab) -> Option<&Map<String, Value>> {
        match tab {
            Tab::Otf => self.otf.as_ref(),
            Tab::Variable => self.variable.as_ref(),
        }
    }

    fn tab_mut(&mut self, tab: Tab) -> &mut Option<Map<String, Value>> {
        match tab {
            Tab::Otf => &mut self.otf,
            Tab::Variable => &mut self.variable,
        }
    }
}

/// The kept settings of unsaved documents, by document id, in the order they were kept.
#[derive(Clone, Default)]
struct SessionKept(Vec<(u64, Kept)>);

/// A kept set of `tab`, every key checked, or why it cannot be used.
fn check_set(tab: Tab, set: &Map<String, Value>) -> std::result::Result<Map<String, Value>, String> {
    if let Some(key) = set.keys().find(|k| !tab.keys().contains(&k.as_str())) {
        return Err(format!("`{}` is not a setting of the {} tab", key.chars().take(64).collect::<String>(), tab.id()));
    }
    let mut out = Map::new();
    for (key, value) in set {
        let ok = match key.as_str() {
            "outlines" => value.as_str().is_some_and(|s| tab.outlines().contains(&s)),
            "containers" => value.as_array().is_some_and(|items| {
                let mut seen: Vec<&str> = Vec::new();
                !items.is_empty()
                    && items.len() <= 3
                    && items.iter().all(|v| match v.as_str() {
                        Some(c @ ("plain" | "woff" | "woff2")) if !seen.contains(&c) => {
                            seen.push(c);
                            true
                        }
                        _ => false,
                    })
            }),
            "destination" => value.as_str().is_some_and(|s| !s.trim().is_empty() && s.len() <= MAX_PATH_BYTES && !s.contains('\0')),
            _ => value.is_boolean(),
        };
        if !ok {
            return Err(format!("`{key}` of the {} tab holds a value the tab does not take", tab.id()));
        }
        out.insert(key.clone(), value.clone());
    }
    Ok(out)
}

/// What a choice of the window Export can be.
enum Choice {
    Switch,
    Names,
    /// Names, each with a short mark.
    Stamps,
    Pixels,
    /// The place of an entry, from 0.
    Place,
    One(&'static [&'static str]),
    Some(&'static [&'static str]),
    Folder,
    /// The files of a split font, each with its name and its blocks.
    Files,
}

const CHOICES: &[(&str, Choice)] = &[
    ("static", Choice::Switch),
    ("variable", Choice::Switch),
    ("color", Choice::Switch),
    ("colorFormat", Choice::One(&["auto", "colr", "svg", "both"])),
    ("svgPalette", Choice::Place),
    ("iconNames", Choice::Switch),
    ("removeOverlap", Choice::Switch),
    ("autohint", Choice::Switch),
    ("cidKeys", Choice::Switch),
    ("webPage", Choice::Switch),
    ("variableAutohint", Choice::Switch),
    ("variableColor", Choice::Switch),
    ("eachPalette", Choice::Switch),
    ("variableEachPalette", Choice::Switch),
    ("variableWebPage", Choice::Switch),
    ("nameList", Choice::Switch),
    ("collection", Choice::Switch),
    ("split", Choice::Files),
    ("splitCollection", Choice::Switch),
    ("selected", Choice::Switch),
    ("leftOut", Choice::Names),
    ("variableOut", Choice::Names),
    ("without", Choice::Stamps),
    ("formats", Choice::Some(&["otf", "ttf", "woff2", "woff"])),
    ("variableFormats", Choice::Some(&["ttf", "woff2", "woff"])),
    ("curves", Choice::One(&["truetype", "cff2"])),
    ("picture", Choice::One(&["svg", "pdf", "png"])),
    ("metrics", Choice::One(&["metrics", "afm"])),
    ("pixels", Choice::Pixels),
    ("folder", Choice::Folder),
];

impl Choice {
    fn takes(&self, value: &Value) -> bool {
        let words = |known: &dyn Fn(&str) -> bool, most: usize| {
            value.as_array().is_some_and(|items| items.len() <= most && items.iter().all(|item| item.as_str().is_some_and(known)))
        };
        match self {
            Choice::Switch => value.is_boolean(),
            Choice::Names => words(&|name| name.len() <= MAX_NAME_BYTES, MAX_CHOSEN_NAMES),
            Choice::Stamps => value.as_object().is_some_and(|all| {
                let short = |(name, stamp): (&String, &Value)| name.len() <= MAX_NAME_BYTES && stamp.as_str().is_some_and(|s| s.len() <= 64);
                all.len() <= MAX_CHOSEN_NAMES && all.iter().all(short)
            }),
            Choice::Place => value.as_u64().is_some_and(|at| at <= 0xFFFF),
            Choice::Pixels => value.as_f64().is_some_and(|pixels| (1.0..=16384.0).contains(&pixels)),
            Choice::One(known) => value.as_str().is_some_and(|word| known.contains(&word)),
            Choice::Some(known) => words(&|word| known.contains(&word), known.len()),
            Choice::Files => value.as_array().is_some_and(|files| {
                let short = |name: &Value| name.as_str().is_some_and(|name| name.len() <= MAX_NAME_BYTES);
                let blocks = |list: &Value| list.as_array().is_some_and(|list| list.len() <= MAX_CHOSEN_NAMES && list.iter().all(short));
                files.len() <= glyphcraft_compile::split::MAX_FILES
                    && files.iter().all(|file| {
                        file.as_object().is_some_and(|file| {
                            file.iter().all(|(key, value)| match key.as_str() {
                                "name" => short(value),
                                "blocks" => blocks(value),
                                _ => false,
                            })
                        })
                    })
            }),
            Choice::Folder => value.as_str().is_some_and(|folder| folder.len() <= MAX_PATH_BYTES && !folder.contains('\0')),
        }
    }
}

/// The choices of the window Export, every key checked, or why they cannot be used.
pub(super) fn check_choices(set: &Map<String, Value>) -> std::result::Result<Map<String, Value>, String> {
    for (key, value) in set {
        let key = key.chars().take(64).collect::<String>();
        let (_, choice) = CHOICES.iter().find(|(name, _)| *name == key).ok_or_else(|| format!("`{key}` is not a choice of the window Export"))?;
        if !choice.takes(value) {
            return Err(format!("`{key}` holds a value the window Export does not take"));
        }
    }
    Ok(set.clone())
}

/// The entries in the user settings as they are written there, newest first.
fn entries(s: &Session) -> std::result::Result<Vec<Value>, String> {
    match s.settings().reserved::<Value>(Reserved::ExportSettings) {
        Ok(None | Some(Value::Null)) => Ok(Vec::new()),
        Ok(Some(Value::Array(items))) => Ok(items),
        Ok(Some(_)) => Err("the kept export settings are not a list; none is used".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// The kept settings in the user settings, newest first, and a line for each entry and each tab's set that cannot
/// be read.
fn stored(s: &Session) -> (Vec<(String, Kept)>, Vec<String>) {
    let items = match entries(s) {
        Ok(items) => items,
        Err(e) => return (Vec::new(), vec![e]),
    };
    let mut problems = Vec::new();
    if items.len() > MAX_KEPT_DOCUMENTS {
        problems.push(format!("export settings are kept for {} documents; only the first {MAX_KEPT_DOCUMENTS} are used", items.len()));
    }
    let mut out: Vec<(String, Kept)> = Vec::new();
    for (i, item) in items.iter().take(MAX_KEPT_DOCUMENTS).enumerate() {
        let checked = (|| {
            let path = item.get("path").and_then(Value::as_str).ok_or("it has no path")?;
            if path.is_empty() || path.len() > MAX_PATH_BYTES || path.contains('\0') {
                return Err("its path cannot be a file's".to_string());
            }
            if out.iter().any(|(p, _)| p == path) {
                return Err("its path is kept twice".to_string());
            }
            let mut kept = Kept::default();
            for tab in Tab::ALL {
                let set = match item.get(tab.id()) {
                    None | Some(Value::Null) => continue,
                    Some(Value::Object(set)) => check_set(tab, set),
                    Some(_) => Err(format!("its {} settings are not an object", tab.id())),
                };
                match set {
                    Ok(set) => *kept.tab_mut(tab) = Some(set),
                    Err(e) => problems.push(unusable(i, &e)),
                }
            }
            match item.get(WINDOW).filter(|set| !set.is_null()).map(|set| set.as_object().ok_or("its choices are not an object".to_string())) {
                None => {}
                Some(set) => match set.and_then(check_choices) {
                    Ok(set) => kept.window = Some(set),
                    Err(e) => problems.push(unusable(i, &e)),
                },
            }
            Ok((path.to_string(), kept))
        })();
        match checked {
            Ok(entry) => out.push(entry),
            Err(e) => problems.push(unusable(i, &e)),
        }
    }
    (out, problems)
}

/// The line for what cannot be used of the entry at `index`.
fn unusable(index: usize, why: &str) -> String {
    format!("kept export settings {}: {why}; they are not used", index.saturating_add(1))
}

fn path_key(doc: &DocState) -> Option<String> {
    doc.path.as_deref().map(|p| p.to_string_lossy().into_owned()).filter(|p| p.len() <= MAX_PATH_BYTES)
}

/// The settings kept for `doc`: by its path, else for its session.
fn kept_for(s: &Session, doc: &DocState) -> Kept {
    let mut kept = kept_as_is(s, doc);
    for tab in Tab::ALL {
        let Some(set) = kept.tab_mut(tab) else { continue };
        // Where the person exports to is neither told to a confined request nor what it exports to.
        if set.get("destination").and_then(Value::as_str).is_some_and(|folder| !crate::file_access::may_tell(std::path::Path::new(folder))) {
            set.remove("destination");
        }
    }
    if let Some(set) = &mut kept.window
        && set.get("folder").and_then(Value::as_str).is_some_and(|folder| !crate::file_access::may_tell(std::path::Path::new(folder)))
    {
        set.remove("folder");
    }
    kept
}

fn kept_as_is(s: &Session, doc: &DocState) -> Kept {
    if let Some(path) = path_key(doc)
        && let Some((_, kept)) = stored(s).0.into_iter().find(|(p, _)| *p == path)
    {
        return kept;
    }
    s.slot::<SessionKept>().and_then(|k| k.0.iter().find(|(id, _)| *id == doc.id)).map(|(_, kept)| kept.clone()).unwrap_or_default()
}

/// The `tab` settings kept for the active document, in the dialog's field keys; empty when none
/// are kept or there is no document.
pub fn kept_for_active(s: &Session, tab: Tab) -> Map<String, Value> {
    s.active().and_then(|doc| kept_for(s, doc).tab(tab).cloned()).unwrap_or_default()
}

/// Whether some open document has no export folder kept with its Export Destination box ticked, so that
/// `file.exportAll` without a `destination` would refuse it.
pub fn export_all_needs_folder(s: &Session) -> bool {
    s.documents().iter().any(|doc| {
        let kept = kept_otf(s, doc);
        let ticked = kept.get("useDestination") != Some(&Value::Bool(false));
        !(ticked && kept.get("destination").and_then(Value::as_str).is_some_and(|d| !d.trim().is_empty()))
    })
}

/// The OTF settings kept for `doc`: what `file.exportAll` uses for what its parameters leave out.
pub(super) fn kept_otf(s: &Session, doc: &DocState) -> Map<String, Value> {
    kept_for(s, doc).otf.unwrap_or_default()
}

/// The settings `file.exportStatic` or `file.exportVariable` ran with, in the dialog's field keys:
/// the outline format and containers it used, the given switches, the destination folder (a
/// one-file or in-memory export keeps the folder kept before) and `useDestination` (default true).
pub(super) fn ran_with(
    p: &Params,
    tab: Tab,
    outlines: &str,
    containers: &[Container],
    switches: &[(&str, bool)],
    dest: &Dest,
) -> Result<Map<String, Value>> {
    let mut set = Map::new();
    set.insert("outlines".into(), json!(outlines));
    set.insert("containers".into(), json!(containers.iter().map(|c| c.name()).collect::<Vec<_>>()));
    for (key, value) in switches {
        set.insert((*key).into(), json!(value));
    }
    if let Dest::Folder(path) = dest {
        let text = super::compile::absolute(path).to_string_lossy().into_owned();
        if text.len() <= MAX_PATH_BYTES {
            set.insert("destination".into(), json!(text));
        }
    }
    set.insert("useDestination".into(), json!(p.bool_or("useDestination", true)?));
    set.retain(|k, _| tab.keys().contains(&k.as_str()));
    Ok(set)
}

/// Keeps `set` as the active document's `tab` settings, after its export succeeded. A destination
/// it leaves out stays as kept. Returns a warning when the user settings refuse the value.
pub(super) fn remember(s: &mut Session, tab: Tab, mut set: Map<String, Value>) -> Option<String> {
    // What is kept goes on being kept, also what a confined request is not told.
    let before = kept_as_is(s, s.doc().ok()?);
    if !set.contains_key("destination")
        && let Some(folder) = before.tab(tab).and_then(|b| b.get("destination"))
    {
        set.insert("destination".into(), folder.clone());
    }
    put(s, tab.id(), set, |kept| kept.tab_mut(tab))
}

/// Keeps the [`check_choices`] of the window Export for the active document, as [`remember`] keeps a tab's settings.
pub(super) fn remember_choices(s: &mut Session, choices: Map<String, Value>) -> Option<String> {
    put(s, WINDOW, choices, |kept| &mut kept.window)
}

/// What was kept for each document when the copy of the session was made, by document id.
#[derive(Default)]
struct Lent(Vec<(u64, Kept)>);

/// Gives `copy`, a copy of the session `s`, what is kept for the unsaved documents.
pub fn lend_kept(s: &Session, copy: &mut Session) {
    copy.slot_mut::<Lent>().0 = s.documents().iter().map(|doc| (doc.id, kept_as_is(s, doc))).collect();
    if let Some(kept) = s.slot::<SessionKept>() {
        *copy.slot_mut::<SessionKept>() = kept.clone();
    }
}

/// Keeps what exports kept for the documents in `copy`, a copy of the session `s`, where the documents are now. What they left as
/// it was lent stays as it is in `s`. Gives a warning when it can't.
pub fn take_kept(s: &mut Session, copy: &Session) -> Option<String> {
    let mut warning = None;
    for made in copy.documents() {
        let Some((_, before)) = copy.slot::<Lent>().and_then(|lent| lent.0.iter().find(|(id, _)| *id == made.id)) else { continue };
        let Kept { otf, variable, window } = kept_as_is(copy, made);
        for (tab, set) in [(Tab::Otf, otf), (Tab::Variable, variable)] {
            if let Some(set) = set.filter(|set| before.tab(tab) != Some(set)) {
                warning = put_for(s, made.id, tab.id(), set, |kept| kept.tab_mut(tab)).or(warning);
            }
        }
        if let Some(set) = window.filter(|set| before.window.as_ref() != Some(set)) {
            warning = put_for(s, made.id, WINDOW, set, |kept| &mut kept.window).or(warning);
        }
    }
    warning
}

/// Puts `set` under `key` of what is kept for the active document, where `place` has it once it is read.
fn put(s: &mut Session, key: &str, set: Map<String, Value>, place: impl Fn(&mut Kept) -> &mut Option<Map<String, Value>>) -> Option<String> {
    let id = s.doc().ok()?.id;
    put_for(s, id, key, set, place)
}

fn put_for(
    s: &mut Session,
    id: u64,
    key: &str,
    set: Map<String, Value>,
    place: impl Fn(&mut Kept) -> &mut Option<Map<String, Value>>,
) -> Option<String> {
    let doc = s.documents().iter().find(|doc| doc.id == id)?;
    let (path, before) = (path_key(doc), kept_as_is(s, doc));
    match path {
        Some(path) => {
            let mut items = match entries(s) {
                Ok(items) => items,
                Err(e) => {
                    return Some(format!(
                        "the export settings were not kept: {e}. To keep them again, close the app and remove `{}` from config.toml in the settings folder",
                        Reserved::ExportSettings.id()
                    ));
                }
            };
            let own = items.iter().position(|item| item.get("path").and_then(Value::as_str) == Some(path.as_str()));
            let mut entry = match own.map(|at| items.remove(at)) {
                Some(Value::Object(entry)) => entry,
                _ => {
                    let mut entry = Map::new();
                    entry.insert("path".into(), json!(path));
                    for tab in Tab::ALL {
                        if let Some(kept) = before.tab(tab) {
                            entry.insert(tab.id().into(), json!(kept));
                        }
                    }
                    if let Some(kept) = &before.window {
                        entry.insert(WINDOW.into(), json!(kept));
                    }
                    entry
                }
            };
            entry.insert(key.into(), Value::Object(set));
            items.insert(0, Value::Object(entry));
            items.truncate(MAX_KEPT_DOCUMENTS);
            match s.settings_mut().set_reserved(Reserved::ExportSettings, &items) {
                Ok(()) => {
                    s.slot_mut::<SessionKept>().0.retain(|(d, _)| *d != id);
                    None
                }
                Err(e) => Some(format!("the export settings were not kept: {e}")),
            }
        }
        None => {
            let slot = s.slot_mut::<SessionKept>();
            let mut kept = slot.0.iter().position(|(d, _)| *d == id).map(|i| slot.0.remove(i).1).unwrap_or_default();
            *place(&mut kept) = Some(set);
            slot.0.push((id, kept));
            if slot.0.len() > MAX_SESSION_DOCUMENTS {
                slot.0.remove(0);
            }
            None
        }
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "file.exportSettings",
        "Export Settings",
        [],
        None,
        "{document?: title, path or reference (default: the active document), tab?: \"otf\"|\"variable\"} the Export dialog's settings kept from the document's last successful export to a file or folder on each tab (file.exportStatic for otf, file.exportVariable for variable), in the dialog's field keys: otf {outlines, containers, removeOverlap, autohint, cbdt, destination?, useDestination}, variable {outlines, containers, autohint, destination?, useDestination}; null for a tab never exported from; window: what was chosen in the window Export (file.keepExportChoices), or null. A saved document's settings are kept in the user settings by its path (at most 64 documents, newest first), an unsaved one's for the session. problems lists kept settings that cannot be read, which are not used and stay in the user settings → {document, otf, variable, window, problems} | {document, tab, settings, problems}",
        has_doc,
        export_settings
    )]
}

fn export_settings(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportSettings", v)?;
    let doc = super::shared::named_or_active(s, &p, "document")?;
    let kept = kept_for(s, doc);
    let problems = stored(s).1;
    match p.opt_str("tab")? {
        None => Ok(json!({ "document": doc.title, "otf": kept.otf, "variable": kept.variable, "window": kept.window, "problems": problems })),
        Some(id) => {
            let tab = Tab::parse(id).ok_or_else(|| p.bad(format!("`tab` is \"otf\" or \"variable\", got \"{id}\"")))?;
            Ok(json!({ "document": doc.title, "tab": tab.id(), "settings": kept.tab(tab), "problems": problems }))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn kept_sets_from_the_settings_file_are_checked() {
        let good = json!({"outlines": "cff", "containers": ["plain", "woff2"], "removeOverlap": false, "autohint": true, "cbdt": false, "destination": "/tmp/out", "useDestination": true});
        assert!(check_set(Tab::Otf, good.as_object().unwrap()).is_ok());
        for bad in [
            json!({"outlines": "cff2"}),
            json!({"containers": []}),
            json!({"containers": ["plain", "plain"]}),
            json!({"containers": ["svg"]}),
            json!({"destination": ""}),
            json!({"destination": "a\u{0}b"}),
            json!({"removeOverlap": "yes"}),
            json!({"script": "rm -rf"}),
        ] {
            assert!(check_set(Tab::Otf, bad.as_object().unwrap()).is_err(), "{bad}");
        }
        // The variable tab takes CFF2 and, of the static switches, only Autohint.
        assert!(check_set(Tab::Variable, json!({"outlines": "cff2"}).as_object().unwrap()).is_ok());
        assert!(check_set(Tab::Variable, json!({"autohint": true}).as_object().unwrap()).is_ok());
        assert!(check_set(Tab::Variable, json!({"cbdt": true}).as_object().unwrap()).is_err());
    }
}
