//! Dialogs of Glyph and Filter menu items over the chosen glyphs.
//!
//! | Dialog | Menu item | Asks for |
//! |---|---|---|
//! | `dialog.setStatus` | Glyph › Set Status | one of the font's statuses, or none; previewed |
//! | `dialog.addSmallCaps` | Glyph › Add Small Caps… | small or petite caps, of which glyphs, the suffix and the height |
//! | `dialog.addSubSuperscripts` | Glyph › Add Subscripts / Superscripts… | the kind (its feature), of which glyphs, the suffix, size, stems and shift |
//! | `dialog.nonLinearTransform` | Filter › Non-Linear Transform… | the expressions for the new x and the new y; previewed |
//!
//! The two that add glyphs run once, on OK. Values left at their standard are not sent, so the command's own defaults
//! apply, which can differ from master to master.

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::status;
use glyphcraft_engine::model::{MAX_COORDINATE, metric};
use serde_json::{Map, Value, json};

use super::fields::{Field, Names};
use super::spec::{DialogSpec, Fields, Shaped};

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new("dialog.setStatus", "Set Status", "glyph.setStatus", Fields::TargetedShaped(status_fields, status_params)),
    DialogSpec::new("dialog.addSmallCaps", "Add Small Caps", "glyph.addSmallCaps", Fields::TargetedShaped(small_cap_fields, small_cap_params))
        .run_on_ok()
        .buttons("Add", "")
        .message("Draws small capitals from the capitals and adds the feature code that uses them. The capitals stay as they are."),
    DialogSpec::new(
        "dialog.addSubSuperscripts",
        "Add Subscripts / Superscripts",
        "glyph.addSubSuperscripts",
        Fields::TargetedShaped(script_fields, script_params),
    )
    .run_on_ok()
    .buttons("Add", "")
    .message("Adds smaller, shifted copies of the glyphs and the feature code that uses them."),
    DialogSpec::new(
        "dialog.nonLinearTransform",
        "Non-Linear Transform",
        "filter.nonLinearTransform",
        Fields::Shaped(Shaped { fields: transform_fields, given: |_, given| Ok(given.clone()), params: transform_params, link: |_, _| {} }),
    )
    .message("Each point moves to the new x and y you write. For a wave, enter x + 20*sin(y/100) as the new x."),
];

fn text<'v>(values: &'v Map<String, Value>, key: &str) -> &'v str {
    values.get(key).and_then(Value::as_str).unwrap_or_default().trim()
}

fn number(values: &Map<String, Value>, key: &str) -> Option<f64> {
    values.get(key).and_then(Value::as_f64)
}

fn on(values: &Map<String, Value>, key: &str) -> bool {
    values.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// The glyphs of the targets, when they name any.
fn chosen(targets: &Map<String, Value>) -> Vec<&str> {
    targets.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
}

/// The choice between the chosen glyphs and `every`; none while no glyph is chosen, when the command takes `every`.
fn scope_field(targets: &Map<String, Value>, every: &str) -> Option<Field> {
    let selected = match chosen(targets).as_slice() {
        [] => return None,
        [one] => format!("Glyph {one}"),
        several => format!("{n} Selected Glyphs", n = several.len()),
    };
    Some(Field::choice("scope", "Make Them From", &[("selected", selected.as_str()), ("every", every)], "selected", "The glyphs that are copied"))
}

/// Without the targets' glyphs, when the scope is every glyph of the kind.
fn put_scope(values: &Map<String, Value>, m: &mut Map<String, Value>) {
    if text(values, "scope") == "every" {
        m.insert("glyphs".into(), Value::Null);
    }
}

const MAX_SUFFIX: usize = 32;

// ── Set Status ──────────────────────────────────────────────────────────────────────────────────────────────────────

const NO_STATUS: &str = "none";

/// The font's statuses and No Status; opens on the status of the first chosen glyph.
fn status_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let font = session.font().map_err(|e| e.to_string())?;
    let mut words: Vec<(String, String)> = status::definitions(font).into_iter().map(|d| (d.code.to_string(), d.name)).collect();
    words.push((NO_STATUS.into(), "No Status".into()));
    let now = chosen(targets).first().and_then(|glyph| status::stored_status(font, glyph)).map(|code| code.to_string());
    let now = now.filter(|code| words.iter().any(|(word, _)| word == code)).unwrap_or_else(|| NO_STATUS.into());
    let choices: Vec<(&str, &str)> = words.iter().map(|(word, label)| (word.as_str(), label.as_str())).collect();
    let field = Field::choice("status", "Status", &choices, &now, "The font's statuses; Font › Status Definitions… changes the list");
    Ok(vec![field.with_names(Names::but(|word| word == NO_STATUS))])
}

fn status_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("status".into(), json!(text(values, "status").parse::<i64>().ok()));
    m
}

// ── Add Small Caps ──────────────────────────────────────────────────────────────────────────────────────────────────

