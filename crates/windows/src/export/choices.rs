//! What was chosen in the window, as it is kept for each font (`file.keepExportChoices`).

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Shape, SourceFormat};
use glyphcraft_kit::{Value, json};

pub const FORMATS: [&str; 4] = ["otf", "ttf", "woff2", "woff"];
pub const PICTURES: [(&str, &str); 3] = [("SVG", "svg"), ("PDF", "pdf"), ("PNG", "png")];
pub const PNG: usize = 2;
/// What the color tables of the static fonts hold, and the names they are kept under.
pub const COLOR_FORMATS: [(&str, &str); 4] = [("Automatic", "auto"), ("COLR", "colr"), ("SVG", "svg"), ("COLR and SVG", "both")];
pub const METRICS: [(&str, &str); 2] = [("Text File", "metrics"), ("AFM", "afm")];

#[derive(Clone, Debug)]
pub struct Choices {
    /// Whether the static fonts take part, and the variable ones.
    pub fixed: bool,
    pub variable: bool,
    /// The styles and the variable fonts not to be written, by name.
    pub left_out: BTreeSet<String>,
    pub variable_out: BTreeSet<String>,
    /// The glyphs left out of the fonts, each with the [`stamp`] it had then.
    pub without: BTreeMap<String, String>,
    /// OTF, TTF, WOFF2, WOFF of the static fonts.
    pub formats: [bool; 4],
    pub remove_overlap: bool,
    pub autohint: bool,
    /// OTF with the numbers of the font's character list in place of glyph names, where it has one.
    pub cid_keys: bool,
    pub color: bool,
    /// An entry of [`COLOR_FORMATS`], and the palette whose colors the SVG table holds.
    pub color_format: usize,
    pub svg_palette: usize,
    /// Typing an icon's name gives the icon; offered for an icon set.
    pub icon_names: bool,
    /// One more font for each color palette.
    pub each_palette: bool,
    pub web_page: bool,
    pub name_list: bool,
    /// One file for all styles of a format.
    pub collection: bool,
    /// The files of a split font as they were chosen, as the exports take them; empty while the app divides the font.
    pub split: Vec<Value>,
    /// The files of each split font in one.
    pub split_collection: bool,
    /// TTF, WOFF2, WOFF of the variable font.
    pub variable_formats: [bool; 3],
    /// TrueType curves in the variable font, else PostScript.
    pub truetype: bool,
    pub variable_autohint: bool,
    pub variable_color: bool,
    pub variable_each_palette: bool,
    pub variable_web_page: bool,
    pub selected: bool,
    pub picture: usize,
    pub pixels: f64,
    pub metrics: usize,
    pub folder: String,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            fixed: true,
            variable: true,
            left_out: BTreeSet::new(),
            variable_out: BTreeSet::new(),
            without: BTreeMap::new(),
            formats: [true, false, false, false],
            remove_overlap: true,
            autohint: true,
            cid_keys: true,
            color: true,
            color_format: 0,
            svg_palette: 0,
            icon_names: false,
            each_palette: false,
            web_page: false,
            name_list: false,
            collection: false,
            split: Vec::new(),
            split_collection: false,
            variable_formats: [true, false, false],
            truetype: true,
            variable_autohint: false,
            variable_color: true,
            variable_each_palette: false,
            variable_web_page: false,
            selected: false,
            picture: 0,
            pixels: 256.0,
            metrics: 0,
            folder: String::new(),
        }
    }
}

/// What a glyph was like when it was left out: its codes, its drawing and those it is built of, and the settings of the export
/// that decide what a drawing may be. While they stay, the glyph is left out again without being asked about.
pub fn stamp(font: &Font, glyph: &str, choices: &Choices) -> String {
    let mut hasher = DefaultHasher::new();
    (choices.fixed, choices.variable, choices.formats, choices.variable_formats, choices.truetype, choices.remove_overlap).hash(&mut hasher);
    let (mut seen, mut next) = (BTreeSet::new(), vec![glyph.to_owned()]);
    while let Some(name) = next.pop() {
        let Some(glyph) = font.glyph(&name).filter(|_| seen.insert(name.clone())) else { continue };
        glyph.unicodes.hash(&mut hasher);
        serde_json::to_string(&glyph.layers).unwrap_or_default().hash(&mut hasher);
        next.extend(glyph.layers.iter().flat_map(|layer| &layer.shapes).filter_map(|shape| match shape {
            Shape::Component(component) => Some(component.glyph.clone()),
            _ => None,
        }));
    }
    format!("{:016x}", hasher.finish())
}

