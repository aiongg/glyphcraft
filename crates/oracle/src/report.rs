//! Report files of a run (`--report json|html`, `--html-only`).
//!
//! A run writes its JSON document (the `--json` output: `tool`, `sources`, `summary`, and for the
//! variable and instance runs `measure`, `skipped` and `unreadable`) to [`REPORT_JSON`] and, for `html`, a
//! page rendered from it to [`REPORT_HTML`]. `--html-only` renders the page again from the JSON
//! file without running anything. The page is drawn from the JSON value, not from the typed
//! reports, so a file written by an earlier version still renders; the file is untrusted input,
//! every text is escaped and every list capped.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::Value;

/// The JSON document of a run, in the report folder.
pub const REPORT_JSON: &str = "oracle-report.json";
/// The page rendered from it.
pub const REPORT_HTML: &str = "oracle-report.html";
/// Largest JSON document read back.
const MAX_JSON: u64 = 256 << 20;
/// Most sources drawn on the page.
const MAX_SOURCES: usize = 20_000;
/// Most tables drawn per source, and most differences, notes and messages per list.
const MAX_ROWS: usize = 200;

/// Which report files a run writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    Json,
    /// The JSON file and the page.
    Html,
}

impl Report {
    pub fn parse(s: &str) -> Option<Report> {
        match s {
            "json" => Some(Report::Json),
            "html" => Some(Report::Html),
            _ => None,
        }
    }
}

/// Writes `doc` to `dir` as `report` says; returns the files written.
pub fn write(dir: &Path, doc: &Value, report: Report) -> Result<Vec<std::path::PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let json = dir.join(REPORT_JSON);
    let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    std::fs::write(&json, text).map_err(|e| format!("cannot write {}: {e}", json.display()))?;
    let mut out = vec![json];
    if report == Report::Html {
        out.push(write_html(dir, doc)?);
    }
    Ok(out)
}

