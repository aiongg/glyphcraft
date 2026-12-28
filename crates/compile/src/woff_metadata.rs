//! The extended metadata and private data of WOFF and WOFF2 files (rows: `woff.open`,
//! `woff.export`, `woff2.export`).
//!
//! The metadata is written from a UFO's `woff*` font-information keys, which are parameters of
//! the same names here, in the XML of the WOFF specification
//! (<https://www.w3.org/TR/WOFF/#Metadata>), from the data shapes of UFO 3 `fontinfo.plist`.
//! The blocks of an opened web font are kept in the font's extra data (family
//! [`Family::Binary`]); an export writes them back, with metadata from the font information
//! taking the place of the kept block. Nothing is merged between the two.

use std::sync::Arc;

use glyphcraft_model::plist::{Data, Dict, Value};
use glyphcraft_model::{Family, Font, Params, Target, param_flag};

use crate::var;

const METADATA_KEY: &str = "woff.metadata";
const PRIVATE_KEY: &str = "woff.privateData";

const WEBFONT_ONLY: &str = "Webfont Only";

/// The optional blocks of a web font, without the container's types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebBlocks {
    /// `majorVersion` and `minorVersion` of the header, when `woffMajorVersion` or
    /// `woffMinorVersion` is set (the other is then 0).
    pub version: Option<(u16, u16)>,
    pub metadata: Option<Vec<u8>>,
    pub private: Option<Vec<u8>>,
}

/// Keeps the blocks of an opened web font in `font`, replacing blocks kept before. An empty block
/// is none; one above `limit` bytes is left out, with a warning.
pub fn keep(font: &mut Font, metadata: Option<&[u8]>, private: Option<&[u8]>, limit: usize, warnings: &mut Vec<String>) {
    let extra = Arc::make_mut(&mut font.extra);
    for (key, what, block) in [(METADATA_KEY, "metadata", metadata), (PRIVATE_KEY, "private data", private)] {
        extra.remove(Family::Binary, key);
        let Some(block) = block.filter(|b| !b.is_empty()) else { continue };
        if block.len() > limit {
            warnings.push(format!("the web font's {what} is larger than {limit} bytes and was not kept"));
            continue;
        }
        extra.insert(Family::Binary, key, Value::Data(Data::new(block.to_vec())));
    }
}

/// The blocks to write with a font of the parameters `params`, built from `font`. Webfont Only
/// leaves the metadata out. A value of the wrong shape is left out, and so is a block above
/// `limit` bytes, each with a warning.
pub fn blocks(font: &Font, params: &Params, limit: usize, warnings: &mut Vec<String>) -> WebBlocks {
    let kept = |key: &str, what: &str, warnings: &mut Vec<String>| match font.extra.get(Family::Binary, key) {
        Some(Value::Data(d)) if d.bytes().len() > limit => {
            warnings.push(format!("the kept web font {what} is larger than {limit} bytes and was not written"));
            None
        }
        Some(Value::Data(d)) if !d.bytes().is_empty() => Some(d.bytes().to_vec()),
        _ => None,
    };
    let metadata = if params.get(WEBFONT_ONLY).and_then(param_flag) == Some(true) {
        None
    } else {
        xml(params, limit, warnings).map(String::into_bytes).or_else(|| kept(METADATA_KEY, "metadata", warnings))
    };
    WebBlocks { version: version(params, warnings), metadata, private: kept(PRIVATE_KEY, "private data", warnings) }
}

/// The parameters a compile of the master `id` reads ([`Font::resolve`]); the font's own when there
/// is no such master.
pub fn master_params(font: &Font, id: &str) -> Params {
    let bare = Font { glyphs: Default::default(), ..font.clone() };
    match bare.resolve(&Target::Master(id.to_string())) {
        Ok(resolved) => resolved.params,
        Err(_) => Params(font.info.params.0.iter().filter(|p| !p.disabled).cloned().collect()),
    }
}

/// The parameters the variable font of the setting at index `setting` of the instances is compiled
/// with: its origin master's ([`master_params`]) with the setting's in their place.
pub fn variable_params(font: &Font, setting: Option<usize>) -> Params {
    let font = var::setting_font(font, setting);
    let origin = var::variable_designspace(&font, setting).ok().and_then(|d| d.origin().map(|m| m.id.clone()));
    let Some(id) = origin.or_else(|| glyphcraft_model::axes::origin(&font).map(|m| m.id.clone())) else { return Params::default() };
    master_params(&font, &id)
}

