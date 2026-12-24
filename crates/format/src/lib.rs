//! The native `.glyphcraft` format (L3).
//!
//! A `.glyphcraft` file is UTF-8 JSON:
//! ```json
//! { "format": "glyphcraft", "version": 1, "generator": "GlyphCraft 0.0.1",
//!   "font": { …glyphcraft_model::Font… } }
//! ```
//! It is lossless for everything in the model, the `extra` maps of keys from other formats
//! included. A key this build does not know is kept and written back (the `unknown` module), so a
//! build that adds a key an older one can ignore leaves [`VERSION`] as it is; one that changes what
//! the known keys mean raises it. [`load`] rejects a `version` newer than this build supports
//! ([`load_any_version`] reads what it can of one) and files larger than [`MAX_BYTES`];
//! [`save`] refuses to write a file that large. Keys are written in a stable order with
//! two-space indentation, so files diff well under version control
//! (`docs/spec/30-source-formats.md` › round-trip rules).
//! A file may be gzip-compressed (`roundtrip.nativeGzip`).
//!
//! Planned (see ROADMAP.md, M1): an embedded preview, package (directory) form.
#![forbid(unsafe_code)]

pub mod access;
mod atomic;
mod glyph_parts;
mod gzip;
mod layout;
pub mod output;
pub mod project;
pub mod rollback;
mod unknown;
mod v1;
pub mod written;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::value::RawValue;

pub use atomic::write_atomic;

/// The version this build writes. Older versions are upgraded on load, one step at a time.
pub const VERSION: u32 = 3;
pub const FORMAT: &str = "glyphcraft";
pub const EXTENSION: &str = "glyphcraft";
/// Largest file [`load`] accepts, and most bytes a source of many files holds in all (a guard against
/// hostile input). A designspace takes about 270 MB for each master of a font with 65,535 glyphs.
pub const MAX_BYTES: usize = if cfg!(target_pointer_width = "32") { 512 << 20 } else { 2 << 30 };

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("not a GlyphCraft file: {0}")]
    NotGlyphcraft(String),
    #[error("this file was written by a newer GlyphCraft (format version {found}; this build reads up to {supported})")]
    TooNew { found: u32, supported: u32 },
    #[error("the file is too large ({0} bytes)")]
    TooLarge(usize),
    #[error("the font in the file is not valid: {0}")]
    Invalid(#[from] glyphcraft_model::ModelError),
    #[error("cannot write the file: {0}")]
    Encode(String),
    #[error("{0}")]
    Io(String),
}

/// The top of a file. The font's JSON is left unparsed until the version says which shape it has: the
/// file is tokenised once and the font built once.
type FileIn<'a> = BTreeMap<String, &'a RawValue>;

/// The keys this build writes at the top of a file.
const HEADER: [&str; 4] = ["format", "version", "generator", "font"];

/// The bytes of a `.glyphcraft` file holding `font`; an error when they are more than [`load`] takes
/// ([`MAX_BYTES`] before compression). `font` is assumed valid ([`Font::check`]).
pub fn save(font: &Font) -> Result<Vec<u8>, FormatError> {
    let encode = |e: serde_json::Error| FormatError::Encode(e.to_string());
    let (mut value, glyphs) = match glyph_parts::write(font).map_err(encode)? {
        Some((value, glyphs)) => (value, Some(glyphs)),
        None => (unknown::to_value(font).map_err(encode)?, None),
    };
    let header = unknown::take_header(&mut value);
    let generator = serde_json::Value::String(format!("GlyphCraft {}", env!("CARGO_PKG_VERSION")));
    // The header first, by hand, so a reader sees the format and version at the top.
    let mut out = format!("{{\n  \"format\": \"{FORMAT}\",\n  \"version\": {VERSION},\n  \"generator\": {generator},\n");
    for (key, v) in header.iter().filter(|(k, _)| !HEADER.contains(&k.as_str())) {
        out.push_str(&format!("  {}: ", serde_json::Value::String(key.clone())));
        layout::write(&mut out, v, 1);
        out.push_str(",\n");
    }
    out.push_str("  \"font\": ");
    match glyphs {
        Some(glyphs) => glyph_parts::lay_out(&mut out, &value, glyphs),
        None => layout::write(&mut out, &value, 1),
    }
    out.push_str("\n}\n");
    if out.len() > MAX_BYTES {
        return Err(FormatError::TooLarge(out.len()));
    }
    // A file read compressed is written compressed (`roundtrip.nativeGzip`).
    Ok(if font.source.compressed { gzip::compress(out.as_bytes()) } else { out.into_bytes() })
}

