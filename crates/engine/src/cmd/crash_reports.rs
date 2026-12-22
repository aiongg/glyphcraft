//! Local crash reports, headless: `app.crashReportOnNextLaunch` offers what earlier runs left, `app.crashReports` lists,
//! reads and removes them (`crate::crash_reports`). Nothing is sent anywhere.

use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::crash::Report;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "app.crashReportOnNextLaunch",
            "Crash Reports From the Last Run",
            [],
            None,
            "{answer?: \"discard\" | \"later\", key?: string (default: every one)} the crash reports an earlier run left that were not answered for yet; the start of an app asks about them. With answer, discard removes them and later keeps them in the folder (app.crashReports lists them) but stops offering them. A session without a folder of reports has none → {reports: [{key, time, context, message, location}], answered?: number}",
            always,
            on_next_launch
        ),
        cmd!(
            query "app.crashReports",
            "Crash Reports",
            [],
            None,
            "{key?: string, discard?: boolean} the local crash reports, newest first; each is a panic a guard caught, with the command that was running. With key, the whole report (adds backtrace, version, os). With discard, removes that report, or every report when no key is given. Reports stay on this computer → {reports: [{key, time, context, message, location, earlier}], discarded?: number} or {report} for a key",
            always,
            reports
        ),
    ]
}

fn summary(s: &Session, r: &Report) -> Value {
    json!({"key": r.key, "time": r.time, "context": r.context, "message": r.message, "location": r.location, "earlier": s.crash_is_earlier(&r.key)})
}

fn on_next_launch(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("app.crashReportOnNextLaunch", v)?;
    let key = p.opt_str("key")?;
    let answer = p.opt_str("answer")?;
    if let Some(answer) = answer
        && !matches!(answer, "discard" | "later")
    {
        return Err(p.bad(format!("`answer` is discard or later, not `{}`", answer.chars().take(40).collect::<String>())));
    }
    let mut out = serde_json::Map::new();
    if let Some(answer) = answer {
        let n = s.crash_answer(key, answer == "discard").map_err(|e| EngineError::Io(format!("the crash reports could not be removed: {e}")))?;
        out.insert("answered".into(), json!(n));
    }
    let after: Vec<Value> = s.crash_pending().iter().map(|r| summary(s, r)).collect();
    out.insert("reports".into(), json!(after));
    Ok(Value::Object(out))
}

fn reports(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("app.crashReports", v)?;
    let key = p.opt_str("key")?;
    let discard = p.bool_or("discard", false)?;
    let missing = || p.bad("there is no such crash report");
    let Some(dir) = s.crash_folder().map(std::path::Path::to_path_buf) else {
        return if key.is_some() { Err(missing()) } else { Ok(json!({"reports": []})) };
    };
    let one = key.map(|key| crate::crash::read(&dir, key).ok_or_else(missing)).transpose()?;
    let io = |e: std::io::Error| EngineError::Io(format!("the crash reports could not be removed: {e}"));
    if discard {
        let keys: Vec<String> = match one {
            Some(report) => vec![report.key],
            None => crate::crash::list(&dir).into_iter().map(|r| r.key).collect(),
        };
        for k in &keys {
            crate::crash::remove(&dir, k).map_err(io)?;
            s.crash_forget(k);
        }
        let left: Vec<Value> = crate::crash::list(&dir).iter().map(|r| summary(s, r)).collect();
        return Ok(json!({"reports": left, "discarded": keys.len()}));
    }
    if let Some(report) = one {
        let mut shown = summary(s, &report);
        if let Some(map) = shown.as_object_mut() {
            map.insert("backtrace".into(), json!(report.backtrace));
            map.insert("version".into(), json!(report.version));
            map.insert("os".into(), json!(report.os));
        }
        return Ok(json!({"report": shown}));
    }
    let all: Vec<Value> = crate::crash::list(&dir).iter().map(|r| summary(s, r)).collect();
    Ok(json!({"reports": all}))
}
