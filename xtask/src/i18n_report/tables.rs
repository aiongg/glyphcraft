//! The texts of the tables the app has at run time: menus, panels, windows, dialogs, commands, tools, checks, settings,
//! font fields, help.

use std::collections::BTreeSet;

use glyphcraft_engine::fontinfo::{catalog, fields};
use glyphcraft_engine::{fontinfo::Scope, help, menu_tables, settings};
use glyphcraft_i18n::{plain_text, tongue};
use glyphcraft_kit::list;
use glyphcraft_pathops::filters::{self, ParamKind};
use serde_json::{Value, json};

/// A name of a table.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Named {
    pub text: String,
    /// The table and the row: `command file.open`.
    pub place: String,
}

/// Every name of the tables, without a final "…".
pub fn read() -> Vec<Named> {
    let mut out = BTreeSet::new();
    let mut add = |text: &str, place: String| {
        let text = text.trim().trim_end_matches('…');
        if text.chars().any(char::is_alphabetic) && !tongue::kept(text) {
            out.insert(Named { text: text.to_owned(), place });
        }
    };

    // The rows `Tongue` itself looks up.
    for template in [tongue::OF_COMMAND, plain_text::QUOTED] {
        add(template, "every message".into());
    }

    names_of_the_window(&mut add);

    for command in glyphcraft_engine::command_specs() {
        // `(script name)` stands for what the row runs.
        if !command.label.starts_with('(') {
            add(command.label, format!("command {}", command.id));
        }
    }
    for variants in menu_tables::VARIANTS {
        for (word, label) in variants.rows {
            add(label, format!("command {} with {word}", variants.command));
        }
    }
    for id in help::ids() {
        add(help::text(id).unwrap_or_default(), format!("help of {id}"));
    }

    for tool in glyphcraft_tools::TOOLS {
        add(tool.label, format!("tool {}", tool.id));
    }

    for check in glyphcraft_audit::CHECKS {
        let place = format!("check {}", check.id);
        add(check.label, place.clone());
        add(check.description, place.clone());
        for limit in check.thresholds {
            add(limit.doc, format!("{place}, {}", limit.name));
        }
        for fix in check.fix.iter().chain(glyphcraft_audit::more_fixes(check.id)) {
            add(fix.description, format!("{place}, fix {}", fix.id));
        }
    }

    for section in settings::SECTIONS {
        add(section.label, format!("settings {}", section.id));
        add(section.unbuilt.unwrap_or_default(), format!("settings {}", section.id));
    }
    for row in settings::SCREEN {
        for text in [row.label, row.help, row.group, row.inert.unwrap_or_default()] {
            add(text, format!("setting {}", row.id));
        }
    }

    for scope in [Scope::Font, Scope::Master, Scope::Instance] {
        for field in fields::fields(scope) {
            add(field.label, format!("font field {}", field.key));
        }
    }
    for feature in glyphcraft_engine::features::registry::all() {
        add(feature.name, format!("feature {}", feature.tag));
    }
    // Without a document or settings of a person these are the built-in ones.
    let mut session = glyphcraft_engine::Session::new();
    for language in session.languages().unwrap_or_default().iter() {
        add(&language.name, format!("language {}", language.id));
    }
    let ready = session.query("glyphData.glyphSets", &json!({})).unwrap_or_default();
    let list = |of: &Value, key: &str| of.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |of: &Value, key: &str| of.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    for script in list(&ready, "scripts") {
        add(&text(&script, "name"), format!("script {}", text(&script, "script")));
        for set in list(&script, "sets") {
            add(&text(&set, "name"), format!("glyph set {}", text(&set, "id")));
        }
    }
    for filter in filters::registry() {
        for param in filter.params() {
            if let ParamKind::Choice(words) = param.kind {
                words.iter().for_each(|word| add(word, format!("a choice of {} {}", filter.id(), param.key)));
            }
        }
    }
    for parameter in catalog::all() {
        add(parameter.summary, format!("custom parameter {}", parameter.name));
    }
    out.into_iter().collect()
}

/// The names the feature list gives the parts of the window, without those for later.
fn names_of_the_window(add: &mut impl FnMut(&str, String)) {
    for entry in list::entries().iter().filter(|entry| !entry.later) {
        let place = format!("feature {}", entry.id);
        for row in entry.rows.iter().filter(|row| !row.later) {
            // `Open Recent: *file*` has names of files behind the colon.
            let label = row.label.as_deref().map(|label| label.split(": *").next().unwrap_or(label));
            for text in label.into_iter().chain(row.heading.as_deref()) {
                add(text, place.clone());
            }
        }
        for (button, _) in list::buttons(entry) {
            add(button, place.clone());
        }
    }
    for surface in list::surfaces().iter().filter(|surface| !surface.later) {
        add(surface.name, format!("feature {}", surface.id));
        // The pages of a window and the sections of a panel.
        for entry in surface.entries.iter().filter(|entry| !entry.later) {
            add(&entry.name, format!("feature {}", entry.id));
        }
    }
    for menu in list::menus() {
        add(menu.name, "menu".into());
    }
}
