//! The dialogs behind the Clean Up and More menus of Font Info, and those of the Font tab's lists.
//!
//! - The clean-up dialogs (`fontInfo.sync…`, `fontInfo.clean…`): a sentence on what the command does and the list of
//!   what it will change in this font, read with the command's own `dryRun` as the dialog opens. Apply runs it once.
//! - Name for Axis Values (`fontInfo.axisValueName`, `font.statLabels.set`): with `name` it edits that entry, without
//!   it adds one. An empty axis field leaves the axis out of the entry, which puts it at the axis's default.
//! - Variation Sequence (`fontInfo.variationSequence`, `font.variationSequences.add`): the character is typed as itself
//!   or as its code point.
//! - Remove Export Profile and Remove Test Installs: questions before something outside the font goes.

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::export_profiles::profiles;
use glyphcraft_engine::fontinfo::{Scope, fields as info_fields};
use glyphcraft_engine::model::{DEFAULT_LANGUAGE, MAX_NAME_LEN};
use serde_json::{Map, Value, json};

use super::fields::{Field, Kind, MAX_CHOICES, format_number};
use super::spec::{DialogSpec, Fields, Shaped, TargetedFields};
use crate::app::GlyphCraftApp;

pub const SYNC_VERTICAL_METRICS: &str = "fontInfo.syncVerticalMetrics";
pub const SORT_ZONES: &str = "fontInfo.sortZones";
pub const SYNC_FAMILY_VALUES: &str = "fontInfo.syncFamilyValues";
pub const SYNC_VERSION: &str = "fontInfo.syncVersion";
pub const CLEAN_NAMES: &str = "fontInfo.cleanNames";
pub const CLEAN_NAMES_KEEP_LINES: &str = "fontInfo.cleanNamesKeepLines";
pub const CLEAR_GENERATED: &str = "fontInfo.clearGeneratedFields";
pub const SYNC_STYLE_LINKING: &str = "fontInfo.syncStyleLinking";
pub const CLEAN_EXPORTS: &str = "fontInfo.cleanUpExports";
pub const AXIS_VALUE_NAME: &str = "fontInfo.axisValueName";
pub const VARIATION_SEQUENCE: &str = "fontInfo.variationSequence";
pub const REMOVE_PROFILE: &str = "fontInfo.removeExportProfile";
pub const REMOVE_TEST_INSTALLS: &str = "fontInfo.removeTestInstalls";

pub const SPECS: &[DialogSpec] = &[
    clean_up(
        SYNC_VERTICAL_METRICS,
        "Sync Vertical Metrics",
        "font.info.syncVerticalMetrics",
        vertical_metrics,
        "Gives every master one consistent set of vertical metrics and keeps its line height. The line gap moves into the ascender, and the Windows values cover the highest and lowest glyph. Exports lose their own vertical metrics.",
    ),
    clean_up(
        SORT_ZONES,
        "Sort Alignment Zones",
        "font.info.sortZones",
        zones,
        "Puts the lower value first in each pair of the PostScript zone parameters.",
    ),
    clean_up(
        SYNC_FAMILY_VALUES,
        "Sync Family Values",
        "font.info.syncFamilyValues",
        family_values,
        "Makes all fonts of the family share their vertical metrics and underline. The metrics take the widest value of any master, the underline that of the first master.",
    ),
    clean_up(
        SYNC_VERSION,
        "Sync Version String",
        "font.info.syncVersion",
        version,
        "Rewrites every version string to match the font's version number. Text after a semicolon stays.",
    ),
    clean_up(
        CLEAN_NAMES,
        "Clean Up Names",
        "font.info.cleanNames",
        names,
        "Removes extra spaces from the names, turns line breaks into spaces and deletes empty names.",
    ),
    clean_up(
        CLEAN_NAMES_KEEP_LINES,
        "Clean Up Names, Keep Line Breaks",
        "font.info.cleanNames",
        names,
        "Removes extra spaces from the names and deletes empty names. Line breaks stay, as in a license of several paragraphs.",
    )
    .from_window(keep_line_breaks),
    clean_up(
        CLEAR_GENERATED,
        "Clear Generated Font Info",
        "font.info.clearGeneratedFields",
        generated,
        "Removes the unique ID and version string from the font and its masters, because the export writes them itself, and the obsolete year.",
    ),
    clean_up(
        SYNC_STYLE_LINKING,
        "Sync Style Linking",
        "font.instance.syncStyleLinking",
        style_linking,
        "Sets Bold, Italic and the base style of each static export from its style name.",
    ),
    clean_up(
        CLEAN_EXPORTS,
        "Clean Up Exports",
        "font.instance.cleanUp",
        exports,
        "Removes static exports that repeat an earlier one and puts the weights of each width in order from light to heavy.",
    ),
    DialogSpec::new(AXIS_VALUE_NAME, "Name for Axis Values", "font.statLabels.set", Fields::TargetedShaped(label_fields, label_params))
        .run_on_ok()
        .message("Applications can show this name for a combination of axis values of the variable font."),
    DialogSpec::new(
        VARIATION_SEQUENCE,
        "Variation Sequence",
        "font.variationSequences.add",
        Fields::Shaped(Shaped { fields: sequence_fields, given: as_given, params: sequence_params, link: no_link }),
    )
    .run_on_ok()
    .message("The glyph shown when a variation selector follows a character."),
    DialogSpec::new(REMOVE_PROFILE, "Remove Export Profile", "file.removeExportProfile", Fields::Targeted(own_profiles))
        .run_on_ok()
        .buttons("Remove", "")
        .message("Built-in profiles cannot be removed and are not listed."),
    DialogSpec::new(REMOVE_TEST_INSTALLS, "Remove Test Installs", "file.removeTestInstalls", Fields::Fixed(no_fields))
        .run_on_ok()
        .buttons("Remove", "")
        .message("Deletes the fonts that test installs of any document put in your font folder. A font file that changed since then stays."),
];

