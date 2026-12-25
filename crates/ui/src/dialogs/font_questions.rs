//! Small dialogs that ask what one menu command needs.
//!
//! | Menu item | Dialog | Asks for |
//! |---|---|---|
//! | File › Browse Versions… | `dialog.browseVersions` | which kept version of the file to go back to (`file.revertTo`) |
//! | File › Import › Import Kerning from Metrics File… | `dialog.importKerningFile` | the AFM or PFM file, the master, and what happens to pairs the font has |
//! | Edit › Selection › Store Selection | `dialog.storeSelection` | the name the canvas selection is kept under |
//! | Font › Kerning › Build Kerning Groups… | `dialog.buildKerningGroups` | how alike two sides must be, and the sides |
//! | Glyph › Build Glyphs from Constructions… | `dialog.buildFromConstructions` | the rules, typed or from a file |
//!
//! Nothing runs until OK, which is one undo step. [`notice`] is the status line after the last two.

use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::GROUP_DIFFERENCE;
use glyphcraft_engine::model::MAX_NAME_LEN;
use serde_json::{Map, Value, json};

use super::export::master_field;
use super::fields::{Field, Kind, MAX_CHOICES, Names, Needed};
use super::spec::{DialogSpec, Fields, Shaped};
use crate::app::GlyphCraftApp;
use crate::app::notices;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::shell::kerning_tools::MAX_DIFFERENCE;