/// Reads a `.glyphcraft` file and checks the font it holds.
pub fn load(bytes: &[u8]) -> Result<Font, FormatError> {
    load_reporting(bytes).map(|(font, _)| font)
}

/// [`load`], with a warning for each kind of key that this build neither knows nor can keep.
pub fn load_reporting(bytes: &[u8]) -> Result<(Font, Vec<String>), FormatError> {
    read(bytes, false).map(|(font, lost, _)| (font, lost))
}

/// [`load_reporting`], which also reads a file of a newer `version` as far as this build
/// understands it, and then gives that version. Such a font must not be written over its file.
/// A newer file this build cannot read is [`FormatError::TooNew`].
pub fn load_any_version(bytes: &[u8]) -> Result<(Font, Vec<String>, Option<u32>), FormatError> {
    read(bytes, true)
}

/// The version of a native file that is newer than [`VERSION`]; `None` for anything else.
pub fn newer_version(bytes: &[u8]) -> Option<u32> {
    let bytes = inflate(bytes).ok()?;
    let (_, version) = header(&bytes).ok()?;
    (version > VERSION).then_some(version)
}

/// `font` without the keys of a newer build it holds (the `unknown` module), and their number.
pub fn without_unknown_keys(font: &Font) -> Result<(Font, usize), FormatError> {
    unknown::without(font).map_err(|e| FormatError::Encode(e.to_string()))
}

/// The bytes of a file, decompressed when it is a gzip stream.
fn inflate(bytes: &[u8]) -> Result<Cow<'_, [u8]>, FormatError> {
    if bytes.len() > MAX_BYTES {
        return Err(FormatError::TooLarge(bytes.len()));
    }
    Ok(if gzip::is_gzip(bytes) { Cow::Owned(gzip::decompress(bytes)?) } else { Cow::Borrowed(bytes) })
}

/// The top of a native file and its version.
fn header(bytes: &[u8]) -> Result<(FileIn<'_>, u32), FormatError> {
    let bad = |e: serde_json::Error| FormatError::NotGlyphcraft(e.to_string());
    let file: FileIn = serde_json::from_slice(bytes).map_err(bad)?;
    let format = file.get("format").map(|v| serde_json::from_str::<String>(v.get())).transpose().map_err(bad)?.unwrap_or_default();
    if format != FORMAT {
        return Err(FormatError::NotGlyphcraft(format!("the `format` key is `{format}`, expected `{FORMAT}`")));
    }
    let version = file.get("version").map(|v| serde_json::from_str::<u32>(v.get())).transpose().map_err(bad)?.unwrap_or_default();
    Ok((file, version))
}

fn read(bytes: &[u8], newer: bool) -> Result<(Font, Vec<String>, Option<u32>), FormatError> {
    let compressed = gzip::is_gzip(bytes);
    let bytes = inflate(bytes)?;
    let (file, version) = header(&bytes)?;
    let too_new = || FormatError::TooNew { found: version, supported: VERSION };
    if version > VERSION && !newer {
        return Err(too_new());
    }
    let (mut font, lost) = read_font(file, version).map_err(|e| if version > VERSION { too_new() } else { e })?;
    font.source.compressed = compressed;
    Ok((font, lost, (version > VERSION).then_some(version)))
}

/// The font of a file of `version`, upgraded and checked.
fn read_font(mut file: FileIn<'_>, version: u32) -> Result<(Font, Vec<String>), FormatError> {
    let bad = |e: serde_json::Error| FormatError::NotGlyphcraft(e.to_string());
    let raw = file.remove("font").ok_or_else(|| FormatError::NotGlyphcraft("the file has no `font`".into()))?.get();
    let (mut font, lost) = match version {
        0 | 1 => (serde_json::from_str::<v1::Font>(raw).map_err(bad)?.upgrade(), Vec::new()),
        _ => unknown::parse(raw).map_err(bad)?,
    };
    for (key, v) in file.iter().filter(|(k, _)| !HEADER.contains(&k.as_str())) {
        let value = serde_json::from_str(v.get()).map_err(bad)?;
        unknown::keep_header(Arc::make_mut(&mut font.extra), key, value).map_err(bad)?;
    }
    if version <= 2 && font.source.glyphs_version != Some(4) {
        upgrade_stroke_positions(&mut font);
    }
    font.check()?;
    Ok((font, lost))
}

