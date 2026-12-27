//! The cautions Font Info gives about values it accepts: a family name outside ASCII or too long, a
//! large units per em, an unsafe or long style name, style linking across families, a weight class
//! between the standard steps, a vendor ID of another length and an incomplete web address. Each message comes from one function here, so the commands that
//! set a value, the queries that read it and the Font Info window use the same words.
//!
//! Rows: `fontInfo.unitsPerEm.limits`, `fontInfo.styleName.limits`,
//! `fontInfo.styleLinking.sameFamily`, `fontInfo.weightClass.range` (M7.23).

use glyphcraft_model::{Font, Instance, Properties, StyleClass};

use crate::target::instance_name;

/// Family and style name together longer than this may fail in older software.
pub const MAX_SAFE_NAME_CHARS: usize = 20;

/// The standard weight classes; the handbook notes that some applications refuse the others.
pub const STANDARD_WEIGHT_CLASSES: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];

/// One warning and the Font Info field it belongs under: `familyName` or `unitsPerEm` on the Font
/// tab; `styleName`, `styleLinking` or `weightClass` on the Exports tab; the vendor ID and the web
/// addresses on both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub field: &'static str,
    pub message: String,
}

impl Warning {
    fn new(field: &'static str, message: String) -> Self {
        Self { field, message }
    }
}

/// Older menus show a family name up to this long.
pub const MAX_FAMILY_NAME_CHARS: usize = 31;

/// The characters of a vendor ID.
const VENDOR_ID_CHARS: usize = 4;

/// The cautions about a family name: characters other than ASCII letters, digits and spaces, and more than
/// [`MAX_FAMILY_NAME_CHARS`] of them.
pub fn family_name(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let name = name.trim();
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
        out.push(
            "The family name has signs other than A–Z, figures and spaces. They can stop the font from exporting or installing. Add names in other scripts under other languages."
                .to_string(),
        );
    }
    let count = name.chars().count();
    if count > MAX_FAMILY_NAME_CHARS {
        out.push(format!("The family name has {count} characters. Some older menus can't take more than {MAX_FAMILY_NAME_CHARS}."));
    }
    out
}

/// The caution about the text of a field that holds a vendor ID or a web address; none for another field and an empty text.
pub fn field_text(key: &str, text: &str) -> Option<String> {
    let text = text.trim();
    let web = |whose: &str| {
        let complete = ["https://", "http://"].iter().any(|scheme| text.starts_with(scheme));
        (!complete).then(|| format!("The web address of the {whose} should start with https://."))
    };
    match key {
        _ if text.is_empty() || text.contains("{{{") => None,
        "vendorID" => (text.chars().count() != VENDOR_ID_CHARS).then(|| format!("A vendor ID has {VENDOR_ID_CHARS} characters, such as ABCD.")),
        "designerURL" => web("designer"),
        "manufacturerURL" => web("manufacturer"),
        "licenseURL" => web("license"),
        _ => None,
    }
}

/// The cautions of [`field_text`] about the fields of one scope.
fn fields(properties: &Properties) -> impl Iterator<Item = Warning> {
    ["vendorID", "designerURL", "manufacturerURL", "licenseURL"]
        .into_iter()
        .filter_map(|key| Some(Warning::new(key, field_text(key, properties.value(key)?)?)))
}

/// The handbook's cautions about large units per em, each strictly above its threshold: 3000
/// (some applications), 4096 (glyph widths of CFF-flavoured fonts) and 5000 (some design
/// applications).
pub fn units_per_em(upm: u16) -> Vec<String> {
    let mut out = Vec::new();
    if upm > 3000 {
        out.push("Some apps have trouble with more than 3000 units per em.".to_string());
    }
    if upm > 4096 {
        out.push("In OTF fonts, the widths of the glyphs can be wrong above 4096 units per em.".to_string());
    }
    if upm > 5000 {
        out.push("Some design apps have trouble with more than 5000 units per em.".to_string());
    }
    out
}

