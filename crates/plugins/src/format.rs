//! Format modules (ABI version 2): a module turns the bytes of a file of its own format into a
//! native GlyphCraft font file (open), and a native font file into those bytes (export). The host
//! reads and writes every file; the module sees only the bytes. Row: `plugin.kind.fileFormat`.
//!
//! `fc_run` gets the input and, as its parameters, `{"action": "open" | "export", "fileName":
//! name, "params": {…}}` in that key order.
//! - open: the input is the file's bytes; the output is the JSON of a native font file, or
//!   `{"error": "message"}`;
//! - export: the input is the JSON of a native font file; the output is the file's bytes, any
//!   bytes. A negative result is how an export fails.
//!
//! Limits are a module's own ([`Limits`]): the input and parameters fit in half its memory and
//! the output in [`crate::error::MAX_OUTPUT_BYTES`]. The native JSON an open returns is read by
//! the caller with the native format's own reader, so the model's limits apply to it.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::MAX_LOG_LINE_CHARS;
use crate::layer_json::cut;
use crate::manifest::Mode;
use crate::{Error, Limits, Plugin, Result};

/// The parameter block, in the order the fields are written.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Call<'a> {
    action: Mode,
    file_name: &'a str,
    params: &'a Map<String, Value>,
}

fn call(plugin: &Plugin, limits: &Limits, action: Mode, file_name: &str, params: &Map<String, Value>, input: &[u8]) -> Result<Vec<u8>> {
    if !plugin.manifest().supports(action) {
        let what = match action {
            Mode::Open => "open",
            Mode::Export => "export",
        };
        return Err(Error::Failed(format!("the module does not {what} files")));
    }
    let block = serde_json::to_vec(&Call { action, file_name, params }).map_err(|e| Error::Output(format!("format input: {e}")))?;
    plugin.call_limited(input, &block, limits)
}

/// Runs the open direction on the bytes of `file_name` and returns the native font JSON the module
/// gave, still to be read and checked by the caller.
pub fn open(plugin: &Plugin, limits: &Limits, file_name: &str, params: &Map<String, Value>, bytes: &[u8]) -> Result<Vec<u8>> {
    #[derive(Deserialize)]
    struct Failure {
        #[serde(default)]
        error: Option<String>,
    }
    let out = call(plugin, limits, Mode::Open, file_name, params, bytes)?;
    // Only a JSON object is taken: the native reader would also unpack a compressed file, and a
    // module has no reason to return one.
    if out.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(Error::Output("an open returns the JSON of a native font file".into()));
    }
    let failure: Failure = serde_json::from_slice(&out).map_err(|e| Error::Output(cut(&e.to_string(), MAX_LOG_LINE_CHARS)))?;
    match failure.error {
        Some(e) => Err(Error::Failed(cut(&e, MAX_LOG_LINE_CHARS))),
        None => Ok(out),
    }
}

/// Runs the export direction on the native font JSON `font` and returns the bytes of the file.
pub fn export(plugin: &Plugin, limits: &Limits, file_name: &str, params: &Map<String, Value>, font: &[u8]) -> Result<Vec<u8>> {
    let out = call(plugin, limits, Mode::Export, file_name, params, font)?;
    if out.is_empty() {
        return Err(Error::Output("the export returned no bytes".into()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wat;

    fn load(text: &str) -> Plugin {
        Plugin::load(&::wat::parse_str(text).unwrap(), Limits::default()).unwrap()
    }

    #[test]
    fn the_toy_format_writes_a_tag_and_reads_it_back() {
        let p = load(&wat::toy_format("org.test.toy"));
        let font = br#"{"format":"glyphcraft"}"#;
        let limits = Limits::default();
        let file = export(&p, &limits, "a.toy", &Map::new(), font).unwrap();
        assert_eq!(file.first(), Some(&b'T'));
        assert_eq!(open(&p, &limits, "a.toy", &Map::new(), &file).unwrap(), font);
        assert!(matches!(open(&p, &limits, "a.toy", &Map::new(), font), Err(Error::Failed(_))));
    }

    #[test]
    fn an_open_takes_only_a_json_object_and_reports_the_modules_error() {
        let limits = Limits::default();
        let run = |output: &str| {
            let p = load(&wat::format_returning("org.test.fmt", &["toy"], output));
            open(&p, &limits, "a.toy", &Map::new(), b"x")
        };
        assert_eq!(run(r#"{"error":"bad header"}"#), Err(Error::Failed("bad header".into())));
        assert!(matches!(run("[]"), Err(Error::Output(_))));
        assert!(matches!(run("{"), Err(Error::Output(_))));
        let silent = load(&wat::format_returning("org.test.fmt", &["toy"], ""));
        assert!(matches!(export(&silent, &limits, "a.toy", &Map::new(), b"{}"), Err(Error::Output(_))));
    }

    #[test]
    fn a_format_manifest_names_its_own_extensions_and_needs_abi_version_2() {
        let load_as = |abi: i32, fields: &str| {
            let man = format!(r#"{{"id":"org.test.f","name":"F","kind":"format"{fields}}}"#);
            Plugin::load(&::wat::parse_str(wat::module_abi(abi, &man, wat::ECHO, "", 1)).unwrap(), Limits::default())
        };
        assert!(load_as(2, r#","extensions":["toy"]"#).is_ok());
        for bad in [
            "",
            r#","extensions":[]"#,
            r#","extensions":[".toy"]"#,
            r#","extensions":["TOY"]"#,
            r#","extensions":["toy","toy"]"#,
            r#","extensions":["glyphs"]"#,
            r#","extensions":["ttf"]"#,
            r#","extensions":["toy"],"modes":["delete"]"#,
        ] {
            assert!(matches!(load_as(2, bad), Err(Error::Manifest(_))), "{bad}");
        }
        assert!(matches!(load_as(1, r#","extensions":["toy"]"#), Err(Error::Abi(_))));
        let one_way = load_as(2, r#","extensions":["toy"],"modes":["open"]"#).unwrap();
        assert!(matches!(export(&one_way, &Limits::default(), "a.toy", &Map::new(), b"{}"), Err(Error::Failed(_))));
        let filter = wat::manifest("org.test.g", "filter", "{}").replace("\"version\"", "\"extensions\":[\"toy\"],\"version\"");
        let filter = Plugin::load(&::wat::parse_str(wat::module(&filter, wat::ECHO, "", 1)).unwrap(), Limits::default());
        assert!(matches!(filter, Err(Error::Manifest(_))));
    }
}