/// Version 3 stores every stroke position from −1 (inside) to 1 (outside). Earlier versions stored
/// it as the font's `.glyphs` format version counts it, which for anything but version 4 is 0
/// outside, 0.5 centred, 1 inside. An expression that is not a plain number is kept.
fn upgrade_stroke_positions(font: &mut Font) {
    use glyphcraft_model::{Dimension, Shape};
    let convert = |d: &mut Option<Dimension>| match d {
        Some(Dimension::Number(p)) => *p = 1.0 - 2.0 * *p,
        Some(Dimension::Expression(e)) => {
            if let Some(p) = e.trim().parse::<f64>().ok().filter(|p| p.is_finite()) {
                *e = format!("{}", 1.0 - 2.0 * p);
            }
        }
        None => {}
    };
    let has = |s: &Shape| match s {
        Shape::Path(p) => p.info.attrs.stroke_pos.is_some(),
        Shape::Component(c) => c.info.attrs.stroke_pos.is_some(),
        _ => false,
    };
    let fix = |shapes: &mut Vec<Shape>| {
        for s in shapes.iter_mut().filter(|s| has(s)) {
            match s {
                Shape::Path(p) => convert(&mut p.info.attrs.stroke_pos),
                Shape::Component(c) => convert(&mut c.info.attrs.stroke_pos),
                _ => {}
            }
        }
    };
    let glyphs = font.glyphs.as_arcs().iter().map(|g| {
        let touched = g.layers.iter().any(|l| l.shapes.iter().chain(l.info.background.iter().flat_map(|b| b.shapes.iter())).any(has));
        if !touched {
            return g.clone();
        }
        let mut g = (**g).clone();
        for l in &mut g.layers {
            fix(&mut l.shapes);
            if l.info.background.as_ref().is_some_and(|b| b.shapes.iter().any(has))
                && let Some(b) = l.info.background.as_mut()
            {
                fix(&mut b.shapes);
            }
        }
        std::sync::Arc::new(g)
    });
    font.glyphs = glyphcraft_model::GlyphTable::from_glyphs(glyphs.collect());
}

