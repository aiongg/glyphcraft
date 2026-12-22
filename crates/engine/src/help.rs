//! The help text of commands: one or two sentences for a person per command id, from `spec/help.toml`, compiled in.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Default, Deserialize)]
struct Table {
    help: BTreeMap<String, String>,
}

fn table() -> &'static BTreeMap<String, String> {
    static TABLE: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    // A file that does not parse leaves no help; `every_help_text_is_of_a_command` fails on it.
    TABLE.get_or_init(|| toml::from_str::<Table>(include_str!("../../../spec/help.toml")).unwrap_or_default().help)
}

/// The help text of the command `id`, engine or window.
pub fn text(id: &str) -> Option<&'static str> {
    table().get(id).map(String::as_str)
}

/// Every id that has a help text, sorted.
pub fn ids() -> impl Iterator<Item = &'static str> {
    table().keys().map(String::as_str)
}
