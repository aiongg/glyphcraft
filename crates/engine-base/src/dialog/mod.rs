//! Part of `dialog`: what more than one area uses of it.

pub mod fields;
pub mod filters;
pub mod form;
pub mod session;
pub mod sidebar_filters;
pub mod spec;

pub use sidebar_filters::unique_name as unique_filter_name_among;

use serde_json::{Map, Value};

use self::spec::{DialogSpec, Fields, Tab};

/// The id a dialog answers to: its spec's, or for a generated filter dialog the one [`generated_id`] makes.
pub fn id_of(spec: &DialogSpec) -> String {
    if spec.id.is_empty() { generated_id(spec.command) } else { spec.id.to_string() }
}

/// The id of a generated filter dialog: the command's, with `filter.` turned into `dialog.filter` and the next letter
/// capitalized (`filter.roundCorners` → `dialog.filterRoundCorners`).
pub fn generated_id(command: &str) -> String {
    let rest = command.strip_prefix("filter.").unwrap_or(command);
    let mut chars = rest.chars();
    chars.next().map_or_else(String::new, |c| format!("dialog.filter{}{}", c.to_ascii_uppercase(), chars.as_str()))
}

/// The entries of `filter.list`. It reads no document and no setting, so a scratch session answers it, once. A failure
/// (the running command was cancelled) is not kept.
pub fn filter_list() -> &'static [Value] {
    static LIST: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    if let Some(list) = LIST.get() {
        return list;
    }
    let mut scratch = crate::Session::new();
    let Ok(all) = scratch.execute("filter.list", &Value::Null) else { return &[] };
    let list = all.get("filters").and_then(Value::as_array).cloned().unwrap_or_default();
    LIST.get_or_init(|| list)
}

/// The `filter.list` entry of the filter command `command`.
pub fn filter_entry(command: &str) -> Option<Value> {
    filter_list().iter().find(|f| f.get("command").and_then(Value::as_str) == Some(command)).cloned()
}