/// Most changes a clean-up dialog lists; the rest are counted.
const MAX_LISTED: usize = 500;
/// Most characters of one value in the list.
const MAX_VALUE_CHARS: usize = 60;
/// Most axes the axis value dialog shows: a dialog holds a limited number of fields.
const MAX_AXES: usize = 56;
/// Before an axis's tag in the key of its field.
const AXIS_KEY: &str = "axis:";
/// Longest code point typed, with its `U+`.
const MAX_CODE_CHARS: usize = 16;

craft::ui::words! {
    /// The words of the clean-up dialogs' list of changes.
    pub struct ChangeWords {
        font: "glyphcraftFontInfoTools.font" = "Font";
        nothing: "glyphcraftFontInfoTools.nothing" = "Nothing to change: the font is fine as it is.";
        empty: "glyphcraftFontInfoTools.empty" = "none";
        yes: "glyphcraftFontInfoTools.yes" = "yes";
        no: "glyphcraftFontInfoTools.no" = "no";
        removed: "glyphcraftFontInfoTools.removed" = "removed, it repeats an earlier export";
        order: "glyphcraftFontInfoTools.order" = "Order";
        more: "glyphcraftFontInfoTools.more" = "more changes";
        bold: "glyphcraftFontInfoTools.bold" = "Bold";
        italic: "glyphcraftFontInfoTools.italic" = "Italic";
        base_style: "glyphcraftFontInfoTools.baseStyle" = "Base Style Name";
    }
}

/// A clean-up dialog. It is no dialog of its command, so a shortcut or an agent runs the command without a question.
const fn clean_up(id: &'static str, title: &'static str, command: &'static str, fields: TargetedFields, message: &'static str) -> DialogSpec {
    DialogSpec { follow_up: true, ..DialogSpec::new(id, title, command, Fields::Targeted(fields)).run_on_ok().buttons("Apply", "").message(message) }
}

fn keep_line_breaks(_: &GlyphCraftApp) -> Map<String, Value> {
    Map::from_iter([("keepLineBreaks".to_string(), json!(true))])
}

fn no_link(_: &mut Map<String, Value>, _: &str) {}

fn as_given(_: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    Ok(given.clone())
}

fn no_fields(_: &Session) -> Vec<Field> {
    Vec::new()
}

// ── Clean-up ────────────────────────────────────────────────────────────────────────────────────────────────────────

fn vertical_metrics(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.info.syncVerticalMetrics", p)
}

fn zones(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.info.sortZones", p)
}

fn family_values(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.info.syncFamilyValues", p)
}

fn version(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.info.syncVersion", p)
}

fn names(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.info.cleanNames", p)
}

fn generated(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.info.clearGeneratedFields", p)
}

fn style_linking(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.instance.syncStyleLinking", p)
}

fn exports(s: &mut Session, p: &Map<String, Value>) -> Result<Vec<Field>, String> {
    changes(s, "font.instance.cleanUp", p)
}

