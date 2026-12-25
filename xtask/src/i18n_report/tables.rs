//! The texts of the tables the app has at run time: commands, menus, tools, checks, settings, font fields, help.

use std::collections::BTreeSet;

use glyphcraft_engine::fontinfo::{catalog, fields};
use glyphcraft_engine::{fontinfo::Scope, help, menu_layout, menu_tables, settings};
use glyphcraft_pathops::filters::{self, ParamKind};
use glyphcraft_ui::app::{menu_alternates, names, plain_text, tongue};
use glyphcraft_ui::shell::commands::MODULES;
use serde_json::{Value, json};

/// A name of a table.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Named {
    pub text: String,
    /// The table and the row: `command file.open`.
    pub place: String,
    /// Only the window with panels shows it.
    pub old: bool,
}

/// Every name of the tables, without a final "…".
pub fn read() -> Vec<Named> {
    let mut out = BTreeSet::new();
    let mut add = |text: &str, place: String, old: bool| {
        let text = text.trim().trim_end_matches('…');
        if text.chars().any(char::is_alphabetic) && !tongue::kept(text) {
            out.insert(Named { text: text.to_owned(), place, old });
        }
    };

    // The rows `Tongue` itself looks up.
    for template in [tongue::OF_COMMAND, plain_text::QUOTED] {
        add(template, "every message".into(), false);
    }

    let engine = glyphcraft_engine::command_specs().iter().map(|c| (c.id, c.label));
    let window = MODULES.iter().flat_map(|module| module.commands).map(|c| (c.id, c.label));
    let alternates =
        menu_alternates::ALTERNATES.iter().chain(menu_tables::ALTERNATES).chain(menu_alternates::DIALOG_ROWS).flat_map(|(a, b)| [*a, *b]);
    let ids: BTreeSet<&str> = alternates.collect();
    for (id, label) in engine.chain(window) {
        // `(script name)` stands for what the row runs.
        if label.starts_with('(') {
            continue;
        }
        let shown = names::label(id, label);
        let place = format!("command {id}{}", if ids.contains(id) { " (also another command's row)" } else { "" });
        if shown != label {
            add(label, place.clone(), true);
        }
        add(&shown, place, false);
    }
    for variants in menu_tables::VARIANTS {
        for (word, label) in variants.rows {
            add(label, format!("command {} with {word}", variants.command), false);
        }
    }
    for (title, _) in menu_layout::MENUS {
        add(title, "menu".into(), false);
    }
    for (path, _) in menu_layout::places() {
        if let Some((title, above)) = path.split_last().filter(|(_, above)| !above.is_empty()) {
            add(title, format!("menu in {}", above.join(" › ")), false);
        }
    }
    for id in help::ids() {
        add(help::text(id).unwrap_or_default(), format!("help of {id}"), false);
    }

    for tool in glyphcraft_tools::TOOLS {
        add(tool.label, format!("tool {}", tool.id), false);
    }

    for check in glyphcraft_audit::CHECKS {
        let place = format!("check {}", check.id);
        add(check.label, place.clone(), false);
        add(check.description, place.clone(), false);
        for limit in check.thresholds {
            add(limit.doc, format!("{place}, {}", limit.name), false);
        }
        for fix in check.fix.iter().chain(glyphcraft_audit::more_fixes(check.id)) {
            add(fix.description, format!("{place}, fix {}", fix.id), false);
        }
    }

    for section in settings::SECTIONS {
        add(section.label, format!("settings {}", section.id), false);
        add(section.unbuilt.unwrap_or_default(), format!("settings {}", section.id), false);
    }
    for row in settings::SCREEN {
        for text in [row.label, row.help, row.group, row.inert.unwrap_or_default()] {
            add(text, format!("setting {}", row.id), false);
        }
    }

    for scope in [Scope::Font, Scope::Master, Scope::Instance] {
        for field in fields::fields(scope) {
            add(field.label, format!("font field {}", field.key), false);
        }
    }
    for feature in glyphcraft_engine::features::registry::all() {
        add(feature.name, format!("feature {}", feature.tag), false);
    }
    // Without a document or settings of a person these are the built-in ones.
    let mut session = glyphcraft_engine::Session::new();
    for language in session.languages().unwrap_or_default().iter() {
        add(&language.name, format!("language {}", language.id), false);
    }
    let ready = session.query("glyphData.glyphSets", &json!({})).unwrap_or_default();
    let list = |of: &Value, key: &str| of.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |of: &Value, key: &str| of.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    for script in list(&ready, "scripts") {
        add(&text(&script, "name"), format!("script {}", text(&script, "script")), false);
        for set in list(&script, "sets") {
            add(&text(&set, "name"), format!("glyph set {}", text(&set, "id")), false);
        }
    }
    for filter in filters::registry() {
        for param in filter.params() {
            if let ParamKind::Choice(words) = param.kind {
                words.iter().for_each(|word| add(word, format!("a choice of {} {}", filter.id(), param.key), false));
            }
        }
    }
    for parameter in catalog::all() {
        add(parameter.summary, format!("custom parameter {}", parameter.name), false);
    }
    out.into_iter().collect()
}