fn version(params: &Params, warnings: &mut Vec<String>) -> Option<(u16, u16)> {
    let mut read = |name: &str| -> Option<u16> {
        let value = params.get(name)?;
        let number = match value {
            Value::Number(n) => Some(n.value().as_f64()),
            Value::String(s) => s.as_str().trim().parse::<f64>().ok(),
            _ => None,
        };
        match number.filter(|n| n.fract() == 0.0 && (0.0..=f64::from(u16::MAX)).contains(n)) {
            // A whole number in range, checked above.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Some(n) => Some(n as u16),
            None => {
                warnings.push(format!("`{name}` was not applied: it is not a whole number from 0 to 65535"));
                None
            }
        }
    };
    let (major, minor) = (read("woffMajorVersion"), read("woffMinorVersion"));
    (major.is_some() || minor.is_some()).then(|| (major.unwrap_or(0), minor.unwrap_or(0)))
}

/// The metadata XML of the `woffMetadata*` parameters; `None` when they give no element.
fn xml(params: &Params, limit: usize, warnings: &mut Vec<String>) -> Option<String> {
    let mut w = Writer { out: String::new(), limit, warnings };
    if let Some((name, d)) = w.dict_param(params, "woffMetadataUniqueID") {
        let attrs = w.attributes(d, name, &["id"], &[]);
        if let Some(attrs) = attrs {
            w.push(&format!("  <uniqueid{attrs}/>\n"));
        }
    }
    if let Some((name, d)) = w.dict_param(params, "woffMetadataVendor")
        && let Some(attrs) = w.attributes(d, name, &["name"], &["url", "dir", "class"])
    {
        w.push(&format!("  <vendor{attrs}/>\n"));
    }
    if let Some((name, d)) = w.dict_param(params, "woffMetadataCredits") {
        let credits: Vec<String> = w
            .dicts(d, "credits", name)
            .into_iter()
            .filter_map(|c| w.attributes(c, name, &["name"], &["url", "role", "dir", "class"]))
            .map(|attrs| format!("    <credit{attrs}/>\n"))
            .collect();
        w.element("credits", "", &credits);
    }
    for (param, element, optional, needs_text) in [
        ("woffMetadataDescription", "description", &["url"][..], true),
        ("woffMetadataLicense", "license", &["url", "id"][..], false),
        ("woffMetadataCopyright", "copyright", &[][..], true),
        ("woffMetadataTrademark", "trademark", &[][..], true),
    ] {
        let Some((name, d)) = w.dict_param(params, param) else { continue };
        let Some(attrs) = w.attributes(d, name, &[], optional) else { continue };
        let texts = if needs_text || d.get("text").is_some() { w.texts(d, "text", name, "text", "    ") } else { Vec::new() };
        if !texts.is_empty() {
            w.element(element, &attrs, &texts);
        } else if !needs_text && !attrs.is_empty() {
            w.push(&format!("  <{element}{attrs}/>\n"));
        }
    }
    if let Some((name, d)) = w.dict_param(params, "woffMetadataLicensee")
        && let Some(attrs) = w.attributes(d, name, &["name"], &["dir", "class"])
    {
        w.push(&format!("  <licensee{attrs}/>\n"));
    }
    w.extensions(params);
    if w.out.is_empty() {
        return None;
    }
    let out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<metadata version=\"1.0\">\n{}</metadata>\n", w.out);
    if out.len() > limit {
        w.warnings.push(format!("the web font metadata of the font information is larger than {limit} bytes and was not written"));
        return None;
    }
    Some(out)
}

struct Writer<'w> {
    out: String,
    limit: usize,
    warnings: &'w mut Vec<String>,
}