fn small_cap_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let height = super::path::metric_of(session, metric::X_HEIGHT);
    let mut fields: Vec<Field> = scope_field(targets, "Every Glyph").into_iter().collect();
    fields.extend([
        Field::choice(
            "kind",
            "Kind",
            &[("small", "Small Caps"), ("petite", "Petite Caps")],
            "small",
            "Petite caps have a suffix and features of their own",
        ),
        Field::text(
            "suffix",
            "Suffix (if not .sc or .pc)",
            MAX_SUFFIX,
            "Added to the names of the new glyphs; empty: .sc for small caps, .pc for petite caps",
        ),
        Field::bool("includeSymbols", "Figures, Punctuation and Symbols Too", false, "They get a scaled copy as well"),
        Field::bool("ownHeight", "Set the Height", false, "Off: the small-cap height of each master, or its x-height where it has none"),
        Field::number(
            "height",
            "Height",
            1.0,
            MAX_COORDINATE,
            height.max(1.0),
            "The height of the new capitals in font units, while Set the Height is on",
        ),
    ]);
    Ok(fields)
}

fn small_cap_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut m = Map::new();
    put_scope(values, &mut m);
    m.insert("petite".into(), json!(text(values, "kind") == "petite"));
    m.insert("includeSymbols".into(), json!(on(values, "includeSymbols")));
    if !text(values, "suffix").is_empty() {
        m.insert("suffix".into(), json!(text(values, "suffix")));
    }
    if let Some(height) = number(values, "height").filter(|_| on(values, "ownHeight")) {
        m.insert("height".into(), json!(height));
    }
    m
}

// ── Add Subscripts / Superscripts ───────────────────────────────────────────────────────────────────────────────────

/// Each kind's feature with its name; the feature is also the standard suffix.
const KINDS: [(&str, &str); 5] =
    [("sups", "Superscripts"), ("subs", "Subscripts"), ("sinf", "Scientific Inferiors"), ("numr", "Numerators"), ("dnom", "Denominators")];
/// The command's standard size, two thirds, as the field shows it.
const STANDARD_SIZE: f64 = 66.67;
const STANDARD_STEMS: f64 = 75.0;
/// The largest size and stem width in percent: the command takes factors up to 10.
const MAX_PERCENT: f64 = 1_000.0;
/// The command's standard raise of superscripts, in thousandths of the em.
const STANDARD_RAISE: f64 = 450.0;

fn script_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let em = f64::from(session.font().map_err(|e| e.to_string())?.units_per_em);
    let mut fields: Vec<Field> = scope_field(targets, "Figures Zero to Nine").into_iter().collect();
    fields.extend([
        Field::choice("kind", "Kind", &KINDS, "sups", "What the copies are for; decides the feature that uses them and their standard position"),
        Field::text(
            "suffix",
            "Suffix (if not the feature's)",
            MAX_SUFFIX,
            "Added to the names of the new glyphs; empty: .sups, .subs, .sinf, .numr or .dnom",
        ),
        Field::number("size", "Size (%)", 1.0, MAX_PERCENT, STANDARD_SIZE, "The size of the copies in percent of the originals"),
        Field::number("stems", "Stem Width (%)", 1.0, MAX_PERCENT, STANDARD_STEMS, "The stems of the copies in percent of the originals' stems"),
        Field::bool("ownShift", "Set the Vertical Shift", false, "Off: the standard position of the kind"),
        Field::number(
            "shift",
            "Vertical Shift",
            -MAX_COORDINATE,
            MAX_COORDINATE,
            (STANDARD_RAISE * em / 1000.0).round(),
            "Font units up, or down below 0, while Set the Vertical Shift is on",
        ),
    ]);
    Ok(fields)
}

fn script_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut m = Map::new();
    put_scope(values, &mut m);
    let feature = text(values, "kind");
    let suffix = match text(values, "suffix") {
        "" => feature,
        own => own,
    };
    m.insert("feature".into(), json!(feature));
    m.insert("suffix".into(), json!(suffix));
    for (field, key, standard) in [("size", "scale", STANDARD_SIZE), ("stems", "stemScale", STANDARD_STEMS)] {
        if let Some(percent) = number(values, field).filter(|v| *v != standard) {
            m.insert(key.into(), json!(percent / 100.0));
        }
    }
    if let Some(shift) = number(values, "shift").filter(|_| on(values, "ownShift")) {
        m.insert("shiftY".into(), json!(shift));
    }
    m
}

// ── Non-Linear Transform ────────────────────────────────────────────────────────────────────────────────────────────

/// Longest expression the fields take, in characters.
const MAX_EXPRESSION: usize = 1_000;

fn transform_fields(_: &Session) -> Vec<Field> {
    const DOC: &str = "Numbers, + - * / and parentheses; sin, cos, tan (radians), sqrt, abs, min, max, round; x, y, width, xHeight, capHeight, \
                       ascender, descender, unitsPerEm, pi";
    let expression = |key: &str, label: &str| Field { default: json!(key), ..Field::text(key, label, MAX_EXPRESSION, DOC) };
    vec![
        expression("x", "New x"),
        expression("y", "New y"),
        Field::number("tolerance", "Tolerance", 0.01, 100.0, 0.5, "How far, in font units, a curve may be off before it gets more nodes"),
    ]
}

/// An empty expression leaves its coordinate as it is.
fn transform_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut m = Map::new();
    for key in ["x", "y"] {
        let given = text(values, key);
        m.insert(key.into(), json!(if given.is_empty() { key } else { given }));
    }
    m.insert("tolerance".into(), json!(number(values, "tolerance").unwrap_or(0.5)));
    m
}
