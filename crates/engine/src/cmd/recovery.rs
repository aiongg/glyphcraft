//! Recovery of unsaved work, headless: `app.recoverDocuments` lists the copies an earlier run left and answers for them
//! (`crate::recovery`).

use serde_json::{Value, json};

use super::*;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "app.recoverDocuments",
        "Recover Unsaved Work",
        [],
        None,
        "{key?: string (default: the first copy), answer?: \"recover\" | \"discard\" | \"later\"} the copies of unsaved work an earlier run left behind. With answer, answers for one as the dialog's buttons do: recover opens it as a document with unsaved changes (file.openRecovered; a project's copy as a project, project.openRecovered), discard removes it, later keeps it for the next start; a copy that cannot be opened stays on disk and is not asked about again in this run. A session without a folder of copies has none. Refused, the list too, while automation file access is confined to folders → {pending: [{key, title, original, ageSeconds}], recovered?: {title, path, glyphs, document, warnings} | {project, warnings}}",
        always,
        recover
    ),
    cmd!(
        "project.openRecovered",
        "Open Recovered Project",
        [],
        None,
        "{path: string, original?: string, title?: string} opens a copy of unsaved project work as a project with unsaved changes. The project carries the file it came from when that file is not open already; saving it writes that file. The linked font is read again; one that cannot be read is a warning, as for project.open → {project: {id, title, path, font, fontRead, destination, instances, modified}, warnings}",
        always,
        open_recovered_project
    )
    .files(const { &[FileParam::read("path"), FileParam::write("original")] })]
}

fn recover(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("app.recoverDocuments", v)?;
    let key = p.opt_str("key")?;
    let mut recovered = None;
    if let Some(answer) = p.opt_str("answer")? {
        if !matches!(answer, "recover" | "discard" | "later") {
            return Err(p.bad(format!("`answer` is recover, discard or later, not `{}`", answer.chars().take(40).collect::<String>())));
        }
        recovered = s.recovery_answer(key, answer)?;
    }
    let pending: Vec<Value> = s
        .recovery_pending()
        .iter()
        .filter(|l| l.told())
        .map(|l| json!({"key": l.key, "title": l.title, "original": l.original.as_ref().map(|p| p.to_string_lossy()), "ageSeconds": l.age.as_secs()}))
        .collect();
    Ok(match recovered {
        Some(reply) => json!({"pending": pending, "recovered": reply}),
        None => json!({"pending": pending}),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn open_recovered_project(s: &mut Session, v: &Value) -> Result<Value> {
    use crate::project::{ProjectData, from_stored, is_project_file, read_file, read_font};

    let p = Params::new("project.openRecovered", v)?;
    let copy = std::path::PathBuf::from(p.str("path")?);
    let original = p.opt_str("original")?.filter(|t| !t.is_empty()).map(std::path::PathBuf::from);
    let title = p.opt_str("title")?.map(|t| t.chars().filter(|c| !c.is_control()).take(200).collect::<String>()).filter(|t| !t.trim().is_empty());
    // The project reader checks what it returns; anything else in the recovery folder is refused.
    let data = from_stored(read_file(&copy)?, None);
    let free = original.filter(|path| is_project_file(path) && s.find_project(Some(&json!(path.to_string_lossy()))).is_err());
    // What the file holds now: the project is modified against it. One that cannot be read is compared with an empty project.
    let on_disk = free
        .as_deref()
        .filter(|path| crate::file_access::check_read(path).is_ok())
        .and_then(|path| read_file(path).ok().map(|stored| from_stored(stored, Some(path))))
        .unwrap_or_default();
    let saved = if free.is_none() && data == ProjectData::default() { data.clone() } else { on_disk };
    let mut warnings = Vec::new();
    let font = match &data.font {
        Some(font_path) => match read_font(font_path) {
            Ok((font, mut w)) => {
                warnings.append(&mut w);
                Some(std::sync::Arc::new(font))
            }
            Err(e) => {
                warnings.push(e.to_string());
                None
            }
        },
        None => None,
    };
    let i = s.push_recovered_project(data, saved, free, title, font)?;
    Ok(json!({"project": s.project_at(i)?.summary(), "warnings": warnings}))
}

#[cfg(target_arch = "wasm32")]
fn open_recovered_project(_: &mut Session, _: &Value) -> Result<Value> {
    Err(crate::EngineError::Unsupported("opening a recovered project in the browser".into()))
}
