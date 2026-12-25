//! The commands of the files the feature code includes ([`crate::include_files`]): `font.features.includedFiles`,
//! `setIncluded` and `writeIncluded`.

use serde_json::{Value, json};

use super::*;
use crate::include_files::{self, File};
use crate::params::Params;
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.features.includedFiles",
            "Included Files",
            [],
            None,
            "{include?: string (a name from the list: that one, with its text)} the files on disk the feature code includes, directly or through another file, in the order it reads them, as they are now or as changed here → {includes: [{include: its path from the folder includes are read from, location?: its path on disk, changed: bool (changed here and not written), conflict: bool (changed here and also on disk since), locked?: string (why it cannot be changed), unread?: string (why it was not read), version: string, code?: string (with include given; every line ends in \\n), current?: bool (with include given: the last compile read this code), problems?: [{error: bool, message, line, range: [start, end] (bytes of code)}]}]}",
            has_doc,
            list
        ).own_text(const { &["code", "include"] }),
        cmd!(
            "font.features.setIncluded",
            "Edit Included File",
            [],
            None,
            "{include: string (a name from font.features.includedFiles), code: string (its whole text), version?: string (that of the text the change began from; when the file was changed on disk in between, writing it asks for force), document?: number (the session id of the document whose code includes it; default the active one)} change the text of an included file, one undo step. The file is not written: previews, checks and exports read the changed text, and the document has unsaved changes until font.features.writeIncluded. The lines keep the ends they have in the file. Refused for a file that cannot be written → {include, changed: bool (the text differs from the file)}",
            has_doc,
            set
        ).own_text(const { &["include"] }),
        cmd!(
            "font.features.writeIncluded",
            "Write Included Files",
            [],
            None,
            "{includes?: [string] (names of changed files; default all), force?: bool | [string] (the files to replace although they changed on disk since they were read here; true: any)} write the changed texts of included files to disk. Every file is checked first, so a refusal writes nothing; when a file cannot be written all the same, the error names it and those that were written → {written: [string], unwritten: [string]}",
            has_doc,
            write
        )
        .writes_files(),
    ]
}

fn row(file: &File) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    out.insert("include".into(), json!(file.name));
    if let Some(path) = &file.path {
        out.insert("location".into(), json!(path.to_string_lossy()));
    }
    out.insert("changed".into(), json!(file.changed));
    out.insert("conflict".into(), json!(file.conflict));
    for (key, why) in [("locked", &file.locked), ("unread", &file.unread)] {
        if let Some(why) = why {
            out.insert(key.into(), json!(why));
        }
    }
    out.insert("version".into(), json!(file.version()));
    out
}

fn list(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.includedFiles", raw)?;
    let files = include_files::files(s)?;
    let Some(name) = p.opt_str("include")? else {
        return Ok(json!({ "includes": files.iter().map(row).collect::<Vec<_>>() }));
    };
    let file = files.iter().find(|f| f.name == name).ok_or_else(|| p.bad(format!("the feature code includes no file `{name}`")))?;
    let (problems, current) = include_files::problems(s, file);
    let problems: Vec<Value> =
        problems.iter().map(|d| json!({ "error": d.error, "message": d.message, "line": d.line, "range": [d.range.0, d.range.1] })).collect();
    let mut out = row(file);
    out.insert("code".into(), json!(&*file.code));
    out.insert("current".into(), json!(current));
    out.insert("problems".into(), json!(problems));
    Ok(json!({ "includes": [out] }))
}

fn set(s: &mut Session, raw: &Value) -> Result<Value> {
    include_files::set(s, &Params::new("font.features.setIncluded", raw)?)
}

fn write(s: &mut Session, raw: &Value) -> Result<Value> {
    include_files::write_command(s, &Params::new("font.features.writeIncluded", raw)?)
}