/// The warnings of the Font tab's fields, in field order.
pub fn font(font: &Font) -> Vec<Warning> {
    let mut out: Vec<Warning> = family_name(&font.family_name).into_iter().map(|m| Warning::new("familyName", m)).collect();
    out.extend(crate::family_names::apart(font).map(|m| Warning::new("familyName", m)));
    out.extend(units_per_em(font.units_per_em).into_iter().map(|m| Warning::new("unitsPerEm", m)));
    out.extend(fields(&font.info.properties));
    out
}

/// The family name an instance exports with: its own ([`own_family`]), else the font's.
pub fn family_of<'a>(font: &'a Font, inst: &'a Instance) -> &'a str {
    own_family(inst).unwrap_or(font.family_name.as_str())
}

/// The family name an instance states itself: its familyNames field, else its familyName parameter (where files of format 2
/// hold the field).
pub fn own_family(inst: &Instance) -> Option<&str> {
    let property = inst.properties.value("familyNames").or_else(|| inst.properties.value("familyName"));
    property.or_else(|| inst.params.get("familyName").and_then(|v| v.as_str()))
}

/// Whether the instance carries an abbreviated PostScript name.
fn has_postscript_name(inst: &Instance) -> bool {
    ["postscriptFontName", "postscriptFontNames"].iter().any(|k| inst.properties.get(k).is_some() || inst.params.get(k).is_some())
}

/// The handbook's advice on style names: ASCII letters, digits, spaces and hyphens only; family
/// and style name within [`MAX_SAFE_NAME_CHARS`] characters unless a PostScript name is set.
pub fn style_name(font: &Font, inst: &Instance) -> Vec<String> {
    let mut out = Vec::new();
    let name = &inst.name;
    if name.chars().any(|c| !(c.is_ascii_alphanumeric() || c == ' ' || c == '-')) {
        out.push(format!(
            "The style name “{name}” has signs other than A–Z, figures, spaces and hyphens. Some apps can't show them. Add names in other scripts under other languages."
        ));
    }
    let family = family_of(font, inst);
    let total = family.chars().count().saturating_add(name.chars().count());
    if total > MAX_SAFE_NAME_CHARS && !has_postscript_name(inst) {
        out.push(format!(
            "“{family}” and “{name}” together have {total} characters. Older apps can fail above {MAX_SAFE_NAME_CHARS}. Give this style a shorter PostScript Name and Full Name."
        ));
    }
    out
}

/// A warning when a bold or italic instance links to a style that this font's static instances
/// export only under other family names: style linking works only within one family. One font may
/// hold a Regular for each of its families, so any of that name in the same family will do. A
/// base not in this font is not checked.
pub fn style_link(font: &Font, inst: &Instance) -> Option<String> {
    let base = inst.link_style.as_deref()?;
    if !inst.is_bold && !inst.is_italic {
        return None;
    }
    let own = family_of(font, inst);
    let families: Vec<&str> = font.instances.iter().filter(|b| b.kind.is_none() && instance_name(b) == base).map(|b| family_of(font, b)).collect();
    let theirs = families.first()?;
    (!families.contains(&own))
        .then(|| format!("“{}” is in the family “{own}”, but “{base}” is in “{theirs}”. Only styles of one family can be linked.", inst.name))
}

/// A warning when a weight class is not one of [`STANDARD_WEIGHT_CLASSES`].
pub fn weight_class(class: f64) -> Option<String> {
    let standard = STANDARD_WEIGHT_CLASSES.iter().any(|&w| f64::from(w) == class);
    (!standard).then(|| format!("The weight class {class} isn't one of the usual steps 100, 200 … 900. Some apps refuse such a font."))
}

