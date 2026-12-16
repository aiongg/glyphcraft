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
        "{key?: string (default: the first copy), answer?: \"recover\" | \"discard\" | \"later\"} the copies of unsaved work an earlier run left behind. With answer, answers for one as the dialog's buttons do: recover opens it as a document with unsaved changes (file.openRecovered), discard removes it, later keeps it for the next start; a copy that cannot be opened stays on disk and is not asked about again in this run. A session without a folder of copies has none → {pending: [{key, title, original, ageSeconds}], recovered?: {title, path, glyphs, document, warnings}}",
        always,
        recover
    )]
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
        .map(|l| json!({"key": l.key, "title": l.title, "original": l.original.as_ref().map(|p| p.to_string_lossy()), "ageSeconds": l.age.as_secs()}))
        .collect();
    Ok(match recovered {
        Some(reply) => json!({"pending": pending, "recovered": reply}),
        None => json!({"pending": pending}),
    })
}