/// Whether `bytes` are a gzip-compressed file (a compressed native file starts this way).
pub fn is_compressed(bytes: &[u8]) -> bool {
    gzip::is_gzip(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_round_trips_exactly() {
        let font = Font::new("Round Trip");
        let bytes = save(&font).unwrap();
        assert_eq!(load(&bytes).unwrap(), font);
        // Saving what was loaded gives the same bytes: the format is stable.
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
    }

    #[test]
    fn glyphs_written_in_parts_are_the_file_the_whole_tree_makes() {
        use glyphcraft_model::{Glyph, GlyphTable};
        for count in [0, 1, 300] {
            let mut font = Font::new("Parts");
            let layer = font.glyphs.first().and_then(|g| g.layers.first()).cloned();
            font.glyphs = GlyphTable::default();
            for i in 0..count {
                let mut g = Glyph::new(format!("g{i}\"é"));
                g.layers.extend(layer.clone());
                font.glyphs.push(g);
            }
            let (value, glyphs) = glyph_parts::write(&font).unwrap().unwrap();
            let (mut parts, mut whole) = (String::new(), String::new());
            glyph_parts::lay_out(&mut parts, &value, glyphs);
            layout::write(&mut whole, &unknown::to_value(&font).unwrap(), 1);
            assert_eq!(parts, whole);
            assert_eq!(glyph_parts::read(&parts), Some(font));
        }
        assert_eq!(glyph_parts::read("{\"glyphs\": [], \"glyphs\": []}"), None);
    }

    #[test]
    fn a_version_2_file_has_its_stroke_positions_converted() {
        use glyphcraft_model::{Dimension, Glyph, Layer, Node, NodeKind, Path, Shape};
        let mut font = Font::new("Strokes");
        let master = font.masters.first().map(|m| m.id.clone()).unwrap();
        let mut path = Path::new(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line)]);
        path.info.attrs.stroke_pos = Some(Dimension::Number(0.0));
        let mut layer = Layer::new(master, 500.0);
        layer.shapes.push(Shape::Path(path));
        let mut glyph = Glyph::new("stroked");
        glyph.layers.push(layer);
        font.glyphs.push(glyph);
        let pos = |f: &Font| match f.glyphs.get("stroked").and_then(|g| g.layers.first()).and_then(|l| l.shapes.first()) {
            Some(Shape::Path(p)) => p.info.attrs.stroke_pos.clone(),
            _ => None,
        };
        let text = String::from_utf8(save(&font).unwrap()).unwrap();
        assert_eq!(pos(&load(text.as_bytes()).unwrap()), Some(Dimension::Number(0.0)), "version 3 keeps the value");
        let old = text.replacen("\"version\": 3", "\"version\": 2", 1);
        // Version 2 stored 0 for outside in a font not from a version 4 file.
        assert_eq!(pos(&load(old.as_bytes()).unwrap()), Some(Dimension::Number(1.0)));
        font.source.glyphs_version = Some(4);
        let v4 = String::from_utf8(save(&font).unwrap()).unwrap().replacen("\"version\": 3", "\"version\": 2", 1);
        assert_eq!(pos(&load(v4.as_bytes()).unwrap()), Some(Dimension::Number(0.0)));
    }

    #[test]
    fn the_glyphs_v2_kerning_flag_is_kept_and_stored_only_when_set() {
        let plain = save(&Font::new("Kerning")).unwrap();
        assert!(!String::from_utf8_lossy(&plain).contains("glyphsV2Kerning"));
        let mut font = Font::new("Kerning");
        font.source.glyphs_v2_kerning = true;
        assert!(load(&save(&font).unwrap()).unwrap().source.glyphs_v2_kerning);
    }

    #[test]
    fn stems_guides_zones_and_instance_fields_round_trip() {
        use glyphcraft_model::{AlignmentZone, Guide, Instance, NameParts, NumberDef, StemDef, StyleClass};
        use std::sync::Arc;
        let mut font = Font::new("Typed");
        font.stems = Arc::new(vec![
            StemDef { name: "stem".into(), ..Default::default() },
            StemDef { horizontal: true, filter: Some("x".into()), ..Default::default() },
        ]);
        font.numbers = Arc::new(vec![NumberDef { name: "gap".into(), ..Default::default() }]);
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.stem_values = vec![80.0, 60.5];
        m.number_values = vec![-0.0];
        m.zones = vec![AlignmentZone { pos: 400.0, size: -8.0 }];
        m.guides = vec![Guide { x: 1.0, y: 2.5, angle: 90.0, angle_locked: true, orientation: Some("right".into()), ..Default::default() }];
        m.name_parts = NameParts { weight: Some("Bold".into()), ..Default::default() };
        let bold = Instance {
            name: "Bold".into(),
            visible: false,
            weight_class: Some(StyleClass::Name("Bold".into())),
            width_class: Some(StyleClass::Number(5.0)),
            is_bold: true,
            link_style: Some("Regular".into()),
            interpolation: vec![("m01".into(), 0.25)],
            manual_interpolation: true,
            id: Some("i1".into()),
            kind: Some("variable".into()),
            ..Default::default()
        };
        font.instances = Arc::new(vec![bold, Instance::default()]);
        let bytes = save(&font).unwrap();
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
    }

    #[test]
    fn designspace_axis_fields_round_trip() {
        use glyphcraft_model::{Axis, AxisLabel, AxisRange, LangName};
        use std::sync::Arc;
        let mut font = Font::new("Axes");
        let de = |n: &str| LangName { language: "de".into(), name: n.into() };
        font.axes = Arc::new(vec![
            Axis {
                name: "Weight".into(),
                tag: "wght".into(),
                range: Some(AxisRange { minimum: 100.0, default: 400.0, maximum: 900.5 }),
                label_names: vec![de("Gewicht")],
                labels: vec![AxisLabel {
                    name: "Bold".into(),
                    user_value: 700.0,
                    user_minimum: Some(650.0),
                    linked_user_value: Some(400.0),
                    elidable: true,
                    older_sibling: true,
                    names: vec![de("Fett")],
                    ..Default::default()
                }],
                ordering: Some(2),
                ..Default::default()
            },
            Axis { name: "Italic".into(), tag: "ital".into(), hidden: true, values: vec![0.0, 1.0], ..Default::default() },
        ]);
        Arc::make_mut(&mut font.masters)[0].location = vec![400.0, 0.0];
        let bytes = save(&font).unwrap();
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
    }

    #[test]
    fn glyph_metadata_round_trips() {
        use glyphcraft_model::plist::{Dict, Value};
        use glyphcraft_model::{ColorLabel, PartProperty, UserData};
        let mut font = Font::new("Meta");
        {
            let mut a = font.glyph_mut("A").unwrap();
            let i = &mut *a.info;
            i.production = Some("uni0041".into());
            i.category = Some("Letter".into());
            i.case = Some("upper".into());
            i.opentype_category = Some("base".into());
            i.metrics_keys.left = Some("=H".into());
            i.metrics_keys.vert_origin = Some("n".into());
            i.color = Some(ColorLabel::Rgba([1.0, 128.0 / 255.0, 0.0, 1.0]));
            i.tags = vec!["new".into()];
            i.note = "two\nlines".into();
            i.locked = true;
            i.last_change = Some("2026-10-08 12:00:00 +0000".into());
            i.sort_name = Some("XA".into());
            i.parts = vec![PartProperty {
                name: "Width".into(),
                bottom_value: 0.0,
                top_value: 100.0,
                bottom_name: Some("Low".into()),
                top_name: None,
                extra: Default::default(),
            }];
            let mut d = Dict::new();
            d.insert("flag", Value::Bool(true));
            i.user_data = UserData(d);
        }
        font.glyph_mut("B").unwrap().info.color = Some(ColorLabel::Index(3));
        let bytes = save(&font).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.matches("\"info\"").count(), 2, "only glyphs with metadata have it");
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
        // Out-of-range values are refused on load.
        let bad = text.replace("\"index\": 3", "\"rgba\": [2, 0, 0, 1]");
        assert!(matches!(load(bad.as_bytes()), Err(FormatError::Invalid(_))), "{bad}");
    }

    #[test]
    fn kerning_context_feature_labels_and_groups_round_trip() {
        use glyphcraft_model::{Group, KernContext, Localized, Snippet};
        use std::sync::Arc;
        let mut font = Font::new("Features");
        Arc::make_mut(&mut font.kerning).context.push(KernContext { context: "A V | T".into(), values: vec![("m01".into(), -12.5)] });
        Arc::make_mut(&mut font.features).features.push(Snippet {
            name: "ss01".into(),
            code: "sub a by a.alt;".into(),
            automatic: true,
            labels: vec![Localized { language: "DEU".into(), value: "Alternativ".into(), extra: Default::default() }],
            ..Default::default()
        });
        Arc::make_mut(&mut font.groups).push(Group { name: "round".into(), members: vec!["O".into(), "Q".into()] });
        let bytes = save(&font).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("\"context\"") && text.contains("\"labels\"") && text.contains("\"groups\""), "{text}");
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
        // Empty fields are left out.
        let plain = String::from_utf8(save(&Font::new("Plain")).unwrap()).unwrap();
        assert!(!plain.contains("\"groups\"") && !plain.contains("\"labels\"") && !plain.contains("\"context\""));
    }

    #[test]
    fn layer_data_round_trips() {
        use glyphcraft_model::plist::{Dict, Value};
        use glyphcraft_model::{
            Anchor, Annotation, AxisRule, Background, ColorLabel, Extra, Family, Guide, Hint, Image, Layer, PaletteEntry, Path, Shape, SmartPole,
            Transform, UserData,
        };
        let mut font = Font::new("Layers");
        {
            let mut a = font.glyph_mut("A").unwrap();
            let master = a.layers[0].master.clone();
            let mut backup = Layer::new(master, 500.0);
            backup.id = "L2".into();
            let i = &mut *backup.info;
            i.name = Some("{550}".into());
            i.attrs.coordinates = vec![Some(550.0), None];
            i.attrs.axis_rules = vec![AxisRule { min: Some(100.0), max: None }];
            i.attrs.color_palette = Some(PaletteEntry::Foreground);
            i.attrs.smart_poles = vec![SmartPole { property: "Width".into(), top: true }];
            i.vert_width = Some(1000.0);
            i.vert_origin = Some(-20.0);
            i.metrics_keys.right = Some("=|".into());
            i.color = Some(ColorLabel::Index(2));
            i.visible = true;
            i.guides = vec![Guide { x: 10.0, angle: 90.0, ..Default::default() }];
            let mut hint = Dict::new();
            hint.insert("type", Value::String("Stem".into()));
            i.hints = vec![Hint { family: Family::Glyphs, value: Value::Dict(hint) }];
            i.annotations =
                vec![Annotation { kind: "Text".into(), x: 1.0, y: 2.0, angle: 0.0, text: Some("hi".into()), width: 30.0, extra: Extra::new() }];
            i.image = Some(Image {
                path: Some("a.png".into()),
                transform: Transform::Matrix([1.0, 0.0, 0.0, 1.0, 5.0, 6.0]),
                crop: Some([0.0, 0.0, 10.0, 10.0]),
                alpha: Some(40.0),
                locked: true,
                extra: Extra::new(),
            });
            i.background = Some(Background {
                shapes: vec![Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0))],
                anchors: vec![Anchor::new("top", 5.0, 10.0)],
                ..Default::default()
            });
            let mut d = Dict::new();
            d.insert("k", Value::Bool(true));
            i.user_data = UserData(d);
            a.layers.push(backup);
        }
        let bytes = save(&font).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.matches("\"info\"").count(), 1, "only layers with data have it");
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
        // Out-of-range values are refused on load.
        let bad = text.replace("\"vert_width\": 1000", "\"vert_width\": 1e300");
        assert!(matches!(load(bad.as_bytes()), Err(FormatError::Invalid(_))), "{bad}");
    }

    #[test]
    fn text_values_and_mixed_user_data_come_back_as_saved() {
        use glyphcraft_model::UserData;
        use glyphcraft_model::plist::{Value, openstep};
        let mut font = Font::new("Values");
        let info = std::sync::Arc::make_mut(&mut font.info);
        info.params.set("license", Value::String("one\r\ntwo".into()));
        // User data as a `.glyphs` file spells it, with a switch a command added.
        let Value::Dict(mut d) = openstep::parse_value("{\n\"a.b\" = 1.50;\n}").unwrap() else { panic!() };
        d.insert("on", Value::Bool(true));
        info.user_data = UserData(d);
        let bytes = save(&font).unwrap();
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
    }

    #[test]
    fn a_file_with_many_masters_and_layers_loads_without_multiplying_them() {
        use glyphcraft_model::Layer;
        let mut font = Font::new("Many");
        let masters = std::sync::Arc::make_mut(&mut font.masters);
        let first = masters.first().cloned().unwrap();
        masters.extend((0..60_000).map(|i| glyphcraft_model::Master { id: format!("master-{i:06}"), ..first.clone() }));
        font.glyph_mut("A").unwrap().layers.extend((0..60_000).map(|i| Layer { id: format!("l{i}"), ..Layer::new("master-059999", 1.0) }));
        let bytes = save(&font).unwrap();
        let start = std::time::Instant::now();
        assert_eq!(load(&bytes).unwrap().masters.len(), 60_001);
        assert!(start.elapsed().as_secs() < 20, "the checks must not be a product of masters and layers");
    }

    #[test]
    fn newer_and_foreign_files_are_rejected_with_a_reason() {
        assert!(matches!(load(br#"{"format":"glyphcraft","version":99,"font":{}}"#), Err(FormatError::TooNew { found: 99, .. })));
        assert!(matches!(load(br#"{"format":"other","version":1}"#), Err(FormatError::NotGlyphcraft(_))));
        assert!(matches!(load(b"\x00\x01\x00\x00"), Err(FormatError::NotGlyphcraft(_))));
        assert!(matches!(load(b"[1,2,3]"), Err(FormatError::NotGlyphcraft(_))));
        assert!(matches!(load(br#"{"format":"glyphcraft","version":1}"#), Err(FormatError::NotGlyphcraft(_))));
    }

    #[test]
    fn a_newer_version_is_read_only_on_request_and_only_when_it_parses() {
        let mut font = Font::new("Newer");
        font.units_per_em = 2048;
        let text = String::from_utf8(save(&font).unwrap()).unwrap();
        let newer = text.replacen("\"version\": 3", "\"version\": 99", 1).replacen(
            "\"font\": {",
            "\"later\": 7,\n  \"font\": {\n    \"fromTheFuture\": [1],",
            1,
        );
        assert!(matches!(load(newer.as_bytes()), Err(FormatError::TooNew { found: 99, supported: VERSION })));
        assert_eq!(newer_version(newer.as_bytes()), Some(99));
        assert_eq!(newer_version(&gzip::compress(newer.as_bytes())), Some(99));
        assert_eq!(newer_version(text.as_bytes()), None);
        let (read, lost, version) = load_any_version(newer.as_bytes()).unwrap();
        assert_eq!((read.units_per_em, lost, version), (2048, Vec::new(), Some(99)));
        let (bare, dropped) = without_unknown_keys(&read).unwrap();
        assert_eq!(dropped, 2);
        assert_eq!(bare, font);
        // A known key of another shape keeps the refusal.
        let changed = newer.replacen("\"units_per_em\": 2048", "\"units_per_em\": {\"x\": 2048}", 1);
        assert_ne!(changed, newer);
        assert!(matches!(load_any_version(changed.as_bytes()), Err(FormatError::TooNew { found: 99, .. })));
    }

    #[test]
    fn a_version_1_file_is_upgraded() {
        // Written by the M0 build: fixed master metrics, layers without ids, matrix transforms,
        // unknown keys beside known ones.
        let v1 = br#"{"format":"glyphcraft","version":1,"generator":"GlyphCraft 0.0.1","font":{
            "family_name":"Old","units_per_em":1000,"version_major":1,"version_minor":0,"fromTheFuture":{"k":[1,true,null,2.5]},
            "masters":[{"id":"m01","name":"Regular","ascender":800,"cap_height":700,"x_height":500,"descender":-200}],
            "glyphs":[{"name":"A","unicodes":[65],"layers":[{"master":"m01","width":600,
                "shapes":[{"path":{"closed":true,"nodes":[{"x":0,"y":0,"type":"line","name":"start"},{"x":100,"y":0,"type":"line"},{"x":50,"y":100,"type":"line"}]}}]}]},
              {"name":"B","layers":[{"master":"m01","width":600,"shapes":[{"component":{"glyph":"A","transform":[1,0,0,1,10,0]}}],"anchors":[{"name":"top","x":1,"y":2}]}]}]}}"#;
        let font = load(v1).unwrap();
        let m = font.default_master().unwrap();
        assert_eq!(font.metric_pos(m, glyphcraft_model::metric::X_HEIGHT, 0.0), 500.0);
        let a = font.glyph("A").unwrap();
        assert_eq!(a.layers[0].id, "m01");
        assert!(a.layer("m01").is_some());
        let glyphcraft_model::Shape::Path(p) = &a.layers[0].shapes[0] else { panic!() };
        assert_eq!(p.nodes[0].info.extra.get(glyphcraft_model::Family::Native, "name").and_then(|v| v.as_str()), Some("start"));
        let b = font.glyph("B").unwrap();
        let glyphcraft_model::Shape::Component(c) = &b.layers[0].shapes[0] else { panic!() };
        assert_eq!(c.transform, glyphcraft_model::Transform::Matrix([1.0, 0.0, 0.0, 1.0, 10.0, 0.0]));
        assert!(font.extra.get(glyphcraft_model::Family::Native, "fromTheFuture").is_some());
        // Saved again, it is a current file that loads to the same font.
        let again = save(&font).unwrap();
        assert!(String::from_utf8_lossy(&again).contains(&format!("\"version\": {VERSION}")));
        assert_eq!(load(&again).unwrap(), font);
    }

    #[test]
    fn an_invalid_font_is_rejected_on_load() {
        let mut font = Font::new("Bad");
        font.units_per_em = 1;
        let bytes = save(&font).unwrap();
        assert!(matches!(load(&bytes), Err(FormatError::Invalid(_))));
    }

    #[test]
    fn garbage_never_panics() {
        let good = save(&Font::new("Fuzz")).unwrap();
        // Truncations and single-byte corruptions of a valid file.
        for cut in (0..good.len()).step_by(97) {
            let _ = load(good.get(..cut).unwrap_or_default());
        }
        for i in (0..good.len()).step_by(53) {
            let mut bad = good.clone();
            if let Some(b) = bad.get_mut(i) {
                *b = b.wrapping_add(13);
            }
            let _ = load(&bad);
        }
    }

    #[test]
    fn node_interpolation_curves_round_trip_and_bad_ones_are_refused() {
        use glyphcraft_model::{Glyph, HoiAxis, HoiCenter, HoiCurve, HoiDirection, HoiTiming, Layer, Node, NodeInfo, NodeKind, Path, Rare, Shape};
        let mut font = Font::new("Curves");
        let master = font.masters.first().map(|m| m.id.clone()).unwrap();
        let curves = [
            HoiCurve::Point { x: 520.0, y: 40.5 },
            HoiCurve::Rotation { center: Some(HoiCenter::At { x: 300.0, y: 350.0 }), direction: Some(HoiDirection::Clockwise) },
            HoiCurve::Timing(HoiTiming { lower_amplitude: Some(10.0), upper_time: Some(0.25), ..Default::default() }),
        ];
        let nodes = [(500.0, 0.0), (300.0, 700.0), (100.0, 0.0)].into_iter().zip(curves).map(|((x, y), curve)| {
            let mut n = Node::new(x, y, NodeKind::Line);
            let hoi = glyphcraft_model::Hoi(vec![
                HoiAxis { axis: "wght".into(), curve },
                HoiAxis { axis: "wdth".into(), curve: HoiCurve::Rotation { center: Some(HoiCenter::Auto), direction: None } },
            ]);
            n.info = Rare::new(NodeInfo { hoi, ..Default::default() });
            n
        });
        let mut layer = Layer::new(master, 600.0);
        layer.shapes.push(Shape::Path(Path::new(true, nodes.collect())));
        let mut glyph = Glyph::new("curved");
        glyph.layers.push(layer);
        font.glyphs.push(glyph);
        let bytes = save(&font).unwrap();
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);
        assert!(String::from_utf8(bytes).unwrap().contains("\"hoi\""));
        // A value beyond the coordinate range is refused on load, not kept.
        {
            let mut g = font.glyphs.get_mut("curved").unwrap();
            let Some(Shape::Path(p)) = g.layers.first_mut().and_then(|l| l.shapes.first_mut()) else { panic!() };
            let mut info = (*p.nodes[0].info).clone();
            info.hoi.0[0].curve = HoiCurve::Point { x: 1e300, y: 0.0 };
            p.nodes[0].info = Rare::new(info);
        }
        assert!(load(&save(&font).unwrap()).is_err());
    }

    #[test]
    fn a_bitmap_strike_round_trips_and_a_damaged_one_is_rejected() {
        use glyphcraft_model::{BitmapStrike, StrikeGlyph, StrikeProperty, StrikeValue};
        let mut font = Font::new("Strikes");
        let mut strike = BitmapStrike::new(12, 1);
        strike.name = "-Test-Strikes-Medium-R-Normal--12-120-75-75-C-80-ISO10646-1".into();
        strike.point_size = 12.0;
        strike.resolution = [75, 75];
        strike.ascent = 10;
        strike.descent = 2;
        strike.properties.push(StrikeProperty { name: "CHARSET_REGISTRY".into(), value: StrikeValue::Text("ISO10646".into()) });
        strike.properties.push(StrikeProperty { name: "WEIGHT".into(), value: StrikeValue::Integer(10) });
        // 9 pixels wide: two bytes a row, the second holding one pixel.
        let data = vec![0xFF, 0x80, 0x81, 0x00, 0x00, 0x80];
        strike.glyphs.push(StrikeGlyph {
            glyph: "A".into(),
            code: Some(65),
            advance: 10,
            scalable_width: Some(833),
            width: 9,
            height: 3,
            left: 0,
            bottom: -1,
            data,
            references: Vec::new(),
        });
        std::sync::Arc::make_mut(&mut font.bitmap_strikes).push(strike);
        let bytes = save(&font).unwrap();
        assert_eq!(load(&bytes).unwrap(), font);
        assert_eq!(save(&load(&bytes).unwrap()).unwrap(), bytes);

        // Five bytes for a bitmap whose size needs six.
        let text = String::from_utf8(bytes).unwrap();
        let damaged = text.replacen("\"/4CBAACA\"", "\"/4CBAAA=\"", 1);
        assert_ne!(damaged, text, "the test edits the stored pixels");
        assert!(matches!(load(damaged.as_bytes()), Err(FormatError::Invalid(glyphcraft_model::ModelError::BadStrike { .. }))));
    }
}
