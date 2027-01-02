//! `glyphcraft-cli i18n-tables FILE`: writes the English texts of the tables the engine has at run time, for the list of texts that
//! `xtask/i18n-report` makes. A tool for developers: it is none of [`super::ALL`], so no help and no completion names it.

use std::collections::BTreeSet;
use std::path::Path;

use glyphcraft_engine::fontinfo::{Scope, catalog, fields};
use glyphcraft_engine::format::write_atomic;
use glyphcraft_engine::model::glyphdata::{Case, Category, Direction, GlyphData, SubCategory};
use glyphcraft_engine::model::param_tables;
use glyphcraft_engine::pathops::filters::{self, ParamKind};
use glyphcraft_engine::{Session, help, menu_tables, settings};
use serde_json::{Value, json};

use crate::io::{Failure, Outcome, usage};

pub const NAME: &str = "i18n-tables";

/// A text and the row of the table it stands in: `command file.open`.
type Named = (String, String);

/// Writes `{names: [{text, place}], commands: [id]}`.
pub fn run(args: &[String]) -> Outcome {
    let [file] = args else { return Err(usage(format!("{NAME} takes one FILE, which it writes"))) };
    let names: Vec<Value> = names()?.iter().map(|(text, place)| json!({ "text": text, "place": place })).collect();
    let commands: Vec<&str> = glyphcraft_engine::command_specs().iter().map(|spec| spec.id).collect();
    let text = serde_json::to_string_pretty(&json!({ "names": names, "commands": commands })).map_err(failed)?;
    write_atomic(Path::new(file), text.as_bytes()).map_err(failed)
}

fn failed(e: impl std::fmt::Display) -> Failure {
    Failure::Failed(e.to_string())
}

/// Every name of the tables: commands, help, tools, checks, settings, font fields, features, languages, scripts, glyph data.
fn names() -> Result<BTreeSet<Named>, Failure> {
    let mut out = BTreeSet::new();
    let mut add = |text: &str, place: String| {
        if !text.is_empty() {
            out.insert((text.to_owned(), place));
        }
    };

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
    for (_, number, name) in param_tables::CODE_PAGES {
        add(name, format!("code page {number}"));
    }
    param_tables::UNICODE_RANGES.iter().for_each(|name| add(name, "Unicode range".into()));
    param_tables::FS_TYPE_BITS.iter().for_each(|(_, name)| add(name, "embedding".into()));
    let panose = param_tables::PANOSE_LATIN_TEXT_NAMES.iter().copied().flatten();
    panose.chain(&param_tables::PANOSE_ANY).chain(&param_tables::PANOSE_LATIN_TEXT_CATEGORIES).for_each(|name| add(name, "PANOSE".into()));
    for feature in glyphcraft_engine::features::registry::all() {
        add(feature.name, format!("feature {}", feature.tag));
    }
    // Without a document or settings of a person these are the built-in ones.
    let mut session = Session::new();
    for language in session.languages().map_err(failed)?.iter() {
        add(&language.name, format!("language {}", language.id));
    }
    let ready = session.query("glyphData.glyphSets", &json!({})).map_err(failed)?;
    let list = |of: &Value, key: &str| of.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |of: &Value, key: &str| of.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    for script in list(&ready, "scripts") {
        add(&text(&script, "name"), format!("script {}", text(&script, "script")));
        for set in list(&script, "sets") {
            add(&text(&set, "name"), format!("glyph set {}", text(&set, "id")));
        }
    }
    glyphcraft_glyphquery::default_filters().iter().for_each(|filter| add(filter.name(), "ready filter".into()));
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

    let data = GlyphData::new().map_err(failed)?;
    // The ideographs are no records of the main file.
    let scripts: BTreeSet<String> = data.builtin_records().filter_map(|record| record.script).chain(["han".to_owned()]).collect();
    for script in &scripts {
        add(&data.script_display_name(script), format!("script {script}"));
    }
    // The headings of the glyphs are categories, too.
    Category::ALL.iter().for_each(|word| add(word.as_str(), "glyph category".into()));
    SubCategory::ALL.iter().for_each(|word| add(word.as_str(), "glyph subcategory".into()));
    Case::ALL.iter().for_each(|word| add(word.as_str(), "glyph case".into()));
    Direction::ALL.iter().for_each(|word| add(word.as_str(), "glyph direction".into()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table that gives nothing would leave its texts in English in every language, and nobody would be told.
    #[test]
    fn every_table_gives_its_texts() {
        let names = names().unwrap();
        for (text, place) in [
            ("Remove Overlap", "command path.removeOverlap"),
            ("Language", "setting user.language"),
            ("Vendor ID", "font field vendorID"),
            ("Standard Ligatures", "feature liga"),
            ("flat", "a choice of filter.offsetCurve capStyle"),
            ("Tibetan", "script tibet"),
            ("Separator", "glyph category"),
            ("Uppercase", "glyph subcategory"),
        ] {
            assert!(names.contains(&(text.to_owned(), place.to_owned())), "{text}, {place}");
        }
        for kind in ["help of ", "tool ", "check ", "settings ", "language ", "glyph set ", "custom parameter "] {
            assert!(names.iter().any(|(_, place)| place.starts_with(kind)), "{kind}");
        }
    }
}