fn ticked<'n>(names: &[&'n str], on: &[bool]) -> Vec<&'n str> {
    names.iter().zip(on).filter_map(|(name, on)| on.then_some(*name)).collect()
}

fn tick(names: &[&str], on: &mut [bool], kept: &Value) {
    let Some(kept) = kept.as_array() else { return };
    for (name, on) in names.iter().zip(on) {
        *on = kept.iter().any(|one| one == name);
    }
}

fn names(kept: &Value) -> BTreeSet<String> {
    kept.as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect()
}

fn place(all: &[(&str, &str)], kept: &Value) -> usize {
    all.iter().position(|one| kept == one.1).unwrap_or(0)
}

impl Choices {
    /// What a font starts with. One that was opened from a compiled font starts with that font's format, and with nothing
    /// that replaces or removes its hinting.
    pub fn new(font: Option<&Font>) -> Choices {
        let mut out = Choices::default();
        let Some(source) = font.map(|font| &font.source) else { return out };
        if source.truetype_outlines || source.format == SourceFormat::Binary {
            out.formats = [!source.truetype_outlines, source.truetype_outlines, false, false];
            out.truetype = source.truetype_outlines;
            (out.remove_overlap, out.autohint) = (false, false);
        }
        out
    }

    /// The switches by the names they are kept under.
    fn switches(&mut self) -> [(&'static str, &mut bool); 17] {
        [
            ("static", &mut self.fixed),
            ("variable", &mut self.variable),
            ("removeOverlap", &mut self.remove_overlap),
            ("autohint", &mut self.autohint),
            ("cidKeys", &mut self.cid_keys),
            ("color", &mut self.color),
            ("iconNames", &mut self.icon_names),
            ("eachPalette", &mut self.each_palette),
            ("webPage", &mut self.web_page),
            ("nameList", &mut self.name_list),
            ("collection", &mut self.collection),
            ("splitCollection", &mut self.split_collection),
            ("variableAutohint", &mut self.variable_autohint),
            ("variableColor", &mut self.variable_color),
            ("variableEachPalette", &mut self.variable_each_palette),
            ("variableWebPage", &mut self.variable_web_page),
            ("selected", &mut self.selected),
        ]
    }

    /// What `file.exportSettings` kept: the choices of this window, or else those of the last export by another way.
    pub fn read(kept: &Value, font: Option<&Font>) -> Choices {
        let mut out = Choices::new(font);
        let set = |key: &str| kept.get(key).filter(|set| set.is_object());
        if let Some(window) = set("window") {
            for (key, on) in out.switches() {
                *on = window.get(key).and_then(Value::as_bool).unwrap_or(*on);
            }
            let get = |key: &str| window.get(key).unwrap_or(&Value::Null);
            out.color_format = place(&COLOR_FORMATS, get("colorFormat"));
            out.svg_palette = get("svgPalette").as_u64().and_then(|at| usize::try_from(at).ok()).unwrap_or(0);
            out.split = get("split").as_array().cloned().unwrap_or_default();
            out.left_out = names(get("leftOut"));
            out.variable_out = names(get("variableOut"));
            let marks = get("without").as_object().into_iter().flatten();
            out.without = marks.filter_map(|(name, mark)| Some((name.clone(), mark.as_str()?.to_owned()))).collect();
            tick(&FORMATS, &mut out.formats, get("formats"));
            tick(&["ttf", "woff2", "woff"], &mut out.variable_formats, get("variableFormats"));
            out.truetype = get("curves") != "cff2";
            out.picture = place(&PICTURES, get("picture"));
            out.metrics = place(&METRICS, get("metrics"));
            out.pixels = get("pixels").as_f64().filter(|pixels| (1.0..=16384.0).contains(pixels)).unwrap_or(out.pixels);
            out.folder = get("folder").as_str().unwrap_or_default().to_owned();
            return out;
        }
        if let Some(otf) = set("otf") {
            let has = |name: &str| otf.get("containers").and_then(Value::as_array).is_some_and(|all| all.iter().any(|one| one == name));
            let cff = otf.get("outlines").and_then(Value::as_str) != Some("truetype");
            out.formats = [cff && has("plain"), !cff && has("plain"), has("woff2"), has("woff")];
            out.remove_overlap = otf.get("removeOverlap").and_then(Value::as_bool).unwrap_or(out.remove_overlap);
            out.autohint = otf.get("autohint").and_then(Value::as_bool).unwrap_or(out.autohint);
        }
        if let Some(variable) = set("variable") {
            let has = |name: &str| variable.get("containers").and_then(Value::as_array).is_some_and(|all| all.iter().any(|one| one == name));
            out.variable_formats = [has("plain"), has("woff2"), has("woff")];
            out.truetype = variable.get("outlines").and_then(Value::as_str) != Some("cff2");
            out.variable_autohint = variable.get("autohint").and_then(Value::as_bool).unwrap_or(false);
        }
        let folder = |key: &str| set(key)?.get("destination")?.as_str().map(str::to_owned);
        out.folder = folder("otf").or_else(|| folder("variable")).unwrap_or_default();
        out
    }

    /// The glyphs that are left out again: those that are as they were when they were left out.
    pub fn still_without(&self, font: &Font) -> BTreeSet<String> {
        self.without.iter().filter(|(name, mark)| stamp(font, name, self) == **mark).map(|(name, _)| name.clone()).collect()
    }

    /// Keeps them for the font in front. Gives why they could not be kept.
    pub fn keep(mut self, session: &mut Session) -> Option<String> {
        let mut out = json!({
            "colorFormat": COLOR_FORMATS.get(self.color_format).map_or("auto", |one| one.1),
            "svgPalette": self.svg_palette,
            "split": self.split,
            "leftOut": self.left_out,
            "variableOut": self.variable_out,
            "without": self.without,
            "formats": ticked(&FORMATS, &self.formats),
            "variableFormats": ticked(&["ttf", "woff2", "woff"], &self.variable_formats),
            "curves": if self.truetype { "truetype" } else { "cff2" },
            "picture": PICTURES.get(self.picture).map_or("svg", |one| one.1),
            "metrics": METRICS.get(self.metrics).map_or("metrics", |one| one.1),
            "pixels": self.pixels,
            "folder": self.folder,
        });
        if let Some(out) = out.as_object_mut() {
            for (key, on) in self.switches() {
                out.insert(key.to_owned(), json!(*on));
            }
        }
        match session.execute("file.keepExportChoices", &json!({ "choices": out })) {
            Ok(reply) => reply.get("warning").and_then(Value::as_str).map(str::to_owned),
            Err(e) => Some(glyphcraft_kit::plain(&e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_kit::engine::model::{Font, SourceFormat};

    use super::Choices;

    #[test]
    fn an_opened_font_starts_with_its_own_format_and_keeps_its_hinting() {
        for (truetype, formats) in [(true, [false, true, false, false]), (false, [true, false, false, false])] {
            let mut font = Font::new("Test");
            (font.source.format, font.source.truetype_outlines) = (SourceFormat::Binary, truetype);
            let made = Choices::new(Some(&font));
            assert_eq!((made.formats, made.remove_overlap, made.autohint), (formats, false, false));
        }
        let drawn = Choices::new(Some(&Font::new("Test")));
        assert_eq!((drawn.formats, drawn.remove_overlap, drawn.autohint), ([true, false, false, false], true, true));
    }
}