/// The list of what `command` with `params` would change, from its dry run.
fn changes(s: &mut Session, command: &str, params: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let mut params = params.clone();
    params.insert("dryRun".into(), json!(true));
    let reply = s.execute(command, &Value::Object(params)).map_err(|e| e.to_string())?;
    let nothing = reply.get("changed").and_then(Value::as_array).is_none_or(Vec::is_empty);
    let found = reply.get("changed").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let changes = Field::rows("changes", "Changes", change_rows(found), "What Apply changes: the value now, then the new one");
    Ok(vec![Field { blocks_ok: nothing, ..changes }])
}

/// One line per entry of a clean-up command's `changed` list.
fn change_rows(found: &[Value]) -> Vec<String> {
    use craft::ui::runtime::env::WordSet as _;
    let words = ChangeWords::english();
    if found.is_empty() {
        return vec![words.nothing.as_str().to_string()];
    }
    let mut rows: Vec<String> = found.iter().take(MAX_LISTED).map(|change| change_row(change, &words)).collect();
    let more = found.len().saturating_sub(MAX_LISTED);
    if more > 0 {
        rows.push(format!("+{more} {}", words.more.as_str()));
    }
    rows
}

fn change_row(change: &Value, words: &ChangeWords) -> String {
    let text = |key: &str| change.get(key).and_then(Value::as_str).unwrap_or_default();
    let shown = |key: &str| shown_value(change.get(key).unwrap_or(&Value::Null), words);
    let (scope, target, field) = (text("scope"), text("target"), text("field"));
    if field == "removed" {
        return format!("{target}: {}", words.removed.as_str());
    }
    if field == "order" {
        return format!("{}: {} → {}", words.order.as_str(), shown("old"), shown("new"));
    }
    let scope = match scope {
        "master" => Scope::Master,
        "instance" => Scope::Instance,
        _ => Scope::Font,
    };
    let target = if target.is_empty() || scope == Scope::Font { words.font.as_str() } else { target };
    // One language of a localizable field reads `licenses[DEU]`.
    let (field, language) = field.strip_suffix(']').and_then(|f| f.split_once('[')).unwrap_or((field, ""));
    let label = match field {
        "isBold" => words.bold.as_str(),
        "isItalic" => words.italic.as_str(),
        "linkStyle" => words.base_style.as_str(),
        key => info_fields::field(scope, key).map_or(key, |f| f.label),
    };
    let label = if language.is_empty() || language == DEFAULT_LANGUAGE { label.to_string() } else { format!("{label} ({language})") };
    format!("{target}, {label}: {} → {}", shown("old"), shown("new"))
}

/// A value on one line, cut to [`MAX_VALUE_CHARS`].
fn shown_value(value: &Value, words: &ChangeWords) -> String {
    let text = match value {
        Value::Null => words.empty.as_str().to_string(),
        Value::Bool(true) => words.yes.as_str().to_string(),
        Value::Bool(false) => words.no.as_str().to_string(),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), format_number),
        // Quotes make the spaces a clean-up removes visible.
        Value::String(s) if s.trim() != s || s.contains("  ") => format!("“{s}”"),
        Value::String(s) if s.is_empty() => words.empty.as_str().to_string(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().take(MAX_VALUE_CHARS).map(|v| shown_value(v, words)).collect::<Vec<_>>().join(", "),
        Value::Object(_) => value.to_string(),
    };
    let line = text.replace(['\n', '\r'], "⏎");
    if line.chars().count() <= MAX_VALUE_CHARS { line } else { line.chars().take(MAX_VALUE_CHARS).chain(['…']).collect() }
}

// ── Names for axis values ───────────────────────────────────────────────────────────────────────────────────────────