impl Writer<'_> {
    fn warn(&mut self, name: &str, what: &str) {
        let message = format!("`{name}`: {what}");
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    /// Adds `text`, unless the metadata is already past the limit (which [`xml`] then reports).
    fn push(&mut self, text: &str) {
        if self.out.len() <= self.limit {
            self.out.push_str(text);
        }
    }

    fn element(&mut self, element: &str, attributes: &str, children: &[String]) {
        if children.is_empty() {
            return;
        }
        self.push(&format!("  <{element}{attributes}>\n"));
        for child in children {
            self.push(child);
        }
        self.push(&format!("  </{element}>\n"));
    }

    fn dict_param<'p>(&mut self, params: &'p Params, name: &'static str) -> Option<(&'static str, &'p Dict)> {
        let value = params.get(name)?;
        let dict = value.as_dict();
        if dict.is_none() {
            self.warn(name, "left out, because it is not a dictionary");
        }
        dict.map(|d| (name, d))
    }

    /// The dictionaries of the list `key` of `d`.
    fn dicts<'d>(&mut self, d: &'d Dict, key: &str, name: &str) -> Vec<&'d Dict> {
        let Some(list) = d.get(key).and_then(Value::as_array) else {
            self.warn(name, &format!("`{key}` is missing or not a list"));
            return Vec::new();
        };
        let out: Vec<&Dict> = list.items.iter().filter_map(Value::as_dict).collect();
        if out.len() < list.items.len() {
            self.warn(name, &format!("an entry of `{key}` that is not a dictionary was left out"));
        }
        out
    }

    /// The attributes `required` and `optional` of `d`, each with a leading space; `None`, with a
    /// warning, when a required one is missing or empty.
    fn attributes(&mut self, d: &Dict, name: &str, required: &[&str], optional: &[&str]) -> Option<String> {
        let mut out = String::new();
        for (key, needed) in required.iter().map(|k| (*k, true)).chain(optional.iter().map(|k| (*k, false))) {
            let value = d.get(key);
            let text = value.and_then(Value::as_str);
            if value.is_some() && text.is_none() {
                self.warn(name, &format!("`{key}` is not text and was left out"));
            }
            match text.filter(|t| !t.is_empty()) {
                Some(t) if key == "dir" && !matches!(t, "ltr" | "rtl") => self.warn(name, "a `dir` that is neither ltr nor rtl was left out"),
                Some(t) => {
                    out.push_str(&format!(" {key}=\""));
                    escape(t, true, &mut out);
                    out.push('"');
                }
                None if needed => {
                    self.warn(name, &format!("left out, because it has no `{key}`"));
                    return None;
                }
                None => {}
            }
        }
        Some(out)
    }

    /// One `element` per entry of the localised list `key`: `{text, language?, dir?, class?}`.
    fn texts(&mut self, d: &Dict, key: &str, name: &str, element: &str, indent: &str) -> Vec<String> {
        let mut out = Vec::new();
        for entry in self.dicts(d, key, name) {
            let Some(text) = entry.get("text").and_then(Value::as_str) else {
                self.warn(name, &format!("an entry of `{key}` without text was left out"));
                continue;
            };
            let Some(mut attrs) = self.attributes(entry, name, &[], &["dir", "class"]) else { continue };
            if let Some(language) = entry.get("language").and_then(Value::as_str).filter(|l| !l.is_empty()) {
                let mut lang = String::from(" xml:lang=\"");
                escape(language, true, &mut lang);
                lang.push('"');
                attrs.insert_str(0, &lang);
            }
            let mut line = format!("{indent}<{element}{attrs}>");
            escape(text, false, &mut line);
            line.push_str(&format!("</{element}>\n"));
            out.push(line);
        }
        out
    }

    fn extensions(&mut self, params: &Params) {
        const NAME: &str = "woffMetadataExtensions";
        let Some(value) = params.get(NAME) else { return };
        let Some(list) = value.as_array() else {
            self.warn(NAME, "left out, because it is not a list");
            return;
        };
        for extension in &list.items {
            if self.out.len() > self.limit {
                return;
            }
            let Some(extension) = extension.as_dict() else {
                self.warn(NAME, "an extension that is not a dictionary was left out");
                continue;
            };
            let Some(attrs) = self.attributes(extension, NAME, &[], &["id"]) else { continue };
            let mut children = if extension.get("names").is_some() { self.texts(extension, "names", NAME, "name", "    ") } else { Vec::new() };
            let mut items = 0usize;
            for item in self.dicts(extension, "items", NAME) {
                let Some(item_attrs) = self.attributes(item, NAME, &[], &["id"]) else { continue };
                let names = self.texts(item, "names", NAME, "name", "      ");
                let values = self.texts(item, "values", NAME, "value", "      ");
                if names.is_empty() || values.is_empty() {
                    self.warn(NAME, "an item without both a name and a value was left out");
                    continue;
                }
                children.push(format!("    <item{item_attrs}>\n{}{}    </item>\n", names.concat(), values.concat()));
                items += 1;
            }
            if items == 0 {
                self.warn(NAME, "an extension without items was left out");
                continue;
            }
            self.element("extension", &attrs, &children);
        }
    }
}