/// The weight class warning of an instance; none when the source states no class (400) or names
/// one (`Bold`).
pub fn instance_weight_class(inst: &Instance) -> Option<String> {
    match inst.weight_class {
        Some(StyleClass::Number(n)) => weight_class(n),
        _ => None,
    }
}

/// The warnings of one export entry's Exports tab fields, in field order. A variable font
/// setting has no style linking or weight class to warn about.
pub fn instance(font: &Font, inst: &Instance) -> Vec<Warning> {
    let mut out: Vec<Warning> = style_name(font, inst).into_iter().map(|m| Warning::new("styleName", m)).collect();
    if inst.kind.is_none() {
        out.extend(style_link(font, inst).map(|m| Warning::new("styleLinking", m)));
        out.extend(instance_weight_class(inst).map(|m| Warning::new("weightClass", m)));
    }
    out.extend(fields(&inst.properties));
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn named(name: &str) -> Instance {
        Instance { name: name.into(), ..Default::default() }
    }

    #[test]
    fn units_per_em_warns_strictly_above_each_threshold() {
        assert!(units_per_em(3000).is_empty());
        assert_eq!(units_per_em(3001).len(), 1);
        assert_eq!(units_per_em(4096).len(), 1, "the CFF caution is for more than 4096");
        assert_eq!(units_per_em(4097).len(), 2);
        assert_eq!(units_per_em(5001).len(), 3);
        let mut f = Font::new("Test Sans");
        f.units_per_em = 4097;
        let fields: Vec<&str> = font(&f).iter().map(|w| w.field).collect();
        assert_eq!(fields, ["unitsPerEm", "unitsPerEm"]);
    }

    #[test]
    fn instance_warnings_name_their_fields() {
        let mut f = Font::new("Test Sans");
        let mut regular = named("Regular");
        regular.properties.set("familyNames", "Test Sans Display", true);
        // 31 characters with the family: over the safe length.
        let mut italic = named("Extra Condensed Italic");
        italic.is_italic = true;
        italic.link_style = Some("Regular".into());
        italic.weight_class = Some(StyleClass::Number(350.0));
        f.instances = Arc::new(vec![regular, italic.clone()]);
        let fields: Vec<&str> = instance(&f, &italic).iter().map(|w| w.field).collect();
        assert_eq!(fields, ["styleName", "styleLinking", "weightClass"]);

        // A Regular in the italic's own family, after the other one, is its base.
        let mut own = f.clone();
        Arc::make_mut(&mut own.instances).push(named("Regular"));
        assert_eq!(style_link(&f, &italic).map(|m| m.contains("“Test Sans Display”")), Some(true));
        assert_eq!(style_link(&own, &italic), None);

        let mut setting = italic;
        setting.kind = Some("variable".into());
        let fields: Vec<&str> = instance(&f, &setting).iter().map(|w| w.field).collect();
        assert_eq!(fields, ["styleName"], "a variable font setting has no linking or class");
    }

    #[test]
    fn a_family_named_by_a_parameter_is_the_instances_family() {
        let mut f = Font::new("Test Sans");
        let mut regular = named("Regular");
        regular.properties.set("familyNames", "Other Sans", true);
        let mut italic = named("Italic");
        italic.is_italic = true;
        italic.link_style = Some("Regular".into());
        italic.params.set("familyName", glyphcraft_model::plist::Value::String("Other Sans".into()));
        f.instances = Arc::new(vec![regular, italic.clone()]);
        assert_eq!(family_of(&f, &italic), "Other Sans");
        assert_eq!(style_link(&f, &italic), None);
    }

    #[test]
    fn weight_class_warns_between_and_beyond_the_standard_steps() {
        assert!(weight_class(400.0).is_none());
        assert!(weight_class(900.0).is_none());
        assert!(weight_class(350.0).is_some());
        assert!(weight_class(1000.0).is_some());
        assert!(weight_class(1.0).is_some());
        assert!(instance_weight_class(&named("Regular")).is_none(), "no stated class is 400");
    }
}