/// Renders the page of `doc` into `dir`.
pub fn write_html(dir: &Path, doc: &Value) -> Result<std::path::PathBuf, String> {
    let path = dir.join(REPORT_HTML);
    std::fs::write(&path, html(doc)).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

/// Reads the JSON document an earlier run wrote to `dir`.
pub fn read(dir: &Path) -> Result<Value, String> {
    use std::io::Read;
    let path = dir.join(REPORT_JSON);
    let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut buf = Vec::new();
    file.take(MAX_JSON + 1).read_to_end(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
    if buf.len() as u64 > MAX_JSON {
        return Err(format!("{}: larger than {MAX_JSON} bytes", path.display()));
    }
    let doc: Value = serde_json::from_slice(&buf).map_err(|e| format!("{}: not a report: {e}", path.display()))?;
    if !doc.get("sources").is_some_and(Value::is_array) {
        return Err(format!("{}: not a report (no list of sources)", path.display()));
    }
    Ok(doc)
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A value as text: strings as they are, numbers and the rest as JSON.
fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn items(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

const STYLE: &str = "body{font:14px/1.4 system-ui,sans-serif;margin:1.5em;color:#222}\
table{border-collapse:collapse;margin:.5em 0}td,th{border:1px solid #ccc;padding:2px 8px;text-align:right}\
th:first-child,td:first-child{text-align:left}details{margin:.3em 0}summary{cursor:pointer}\
.different,.referenceFailed,.glyphcraftFailed,.bothFailed{color:#a00}.identical,.equivalent,.compared,.unchanged{color:#060}\
.allowed,.coverage-equal{color:#850}.skipped,.notCompared{color:#777}code{font-size:12px}ul{margin:.2em 0}";

/// The page of a run's JSON document.
pub fn html(doc: &Value) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Oracle comparison</title><style>{STYLE}</style></head><body>\n<h1>Oracle comparison</h1>\n"
    );
    let components = items(doc.get("tool").and_then(|t| t.get("components")));
    if !components.is_empty() {
        let label = |c: &Value| [text(c.get("name")), text(c.get("version")), text(c.get("commit"))].join(" ");
        let names: Vec<String> = components.iter().take(MAX_ROWS).map(|c| esc(label(c).trim_end())).collect();
        let _ = writeln!(out, "<p>Reference: {}.</p>", names.join(", "));
    }
    let summary = doc.get("summary");
    if let Some(s) = summary {
        let _ = writeln!(
            out,
            "<p>{} sources: reference built {}, GlyphCraft built {}, compared {}; {} with a source-reading difference.</p>",
            esc(&text(s.get("sources"))),
            esc(&text(s.get("referenceBuilt"))),
            esc(&text(s.get("glyphcraftBuilt"))),
            esc(&text(s.get("compared"))),
            esc(&text(s.get("sourceReading")))
        );
        if let Some(tables) = s.get("tables").and_then(Value::as_object) {
            let columns = ["identical", "equivalent", "coverage_equal", "allowed", "different", "skipped"];
            out.push_str("<table><tr><th>table</th>");
            for c in columns {
                let _ = write!(out, "<th>{}</th>", c.replace('_', "-"));
            }
            out.push_str("</tr>\n");
            for (tag, counts) in tables.iter().take(MAX_ROWS) {
                let _ = write!(out, "<tr><td>{}</td>", esc(tag.trim_end()));
                for c in columns {
                    let _ = write!(out, "<td>{}</td>", esc(&text(counts.get(c))));
                }
                out.push_str("</tr>\n");
            }
            out.push_str("</table>\n");
        }
    }
    if let Some(m) = doc.get("measure") {
        let _ = writeln!(
            out,
            "<p>{} equal, {} different, {} not built by GlyphCraft, {} failed.</p>",
            esc(&text(m.get("equal"))),
            esc(&text(m.get("different"))),
            esc(&text(m.get("notBuilt"))),
            esc(&text(m.get("failed")))
        );
    }
    for (key, what) in [("skipped", "skipped"), ("unreadable", "that could not be read")] {
        let left_out = items(doc.get(key));
        if !left_out.is_empty() {
            let names: Vec<String> = left_out.iter().take(MAX_ROWS).map(|v| esc(&text(Some(v)))).collect();
            let _ = writeln!(out, "<p>{} sources {what}: {}</p>", left_out.len(), names.join(", "));
        }
    }
    let sources = items(doc.get("sources"));
    let _ = writeln!(out, "<h2>Sources</h2>");
    for r in sources.iter().take(MAX_SOURCES) {
        source(&mut out, r);
    }
    if sources.len() > MAX_SOURCES {
        let _ = writeln!(out, "<p>{} more sources not shown.</p>", sources.len() - MAX_SOURCES);
    }
    out.push_str("</body></html>\n");
    out
}

fn source(out: &mut String, r: &Value) {
    let outcome = text(r.get("outcome"));
    let tables = items(r.get("tables"));
    let different = tables.iter().filter(|t| t.get("status").and_then(Value::as_str) == Some("different")).count();
    let open = if outcome != "compared" || different > 0 { " open" } else { "" };
    let _ = writeln!(
        out,
        "<details{open}><summary><b>{}</b> [{} .{}] <span class=\"{}\">{}</span>{}</summary>",
        esc(&text(r.get("source"))),
        esc(&text(r.get("oracle"))),
        esc(&match text(r.get("flavour")).as_str() {
            "truetype" => "ttf".to_string(),
            "cff" => "otf".to_string(),
            other => other.to_string(),
        }),
        esc(&outcome),
        esc(&outcome),
        if different > 0 { format!(", {different} tables differ") } else { String::new() }
    );
    list(out, "", items(r.get("messages")));
    list(out, "note: ", items(r.get("notes")));
    let reading: Vec<Value> = items(r.get("sourceReading")).iter().map(|f| f.get("message").cloned().unwrap_or(Value::Null)).collect();
    list(out, "source reading: ", &reading);
    if !tables.is_empty() {
        out.push_str("<table><tr><th>table</th><th>status</th><th>differences</th><th>first differences</th></tr>\n");
        for t in tables.iter().take(MAX_ROWS) {
            let status = text(t.get("status"));
            let mut first = String::new();
            for d in items(t.get("differences")).iter().take(MAX_ROWS) {
                let _ = write!(
                    first,
                    "<div><code>{}</code>: {} | reference: {}</div>",
                    esc(&text(d.get("key"))),
                    esc(&text(d.get("ours"))),
                    esc(&text(d.get("theirs")))
                );
            }
            if let Some(n) = t.get("note").and_then(Value::as_str) {
                let _ = write!(first, "<div><i>{}</i></div>", esc(n));
            }
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td class=\"{}\">{}</td><td>{}</td><td style=\"text-align:left\">{first}</td></tr>",
                esc(text(t.get("tag")).trim_end()),
                esc(&status),
                esc(&status),
                esc(&text(t.get("count")))
            );
        }
        out.push_str("</table>\n");
    }
    out.push_str("</details>\n");
}

fn list(out: &mut String, prefix: &str, values: &[Value]) {
    if values.is_empty() {
        return;
    }
    out.push_str("<ul>");
    for v in values.iter().take(MAX_ROWS) {
        let _ = write!(out, "<li>{}{}</li>", esc(prefix), esc(&text(Some(v))));
    }
    if values.len() > MAX_ROWS {
        let _ = write!(out, "<li>{} more</li>", values.len() - MAX_ROWS);
    }
    out.push_str("</ul>\n");
}