/// Appends `text` as XML character data, or as the value of a double-quoted attribute. Characters
/// XML 1.0 cannot hold are dropped.
fn escape(text: &str, attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            // A parser turns these into a space or a line feed when written as they are.
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' | '\n' => out.push(c),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::Param;
    use glyphcraft_model::PerAxis;
    use glyphcraft_model::plist::{Array, Number, Str};

    use super::*;

    const LIMIT: usize = 4096;

    fn text(s: &str) -> Value {
        Value::String(Str::new(s))
    }

    fn dict(entries: &[(&str, Value)]) -> Value {
        let mut d = Dict::new();
        for (key, value) in entries {
            d.insert(*key, value.clone());
        }
        Value::Dict(d)
    }

    fn list(items: Vec<Value>) -> Value {
        Value::Array(Array { items, ..Array::default() })
    }

    fn params(entries: &[(&str, Value)]) -> Params {
        Params(entries.iter().map(|(name, value)| Param::new(*name, value.clone())).collect())
    }

    fn kept_font() -> Font {
        let mut font = Font::new("Web");
        let mut warnings = Vec::new();
        keep(&mut font, Some(b"<metadata/>"), Some(&[0, 1, 2]), LIMIT, &mut warnings);
        assert_eq!(warnings, Vec::<String>::new());
        font
    }

    fn built(font: &Font, params: &Params) -> (WebBlocks, Vec<String>) {
        let mut warnings = Vec::new();
        let out = blocks(font, params, LIMIT, &mut warnings);
        (out, warnings)
    }

    fn metadata(out: &WebBlocks) -> &str {
        std::str::from_utf8(out.metadata.as_deref().unwrap()).unwrap()
    }

    #[test]
    fn fields_take_the_place_of_the_kept_metadata_and_webfont_only_drops_both() {
        let font = kept_font();
        let (out, warnings) = built(&font, &Params::default());
        assert_eq!((out.version, out.metadata.as_deref(), out.private.as_deref()), (None, Some(&b"<metadata/>"[..]), Some(&[0, 1, 2][..])));
        assert!(warnings.is_empty());

        let licensee = params(&[("woffMetadataLicensee", dict(&[("name", text("A \"B\"\n<C>\u{1}"))]))]);
        let (out, _) = built(&font, &licensee);
        assert_eq!(
            metadata(&out),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<metadata version=\"1.0\">\n  <licensee name=\"A &quot;B&quot;&#10;&lt;C&gt;\"/>\n</metadata>\n"
        );
        assert_eq!(out.private.as_deref(), Some(&[0, 1, 2][..]));

        let mut only = licensee.clone();
        only.set("Webfont Only", Value::Number(Number::int(1)));
        let (out, _) = built(&font, &only);
        assert_eq!((out.metadata.as_deref(), out.private.as_deref()), (None, Some(&[0, 1, 2][..])));
    }

    #[test]
    fn a_variable_font_has_its_origin_master_s_metadata_under_the_setting_s() {
        use glyphcraft_model::{Axis, Instance, Master};
        let vendor = |name: &str| Param::new("woffMetadataVendor", dict(&[("name", text(name))]));
        let master = |id: &str, weight: f64| {
            let params = Params(vec![vendor(id), Param::new("woffMetadataUniqueID", dict(&[("id", text(id))]))]);
            Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![weight]), params, ..Master::default() }
        };
        let mut font = Font::new("Web");
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        font.masters = Arc::new(vec![master("Light", 300.0), master("Regular", 400.0)]);
        font.instances = Arc::new(vec![Instance {
            name: "VF".into(),
            kind: Some("variable".into()),
            params: Params(vec![vendor("Setting")]),
            ..Instance::default()
        }]);
        Arc::make_mut(&mut font.info).params.set("Variable Font Origin", text("Regular"));

        let (out, warnings) = built(&font, &variable_params(&font, Some(0)));
        assert_eq!(warnings, Vec::<String>::new());
        assert!(metadata(&out).contains("<uniqueid id=\"Regular\"/>") && metadata(&out).contains("<vendor name=\"Setting\"/>"), "{}", metadata(&out));
        let (out, _) = built(&font, &master_params(&font, "Light"));
        assert!(metadata(&out).contains("<vendor name=\"Light\"/>"), "{}", metadata(&out));
    }

    #[test]
    fn every_element_has_its_place() {
        let entry = |t: &str| list(vec![dict(&[("text", text(t))])]);
        let p = params(&[
            ("woffMetadataUniqueID", dict(&[("id", text("org.example.web"))])),
            ("woffMetadataLicense", dict(&[("url", text("https://example.org/l")), ("id", text("L1"))])),
            ("woffMetadataCopyright", dict(&[("text", entry("(c) A & B"))])),
            ("woffMetadataTrademark", dict(&[("text", entry("TM"))])),
            (
                "woffMetadataExtensions",
                list(vec![dict(&[
                    ("id", text("x")),
                    ("names", entry("Extra")),
                    ("items", list(vec![dict(&[("names", entry("Key")), ("values", entry("Value"))])])),
                ])]),
            ),
        ]);
        let (out, warnings) = built(&Font::new("Web"), &p);
        assert!(warnings.is_empty(), "{warnings:?}");
        let xml = metadata(&out);
        for line in [
            "  <uniqueid id=\"org.example.web\"/>\n",
            "  <license url=\"https://example.org/l\" id=\"L1\"/>\n",
            "  <copyright>\n    <text>(c) A &amp; B</text>\n  </copyright>\n",
            "  <trademark>\n    <text>TM</text>\n  </trademark>\n",
            "  <extension id=\"x\">\n    <name>Extra</name>\n    <item>\n      <name>Key</name>\n      <value>Value</value>\n    </item>\n  </extension>\n",
        ] {
            assert!(xml.contains(line), "{line:?} in {xml}");
        }
    }

    #[test]
    fn bad_values_are_left_out_with_warnings() {
        let font = kept_font();
        let p = params(&[
            ("woffMajorVersion", Value::Number(Number::int(70_000))),
            ("woffMinorVersion", text("7")),
            ("woffMetadataVendor", text("not a dictionary")),
            ("woffMetadataLicensee", dict(&[("name", text(""))])),
            ("woffMetadataCredits", dict(&[("credits", list(vec![dict(&[("role", text("no name"))])]))])),
            ("woffMetadataDescription", dict(&[("text", list(vec![dict(&[("language", text("fr"))])]))])),
            ("woffMetadataExtensions", list(vec![dict(&[("items", list(Vec::new()))])])),
        ]);
        let (out, warnings) = built(&font, &p);
        assert_eq!(out.version, Some((0, 7)));
        assert_eq!(out.metadata.as_deref(), Some(&b"<metadata/>"[..]), "no element, so the kept block stays");
        for name in [
            "woffMajorVersion",
            "woffMetadataVendor",
            "woffMetadataLicensee",
            "woffMetadataCredits",
            "woffMetadataDescription",
            "woffMetadataExtensions",
        ] {
            assert!(warnings.iter().any(|w| w.contains(name)), "{name}: {warnings:?}");
        }
    }

    #[test]
    fn blocks_above_the_limit_are_left_out() {
        let mut font = Font::new("Web");
        let mut warnings = Vec::new();
        keep(&mut font, Some(&[b'a'; 9]), Some(&[1; 8]), 8, &mut warnings);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let (out, _) = built(&font, &Params::default());
        assert_eq!((out.metadata, out.private.map(|p| p.len())), (None, Some(8)));

        let long = "a".repeat(LIMIT);
        let (out, warnings) = built(&font, &params(&[("woffMetadataLicensee", dict(&[("name", text(&long))]))]));
        assert_eq!(out.metadata, None);
        assert!(warnings.iter().any(|w| w.contains("larger than")), "{warnings:?}");
    }
}