fn label_fields(s: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let font = s.font().map_err(|e| e.to_string())?;
    if font.axes.is_empty() {
        return Err("Name for Axis Values: the font has no axes".into());
    }
    let edited = targets.get("name").and_then(Value::as_str);
    let label = match edited {
        Some(name) => Some(font.info.location_labels.iter().find(|l| l.name == name).ok_or("Name for Axis Values: the name is gone")?),
        None => None,
    };
    let name = match label {
        Some(l) => Field { default: json!(l.name), ..Field::text("newName", "Name", MAX_NAME_LEN, "The name applications show") },
        None => Field::text("name", "Name", MAX_NAME_LEN, "The name applications show; a name already in the list gets these values"),
    };
    if font.axes.len() > MAX_AXES {
        return Err(format!("Name for Axis Values: the font has more than {MAX_AXES} axes, which this dialog cannot show"));
    }
    let mut out = vec![name];
    for axis in font.axes.iter() {
        let value = label.and_then(|l| l.location.iter().find(|(tag, _)| *tag == axis.tag)).map(|(_, v)| format_number(*v)).unwrap_or_default();
        let field = Field::text(
            &format!("{AXIS_KEY}{}", axis.tag),
            &axis.name,
            MAX_CODE_CHARS,
            "The value on this axis as users of the font see it; empty: the axis's default",
        );
        out.push(Field { default: json!(value), ..field }.in_group("Axis Values"));
    }
    let on = |read: fn(&glyphcraft_engine::model::LocationLabel) -> bool| label.is_some_and(read);
    out.push(
        Field::bool(
            "elidable",
            "Leave Out of Style Names",
            on(|l| l.elidable),
            "Style names built from several names skip this one, as Regular in Bold",
        )
        .in_group("Options"),
    );
    out.push(
        Field::bool("olderSibling", "Name of an Older Font", on(|l| l.older_sibling), "The name also stands for an earlier font of the family")
            .in_group("Options"),
    );
    let translated = label.map(|l| l.names.iter().map(|n| format!("{} {}", n.language, n.name)).collect::<Vec<_>>().join("\n")).unwrap_or_default();
    out.push(
        Field {
            default: json!(translated),
            ..Field::text_area(
                "names",
                "Translations",
                MAX_NAME_LEN * 100,
                4,
                "One per line: the language tag, a space and the name, as de Schmalfett",
            )
        }
        .in_group("Options"),
    );
    Ok(out)
}

/// The command's parameters from the field values. An axis value that is no number goes on as text, so the command
/// says which one is wrong.
fn label_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let mut location = Map::new();
    for (key, value) in values {
        if let Some(tag) = key.strip_prefix(AXIS_KEY) {
            let text = value.as_str().unwrap_or_default().trim();
            if !text.is_empty() {
                location.insert(tag.to_string(), text.parse::<f64>().ok().filter(|n| n.is_finite()).map_or_else(|| json!(text), |n| json!(n)));
            }
        } else if key == "names" {
            let lines = value.as_str().unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty());
            let names = lines.map(|l| l.split_once(char::is_whitespace).unwrap_or((l, ""))).map(|(tag, name)| (tag.to_string(), json!(name.trim())));
            out.insert(key.clone(), Value::Object(names.collect()));
        } else if key == "name" || key == "newName" {
            out.insert(key.clone(), json!(value.as_str().unwrap_or_default().trim()));
        } else {
            out.insert(key.clone(), value.clone());
        }
    }
    out.insert("location".into(), Value::Object(location));
    out
}

// ── Variation sequences ─────────────────────────────────────────────────────────────────────────────────────────────

fn sequence_fields(_: &Session) -> Vec<Field> {
    vec![
        Field::text("base", "Character", MAX_CODE_CHARS, "The character itself, or its code point as U+4E00"),
        Field {
            default: json!("FE00"),
            ..Field::text("selector", "Variation Selector", MAX_CODE_CHARS, "The code point of the selector: FE00 to FE0F, or E0100 to E01EF")
        },
        Field::text("glyph", "Glyph", MAX_NAME_LEN, "The name of the glyph to show; a sequence already in the list gets this glyph"),
    ]
}

/// A single typed character stands for itself; anything longer is a code point.
fn sequence_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = values.clone();
    for key in ["base", "selector", "glyph"] {
        let text = values.get(key).and_then(Value::as_str).unwrap_or_default().trim();
        let mut chars = text.chars();
        let value = match (key, chars.next(), chars.next()) {
            ("base", Some(only), None) => format!("{:04X}", u32::from(only)),
            _ => text.to_string(),
        };
        out.insert(key.into(), json!(value));
    }
    out
}

// ── Export profiles ─────────────────────────────────────────────────────────────────────────────────────────────────

