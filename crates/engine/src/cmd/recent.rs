//! File › Open Recent, headless: `file.recentDocuments` lists the recent documents with the labels a menu shows,
//! `file.openRecent` opens or forgets them. The list itself lives in the user settings
//! (`UserSettings::remember_document`); `file.open`, `file.save` and `file.saveAs` write it.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::file_access;
use crate::params::Params;
use crate::settings::Reserved;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.openRecent",
            "Open Recent",
            ["File"],
            None,
            "{index?: number, path?: string, clear?: bool} open a recent document by its place among the recent documents that still exist (0: the newest) or by its path in the list, as file.open does, with its reply; clear: true empties the list instead → {cleared: number}. Give one of the three. The list holds the last 10 documents opened or saved, newest first (file.recentDocuments lists it); a path whose file no longer exists is refused, and left out of index → file.open's reply | {cleared}",
            always,
            open_recent
        ),
        cmd!(
            query "file.recentDocuments",
            "Recent Documents",
            [],
            None,
            "{} the recent documents, newest first: the last 10 opened or saved. label is the file's name, with its folder after it where two names are the same (the folder's whole path where the folder's name repeats too); exists is false for a file that is gone, which file.openRecent refuses and leaves out of its index; index is its index for file.openRecent → {documents: [{path, name, label, folder?, exists, index?}]}",
            always,
            recent_documents
        ),
    ]
}

/// One stored entry as `file.recentDocuments` lists it.
pub(super) struct Entry {
    pub(super) path: String,
    pub(super) name: String,
    /// The folder shown after the name, where names repeat.
    pub(super) folder: Option<String>,
    pub(super) exists: bool,
}

/// The stored list, each entry with the folder that tells it apart from another of the same name: the folder's own
/// name, or its whole path where that repeats as well.
pub(super) fn entries(s: &Session) -> Vec<Entry> {
    let mut stored = s.settings().stored_recent_documents();
    // Whether a file outside the automation roots exists is not looked at for a confined request.
    stored.retain(|path| file_access::may_tell(Path::new(path)));
    let name_of = |p: &str| Path::new(p).file_name().map_or_else(|| p.to_string(), |n| n.to_string_lossy().into_owned());
    let folder_of = |p: &str| Path::new(p).parent().and_then(Path::file_name).map(|f| f.to_string_lossy().into_owned());
    let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_folder: BTreeMap<(String, Option<String>), usize> = BTreeMap::new();
    for p in &stored {
        *by_name.entry(name_of(p)).or_default() += 1;
        *by_folder.entry((name_of(p), folder_of(p))).or_default() += 1;
    }
    stored
        .into_iter()
        .map(|path| {
            let name = name_of(&path);
            let own = folder_of(&path);
            let repeated = by_name.get(&name).is_some_and(|n| *n > 1);
            let folder = match own {
                Some(own) if repeated => {
                    let twice = by_folder.get(&(name.clone(), Some(own.clone()))).is_some_and(|n| *n > 1);
                    if twice { Path::new(&path).parent().map(|f| f.to_string_lossy().into_owned()) } else { Some(own) }
                }
                _ => None,
            };
            let exists = Path::new(&path).exists();
            Entry { path, name, folder, exists }
        })
        .collect()
}

fn recent_documents(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("file.recentDocuments", v)?;
    let mut index = 0usize;
    let documents: Vec<Value> = entries(s)
        .into_iter()
        .map(|e| {
            let label = match &e.folder {
                Some(folder) => format!("{} — {folder}", e.name),
                None => e.name.clone(),
            };
            let mut out = serde_json::Map::new();
            out.insert("path".into(), json!(e.path));
            out.insert("name".into(), json!(e.name));
            out.insert("label".into(), json!(label));
            if let Some(folder) = e.folder {
                out.insert("folder".into(), json!(folder));
            }
            out.insert("exists".into(), json!(e.exists));
            if e.exists {
                out.insert("index".into(), json!(index));
                index += 1;
            }
            Value::Object(out)
        })
        .collect();
    Ok(json!({ "documents": documents }))
}

fn open_recent(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.openRecent", v)?;
    let index = p.opt_int("index", 0, i64::from(u32::MAX))?;
    let path = p.opt_str("path")?;
    let clear = p.bool_or("clear", false)?;
    if clear {
        if index.is_some() || path.is_some() {
            return Err(p.bad("give `clear` alone"));
        }
        let cleared = s.settings().stored_recent_documents().len();
        s.settings_mut().clear_reserved(Reserved::RecentDocuments);
        return Ok(json!({ "cleared": cleared }));
    }
    let list = entries(s);
    let quoted = |t: &str| t.chars().take(200).collect::<String>();
    let target = match (index, path) {
        (Some(_), Some(_)) => return Err(p.bad("give `index` or `path`, not both")),
        (None, None) => return Err(p.bad("give `index`, `path` or `clear`; file.recentDocuments lists the recent documents")),
        (Some(i), None) => {
            let there: Vec<&Entry> = list.iter().filter(|e| e.exists).collect();
            if there.is_empty() {
                return Err(p.bad("there are no recent documents"));
            }
            let at = usize::try_from(i).ok().and_then(|i| there.get(i));
            at.map(|e| e.path.clone()).ok_or_else(|| p.bad(format!("`index` must be below {}, the number of recent documents", there.len())))?
        }
        (None, Some(wanted)) => match list.iter().find(|e| e.path == wanted) {
            Some(e) if e.exists => e.path.clone(),
            Some(_) => return Err(p.bad(format!("`{}` no longer exists", quoted(wanted)))),
            None => return Err(p.bad(format!("`{}` is not a recent document", quoted(wanted)))),
        },
    };
    super::file::open(s, &json!({ "path": target }))
}