/// Lists the versions; its menu item opens the dialog of [`REVERT`].
const VERSIONS: &str = "file.listVersions";
const REVERT: &str = "file.revertTo";
const GROUPS: &str = "kerning.buildGroups";
const CONSTRUCTIONS: &str = "font.buildFromConstructions";
/// Longest rules text the box takes, in characters; a longer text comes from a file.
const MAX_RULES_TEXT: usize = 1 << 20;
const RULE_LINES: usize = 10;
/// Most numbered names tried for a stored selection.
const MAX_NUMBER: usize = 999;

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new("dialog.browseVersions", "Browse Versions", REVERT, Fields::Targeted(version_fields))
        .run_on_ok()
        .buttons("Revert", "")
        .message("The version replaces what is open. The file stays as it is until you save, and Undo brings the open state back."),
    DialogSpec::new(
        "dialog.importKerningFile",
        "Import Kerning from Metrics File",
        "file.importMetricsFile",
        Fields::Shaped(Shaped { fields: kerning_file_fields, given: as_given, params: kerning_file_params, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Import", ""),
    DialogSpec::new("dialog.storeSelection", "Store Selection", "edit.storeSelection", Fields::Targeted(store_fields))
        .run_on_ok()
        .buttons("Store", "")
        .message("Edit › Selection › Recall Selection selects it again. A name in use is replaced."),
    DialogSpec::new(
        "dialog.buildKerningGroups",
        "Build Kerning Groups",
        GROUPS,
        Fields::Shaped(Shaped { fields: group_fields, given: group_given, params: Map::clone, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Build", "")
    .from_window(group_window)
    .message("Groups glyphs whose sides have the same shape: the glyphs selected in Font View, else every letter and figure."),
    DialogSpec::new(
        "dialog.buildFromConstructions",
        "Build Glyphs from Constructions",
        CONSTRUCTIONS,
        Fields::Shaped(Shaped { fields: rule_fields, given: as_given, params: rule_params, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Build", "")
    .message("One rule per line, such as Aacute = A + acute@center,top. Rules typed here go before the file."),
];

craft::ui::words! {
    /// The words of these dialogs outside their fields.
    pub struct QuestionWords {
        no_versions: "glyphcraftQuestions.noVersions" = "Browse Versions: no earlier version of this file is kept. Turn on Use Versions in the General section of the settings, and each save keeps one.";
        /// The name a stored selection is offered, before a number.
        selection: "glyphcraftQuestions.selection" = "Selection";
        left_groups: count "glyphcraftQuestions.leftGroups" = "{n} left group" | "{n} left groups";
        right_groups: count "glyphcraftQuestions.rightGroups" = "{n} right group" | "{n} right groups";
        /// How many groups of left and of right sides.
        groups: template "glyphcraftQuestions.groups" = "{left}, {right}";
        no_groups: "glyphcraftQuestions.noGroups" = "no two glyphs without a group are alike enough";
        /// How many glyphs were built and skipped, and how many rules could not be used.
        built: count "glyphcraftQuestions.built" = "{n} built" | "{n} built";
        skipped: count "glyphcraftQuestions.skipped" = "{n} skipped" | "{n} skipped";
        unusable: count "glyphcraftQuestions.unusable" = "{n} rule not used" | "{n} rules not used";
        /// `rules` is how many could not be used, and `why` what is wrong with the first.
        first_unusable: template "glyphcraftQuestions.firstUnusable" = "{rules} (line {line}: {why})";
    }
}

/// File › Browse Versions… opens the dialog of Revert To Version; `false` for any other command.
pub fn fired(app: &mut GlyphCraftApp, id: &str) -> bool {
    if id != VERSIONS {
        return false;
    }
    if let Some(spec) = super::for_command(REVERT)
        && let Err(e) = super::form::open(app, &spec, &Map::new())
    {
        app.status = e;
    }
    true
}

fn as_given(_: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    Ok(given.clone())
}

// ── Browse Versions ────────────────────────────────────────────────────────────────────────────

/// `2026-12-23 14:05 (120 KB)`.
fn version_label(version: &Value) -> String {
    let saved = version.get("savedAt").and_then(Value::as_i64);
    let id = || version.get("version").and_then(Value::as_str).unwrap_or_default().to_string();
    let when = saved.and_then(crate::app::clock::local_minute_at).unwrap_or_else(id);
    match version.get("bytes").and_then(Value::as_u64) {
        Some(bytes) => format!("{when} ({} KB)", bytes.div_ceil(1024)),
        None => when,
    }
}

fn version_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let found = session.execute(VERSIONS, &json!({})).map_err(|e| e.to_string())?;
    let list = found.get("versions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let (choices, labels): (Vec<String>, Vec<String>) =
        list.iter().filter_map(|v| Some((v.get("version")?.as_str()?.to_string(), version_label(v)))).take(MAX_CHOICES).unzip();
    let Some(newest) = choices.first().cloned() else { return Err(QuestionWords::english().no_versions.as_str().to_string()) };
    Ok(vec![Field {
        kind: Kind::Choice { choices, labels },
        default: json!(newest),
        names: Names::CHOICES,
        ..Field::choice("version", "Saved", &[], "", "The version to go back to, newest first")
    }])
}

// ── Import Kerning from Metrics File ───────────────────────────────────────────────────────────

fn kerning_file_fields(session: &Session) -> Vec<Field> {
    vec![
        Field::open_file("path", "File", &["afm", "pfm"], "The AFM or PFM file to read the kerning pairs from"),
        master_field(session, "master", "Into Master", "The master the pairs go into"),
        Field::choice(
            "merge",
            "Pairs the Font Has",
            &[("replace", "Take the File's Value"), ("addMissing", "Keep the Font's Value")],
            "replace",
            "What happens to a pair that is in both the file and the font",
        ),
    ]
}

fn kerning_file_params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = v.clone();
    if let Some(master) = out.remove("master") {
        out.insert("masters".into(), json!([master]));
    }
    out
}

// ── Store Selection ────────────────────────────────────────────────────────────────────────────

/// The name field, starting with the first free `Selection 1`, `Selection 2`….
fn store_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let glyph = targets.get("glyph").and_then(Value::as_str).ok_or("Store Selection: edit a glyph and select something first")?;
    let taken = stored_names(session, glyph);
    let base = QuestionWords::english().selection.as_str().to_string();
    let name = (1..=MAX_NUMBER).map(|n| format!("{base} {n}")).find(|name| !taken.contains(name)).unwrap_or_else(|| base.clone());
    Ok(vec![Field { default: json!(name), ..Field::text("name", "Name", MAX_NAME_LEN, "The name to find the selection by") }])
}

/// The names of the stored selections of `glyph`, in stored order.
pub fn stored_names(session: &mut Session, glyph: &str) -> Vec<String> {
    let found = session.query("edit.getStoredSelections", &json!({"glyph": glyph})).unwrap_or(Value::Null);
    let list = found.get("selections").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|s| s.get("name")?.as_str().map(str::to_string)).collect()
}

// ── Build Kerning Groups ───────────────────────────────────────────────────────────────────────

/// The dialog stores the groups; the command alone only proposes them.
fn group_window(_: &GlyphCraftApp) -> Map<String, Value> {
    Map::from_iter([("apply".to_string(), json!(true))])
}

/// One glyph makes no group, so the edited glyph alone stands for every letter and figure.
fn group_given(_: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = given.clone();
    for key in ["glyph", "layer", "layers"] {
        out.remove(key);
    }
    if out.get("glyphs").and_then(Value::as_array).is_none_or(|l| l.len() < 2) {
        out.remove("glyphs");
    }
    Ok(out)
}

fn group_fields(session: &Session) -> Vec<Field> {
    let em = session.font().map_or(1000.0, |font| f64::from(font.units_per_em));
    vec![
        Field::number(
            "maxDifference",
            "Largest Difference",
            0.0,
            MAX_DIFFERENCE,
            (GROUP_DIFFERENCE * em).round(),
            "How far apart, in font units, the sides of two glyphs in one group may be on average",
        ),
        Field::choice("side", "Sides", &[("both", "Both"), ("left", "Left"), ("right", "Right")], "both", "The sides to build groups for"),
        Field::bool("replaceExisting", "Replace Existing Groups", false, "Also regroup glyphs that have a group already"),
    ]
}

// ── Build Glyphs from Constructions ────────────────────────────────────────────────────────────

fn rule_fields(_: &Session) -> Vec<Field> {
    vec![
        Field::text_area("rules", "Rules", MAX_RULES_TEXT, RULE_LINES, "The construction rules, one per line"),
        Field::open_file("path", "Rules File", &[], "A text file of construction rules, read when no rules are typed")
            .needed(Needed::While { key: "rules", is: "" }),
        Field::bool("overwrite", "Rebuild Glyphs That Exist", true, "Off: glyphs the font has stay as they are"),
    ]
}

/// Typed rules win over the file. Rebuilding is left to the rules' own setting unless it is turned off.
fn rule_params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let rules = v.get("rules").and_then(Value::as_str).unwrap_or_default();
    match v.get("path") {
        Some(path) if rules.trim().is_empty() => out.insert("path".into(), path.clone()),
        _ => out.insert("rules".into(), json!(rules)),
    };
    if v.get("overwrite").and_then(Value::as_bool) == Some(false) {
        out.insert("overwrite".into(), json!(false));
    }
    out
}

// ── The status line ────────────────────────────────────────────────────────────────────────────

/// What Build Kerning Groups and Build Glyphs from Constructions did: `… : 5 left groups, 4 right groups`,
/// `… : 12 built, 1 rule not used (line 3: …)`. `None` for any other command.
pub fn notice(id: &str, reply: &Value) -> Option<String> {
    written(&Tongue::default(), id, reply).map(notices::plain)
}

/// [`notice`] in the language of `t`.
pub fn written(t: &Tongue, id: &str, reply: &Value) -> Option<String> {
    let words = t.words::<QuestionWords>();
    let count = |list: Option<&Value>| list.and_then(Value::as_array).map_or(0, Vec::len);
    let said = match id {
        GROUPS => {
            let groups = reply.get("groups")?;
            let (left, right) = (count(groups.get("left")), count(groups.get("right")));
            if left == 0 && right == 0 {
                words.no_groups.as_str().to_string()
            } else {
                let (left, right) = (notices::counted(t, &words.left_groups, left), notices::counted(t, &words.right_groups, right));
                words.groups.fill(&[("left", &left), ("right", &right)])
            }
        }
        CONSTRUCTIONS => {
            let mut parts = vec![notices::counted(t, &words.built, count(reply.get("built")))];
            let skipped = count(reply.get("skipped"));
            if skipped > 0 {
                parts.push(notices::counted(t, &words.skipped, skipped));
            }
            let errors = reply.get("errors").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            if let Some(first) = errors.first() {
                let line = first.get("line").and_then(Value::as_u64).unwrap_or(0).to_string();
                let why = plain_text::reason(t, first.get("message").and_then(Value::as_str).unwrap_or_default(), None);
                let rules = notices::counted(t, &words.unusable, errors.len());
                parts.push(words.first_unusable.fill(&[("rules", &rules), ("line", &line), ("why", &why)]));
            }
            parts.join(", ")
        }
        _ => return None,
    };
    if t.is_english() {
        let label = glyphcraft_engine::find_command(id).map_or(id, |spec| spec.label).trim_end_matches('…');
        return Some(format!("{label}: {said}"));
    }
    Some(notices::of_command(t, id, &said))
}
