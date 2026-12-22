//! The notices and asset licences GlyphCraft ships, headless (`app.licences`): `NOTICE` and the table of `ASSETS.md`,
//! read in at compile time.

use serde_json::{Value, json};

use super::*;
use crate::params::Params;

const NOTICE: &str = include_str!("../../../../NOTICE");
const ASSETS: &str = include_str!("../../../../ASSETS.md");

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "app.licences",
        "Get Licences",
        [],
        None,
        "{} what an About screen lists under the licences → {notice: [paragraph] (NOTICE), assets: [{path, author, licence}] (the table of ASSETS.md)}",
        always,
        licences
    )]
}

fn licences(_: &mut Session, v: &Value) -> Result<Value> {
    Params::new("app.licences", v)?;
    let assets: Vec<Value> = ASSETS.lines().filter_map(asset).collect();
    Ok(json!({ "notice": paragraphs(NOTICE), "assets": assets }))
}

/// A row of the asset table: `| path | what | author | source | licence |`.
fn asset(row: &str) -> Option<Value> {
    let cells: Vec<String> = row.trim().strip_prefix('|')?.strip_suffix('|')?.split('|').map(|c| c.trim().replace('`', "")).collect();
    let [path, _what, author, _source, licence] = cells.as_slice() else { return None };
    if path == "Path" || path.starts_with("---") || path.is_empty() {
        return None;
    }
    Some(json!({ "path": path, "author": author, "licence": licence }))
}

/// `text` with the hard-wrapped lines of each paragraph joined by spaces. A blank line ends a paragraph, and a line
/// that starts a list item (`- `) starts one of its own.
fn paragraphs(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let words = line.trim();
        match out.last_mut() {
            _ if words.is_empty() => {}
            Some(last) if open && !words.starts_with("- ") => {
                last.push(' ');
                last.push_str(words);
            }
            _ => out.push(words.to_string()),
        }
        open = !words.is_empty();
    }
    out
}