fn own_profiles(s: &mut Session, _: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let names: Vec<String> = profiles(s).0.into_iter().filter(|p| !p.built_in).take(MAX_CHOICES).map(|p| p.name).collect();
    let first = names.first().cloned().ok_or("Remove Export Profile: you have made no export profile")?;
    Ok(vec![Field {
        key: "name".into(),
        label: "Profile".into(),
        kind: Kind::Choice { choices: names.clone(), labels: names },
        default: json!(first),
        doc: "The profile to remove".into(),
        group: None,
        blocks_ok: false,
        same_as: None,
    }])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;
    use serde_json::{Value, json};

    use super::*;
    use crate::app::APP;
    use crate::control;

    fn app() -> GlyphCraftApp {
        GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()))
    }

    fn open(app: &mut GlyphCraftApp, dialog: &str, params: Value) -> Result<Value, String> {
        super::super::form::open_command(app, &json!({"dialog": dialog, "params": params}))
    }

    fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
        control::dispatch(app, method, &params).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// Every clean-up dialog opens on a plain font. Clean Up Names lists the change it will make, changes nothing until
    /// Apply, and makes that change then; its second form keeps the line breaks.
    #[test]
    fn clean_up_dialogs_list_what_apply_changes() {
        let mut app = app();
        for id in SPECS.iter().filter(|d| d.follow_up).map(|d| d.id) {
            open(&mut app, id, json!({})).unwrap_or_else(|e| panic!("{id}: {e}"));
            call(&mut app, "ui.dialog.cancel", json!({}));
        }
        let license = json!({"scope": "font", "key": "licenses", "value": " One\nTwo "});
        app.session.execute("font.info.addField", &license).unwrap();
        let text = |app: &GlyphCraftApp| format!("{:?}", app.session.font().unwrap().info.properties);
        let before = text(&app);
        open(&mut app, CLEAN_NAMES_KEEP_LINES, json!({})).unwrap();
        let listed = app.dialogs.open.as_ref().unwrap().values.get("changes").cloned().unwrap();
        assert_eq!(listed, json!(["Font, License: “ One⏎Two ” → One⏎Two"]));
        assert_eq!(text(&app), before, "nothing changes before Apply");
        call(&mut app, "ui.dialog.confirm", json!({}));
        assert!(text(&app).contains("\"One\\nTwo\""), "{}", text(&app));
        open(&mut app, CLEAN_NAMES, json!({})).unwrap();
        call(&mut app, "ui.dialog.confirm", json!({}));
        assert!(text(&app).contains("\"One Two\""), "{}", text(&app));
    }

    /// A name for axis values is added, then renamed with its axis value cleared; a sequence takes a typed character.
    #[test]
    fn names_for_axis_values_and_sequences_are_added_and_edited() {
        let mut app = app();
        assert!(open(&mut app, AXIS_VALUE_NAME, json!({})).is_err(), "a font without axes has no axis values to name");
        app.session.execute("font.axes.add", &json!({})).unwrap();
        let tag = app.session.font().unwrap().axes[0].tag.clone();
        let axis = format!("{AXIS_KEY}{tag}");
        let value = glyphcraft_engine::model::axes::mapping(app.session.font().unwrap(), 0).minimum();
        open(&mut app, AXIS_VALUE_NAME, json!({})).unwrap();
        call(&mut app, "ui.dialog.set", json!({"field": "name", "value": "Text"}));
        call(&mut app, "ui.dialog.set", json!({"field": axis, "value": format_number(value)}));
        call(&mut app, "ui.dialog.set", json!({"field": "names", "value": "de Lesetext"}));
        call(&mut app, "ui.dialog.confirm", json!({}));
        let label = app.session.font().unwrap().info.location_labels[0].clone();
        assert_eq!((label.name.as_str(), label.location, label.names[0].name.as_str()), ("Text", vec![(tag, value)], "Lesetext"));

        open(&mut app, AXIS_VALUE_NAME, json!({"name": "Text"})).unwrap();
        call(&mut app, "ui.dialog.set", json!({"field": "newName", "value": "Book"}));
        call(&mut app, "ui.dialog.set", json!({"field": axis, "value": ""}));
        call(&mut app, "ui.dialog.confirm", json!({}));
        let labels = app.session.font().unwrap().info.location_labels.clone();
        assert_eq!((labels.len(), labels[0].name.as_str(), labels[0].location.len()), (1, "Book", 0));

        open(&mut app, VARIATION_SEQUENCE, json!({})).unwrap();
        call(&mut app, "ui.dialog.set", json!({"field": "base", "value": "一"}));
        call(&mut app, "ui.dialog.set", json!({"field": "glyph", "value": "A"}));
        call(&mut app, "ui.dialog.confirm", json!({}));
        let sequence = app.session.font().unwrap().info.variation_sequences[0].clone();
        assert_eq!((sequence.base, sequence.selector), (0x4E00, 0xFE00));
    }
}
