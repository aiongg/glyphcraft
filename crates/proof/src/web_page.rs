//! A page beside exported font files where anybody can try the font in a browser ([`WebPage`]): own text, the styles, steps,
//! sliders and fields for the axes, the size, the features, the characters, and the CSS for a page of one's own.
//!
//! The controls are form fields that CSS reads (`:has()`, `:checked`): a choice sets custom properties on `body`, and
//! everything set in the font (class `f`) takes its face, its place on the axes and its features from them. A font with
//! axes also has a short script in the page ([`AXIS_SCRIPT`]) for the sliders and fields, which CSS cannot read; without
//! it those stay hidden and the steps work. The page loads no script from elsewhere.
//! A font whose characters are mostly of private use, an icon font, also gets the list of their names and codes,
//! and the CSS a class for each.
//!
//! Names come from the fonts and are not trusted. No name stands in the style sheet: each file is a face `f0`, `f1` … there,
//! so that two styles of one weight stay apart too, and a link holds nothing but unreserved characters and percent signs.
//! In the body every name is escaped and stands in a `<bdi>` where the element allows one.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData, is_blank};
use skrifa::attribute::Style;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::layout::{FeatureList, FeatureParams};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::ProofError;
use crate::font::{Container, Face, font_ref, load};
use crate::html::{axis_stops, css_safe_tag, nearest};
use crate::text::{escape, num, push};

/// Most characters of a name that the page shows.
const MAX_NAME: usize = 200;
/// Most axes of a font with a row of steps; the others stay where the font begins.
const MAX_AXES: usize = 16;
/// Most named instances read of a font.
const MAX_INSTANCES: usize = 1_000;
/// Most features the page switches, and most feature records read of a table.
const MAX_FEATURES: usize = 256;
const MAX_RECORDS: usize = 4_096;
/// Up to so many styles are buttons; more are a list.
const BUTTONS: usize = 9;
/// Most rows of the section Styles.
const MAX_ROWS: usize = 200;
/// Most characters the page shows of a font.
const MAX_CHARACTERS: usize = 1_000;
/// Between so few and so many places of its instances an axis has those as steps, else even ones.
const PLACES: std::ops::RangeInclusive<usize> = 2..=20;
const EVEN_STEPS: usize = 5;
/// The sizes of the section Sizes, those of the buttons, and the one chosen at first, in CSS pixels.
const SIZES: [u32; 7] = [12, 14, 16, 18, 24, 32, 48];
const SIZE_BUTTONS: [u32; 6] = [16, 24, 48, 72, 120, 200];
const SIZE: u32 = 72;
/// About the most characters of a row when the caller gives no line.
const LINE: usize = 60;
/// Languages written from right to left.
const RIGHT_TO_LEFT: [&str; 10] = ["ar", "he", "fa", "ur", "yi", "ps", "sd", "ug", "dv", "ckb"];

/// The words of the page. The default is English.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebWords {
    pub styles: String,
    /// The name of a variable font among the styles.
    pub variable: String,
    pub size: String,
    pub features: String,
    pub dark: String,
    /// What a screen reader calls the text field.
    pub text: String,
    pub reset: String,
    pub sizes: String,
    pub characters: String,
}

impl Default for WebWords {
    fn default() -> Self {
        let [styles, variable, size, features, dark, text, reset, sizes, characters] =
            ["Styles", "Variable", "Size", "Features", "Dark", "Your text", "Reset", "Sizes", "Characters"].map(String::from);
        WebWords { styles, variable, size, features, dark, text, reset, sizes, characters }
    }
}

/// A feature the page switches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebFeature {
    pub tag: String,
    pub name: String,
    /// On until somebody switches it off.
    pub on: bool,
}

/// What a page shows beside the fonts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebPageOptions {
    /// The language of [`WebPageOptions::words`], a BCP 47 tag; one that is none counts as English.
    pub language: String,
    pub words: WebWords,
    /// The text in the field at first.
    pub sample: String,
    /// The text of the rows; when empty, the beginning of the sample.
    pub line: String,
    pub features: Vec<WebFeature>,
}

/// The form of a font file, the one a page takes first at the front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Form {
    Woff2,
    Woff,
    TrueType,
    OpenType,
}

impl Form {
    fn css(self) -> &'static str {
        match self {
            Form::Woff2 => "woff2",
            Form::Woff => "woff",
            Form::TrueType => "truetype",
            Form::OpenType => "opentype",
        }
    }

    /// The part of the media type after `font/`.
    fn media_type(self) -> &'static str {
        match self {
            Form::Woff2 => "woff2",
            Form::Woff => "woff",
            Form::TrueType => "ttf",
            Form::OpenType => "otf",
        }
    }
}

/// An axis with a row of steps.
#[derive(Clone, Debug, PartialEq)]
struct Axis {
    /// Four letters and digits, or spaces after them.
    tag: String,
    name: String,
    default: f64,
    /// The ends of the axis in the font.
    min: f64,
    max: f64,
    steps: Vec<f64>,
}

/// A named instance of a variable font.
#[derive(Clone, Debug, PartialEq)]
struct Named {
    name: String,
    /// Its places on the axes with steps.
    places: Vec<f64>,
    weight: Option<f64>,
    /// Its value of `font-variation-settings`, which has the axes without steps too, such as hidden ones.
    settings: String,
}

/// What a page says of one font file. It keeps the file's bytes only when the page is to hold them ([`WebFont::held`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WebFont {
    /// The link from the page, ready for CSS.
    href: String,
    /// The file as a `data:` address, for a page that holds it.
    data: Option<String>,
    file: String,
    form: Form,
    family: String,
    style: String,
    postscript: String,
    weight: f64,
    /// In percent of the normal width.
    width: f64,
    italic: bool,
    /// The font has variation axes, whether a page shows them or not.
    variable: bool,
    axes: Vec<Axis>,
    /// The ranges of `wght`, `wdth` and `slnt`.
    ranges: [Option<(f64, f64)>; 3],
    instances: Vec<Named>,
    /// The features with the names the font gives them.
    features: BTreeMap<String, Option<String>>,
    /// The characters it maps, in order.
    characters: Vec<char>,
    /// Those of private use with their glyphs' names: icons, which have a code
    /// but no meaning of their own. Empty where they are less than half of the characters, as in a font for text.
    icons: Vec<(char, String)>,
}

impl WebFont {
    /// The font for a page that holds the file, which `base64` is.
    pub fn held(self, base64: &str) -> WebFont {
        WebFont { data: Some(format!("data:font/{};base64,{base64}", self.form.media_type())), ..self }
    }

    /// Reads the font file `bytes`, which the page reaches by the folders and the file name in `link`.
    pub fn read(bytes: &[u8], link: &[String]) -> Result<WebFont, ProofError> {
        let loaded = load(bytes, 0)?;
        let form = match loaded.container {
            Container::Woff2 => Form::Woff2,
            _ if bytes.starts_with(b"wOFF") => Form::Woff,
            Container::TrueType => Form::TrueType,
            Container::Cff => Form::OpenType,
        };
        let font = font_ref(&loaded.sfnt)?;
        let here = skrifa::instance::Location::default();
        let face = Face::new(font.clone(), &here)?;
        let attributes = font.attributes();
        let all: Vec<_> = font.axes().iter().take(glyphcraft_model::MAX_AXIS_VALUES).collect();
        let range = |tag: &str| {
            let axis = all.iter().find(|axis| axis.tag() == tag)?;
            let (min, max) = (f64::from(axis.min_value()), f64::from(axis.max_value()));
            (min.is_finite() && max.is_finite() && min < max).then_some((min, max))
        };
        let shown: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, axis)| {
                let [min, default, max] = [axis.min_value(), axis.default_value(), axis.max_value()];
                css_safe_tag(&axis.tag().to_string()) && !axis.is_hidden() && min < max && (min..=max).contains(&default) && (max - min).is_finite()
            })
            .map(|(index, _)| index)
            .take(MAX_AXES)
            .collect();
        let instances: Vec<Named> = font
            .named_instances()
            .iter()
            .take(MAX_INSTANCES)
            .filter_map(|instance| {
                let at: Vec<f64> = instance.user_coords().map(f64::from).collect();
                let place = |index: usize| {
                    let (axis, at) = (all.get(index)?, at.get(index).copied().filter(|at| at.is_finite())?);
                    let (min, max) = (f64::from(axis.min_value()), f64::from(axis.max_value()));
                    (min <= max).then(|| at.clamp(min, max))
                };
                let places = shown.iter().map(|index| place(*index)).collect::<Option<Vec<f64>>>()?;
                let whole: Vec<(String, f64)> =
                    all.iter().enumerate().filter_map(|(index, axis)| Some((axis.tag().to_string(), place(index)?))).collect();
                Some(Named {
                    name: name_of(&font, instance.subfamily_name_id()).unwrap_or_default(),
                    places,
                    weight: whole.iter().find(|(tag, _)| tag == "wght").map(|(_, at)| *at),
                    settings: variation(whole.iter().filter(|(tag, _)| css_safe_tag(tag)).map(|(tag, at)| (tag.as_str(), num(*at)))),
                })
            })
            .collect();
        let axes = shown
            .iter()
            .enumerate()
            .filter_map(|(nth, index)| {
                let axis = all.get(*index)?;
                let tag = axis.tag().to_string();
                let [min, default, max] = [axis.min_value(), axis.default_value(), axis.max_value()].map(f64::from);
                Some(Axis {
                    name: name_of(&font, axis.name_id()).unwrap_or_else(|| tag.trim_end().to_string()),
                    tag: format!("{tag:<4}"),
                    default,
                    min,
                    max,
                    steps: steps(min, default, max, instances.iter().filter_map(|one| one.places.get(nth)).copied()),
                })
            })
            .collect();
        let characters: Vec<char> = face.mappings.iter().filter(|(_, gid)| *gid != 0).filter_map(|(code, _)| char::from_u32(*code)).collect();
        let icons: Vec<(char, String)> = face
            .mappings
            .iter()
            .filter(|(code, gid)| *gid != 0 && is_private(*code))
            .filter_map(|(code, gid)| Some((char::from_u32(*code)?, short(face.names.get(*gid as usize)?))))
            .collect();
        Ok(WebFont {
            href: link.iter().map(|part| encoded(part)).collect::<Vec<_>>().join("/"),
            data: None,
            file: short(link.last().map_or("", String::as_str)),
            form,
            family: short(&face.family),
            style: short(&face.style),
            postscript: name_of(&font, StringId::POSTSCRIPT_NAME).unwrap_or_default(),
            weight: Some(f64::from(attributes.weight.value())).filter(|w| w.is_finite()).unwrap_or(400.0),
            width: Some(f64::from(attributes.stretch.percentage())).filter(|w| w.is_finite()).unwrap_or(100.0),
            italic: attributes.style != Style::Normal,
            variable: !all.is_empty(),
            axes,
            ranges: ["wght", "wdth", "slnt"].map(range),
            instances,
            features: features(&font),
            icons: if icons.len() * 2 >= characters.len() { icons } else { Vec::new() },
            characters,
        })
    }

    pub fn family(&self) -> &str {
        &self.family
    }

    /// Whether the font has a glyph for each character of `text` that shows.
    pub fn has(&self, text: &str) -> bool {
        text.chars().filter(|c| !is_blank(u32::from(*c))).all(|c| self.characters.binary_search(&c).is_ok())
    }

    /// The first `most` letters of the font, without marks since those need a letter before them, or in a font without
    /// letters its first characters.
    pub fn letters(&self, most: usize) -> String {
        let is_mark = marks();
        let letters: String = self.characters.iter().copied().filter(|c| c.is_alphabetic() && !is_mark(*c)).take(most).collect();
        if letters.is_empty() { self.visible().take(most).collect() } else { letters }
    }

    /// The characters that show something.
    fn visible(&self) -> impl Iterator<Item = char> + '_ {
        let nothing = |c: char| {
            let code = u32::from(c);
            is_blank(code) || code & 0xFFFE == 0xFFFE || (0xFDD0..=0xFDEF).contains(&code)
        };
        self.characters.iter().copied().filter(move |c| !nothing(*c))
    }

    /// The value of `font-variation-settings` at `at`, a value for each axis with steps.
    fn settings(&self, at: impl Iterator<Item = String>) -> String {
        variation(self.axes.iter().map(|axis| axis.tag.as_str()).zip(at))
    }
}

/// Whether `code` is of private use.
fn is_private(code: u32) -> bool {
    matches!(code, 0xE000..=0xF8FF | 0xF_0000..=0xF_FFFD | 0x10_0000..=0x10_FFFD)
}

/// `name` as the end of a class name of CSS: letters, digits and hyphens.
fn class_part(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Whether a character is a mark on the one before it. Without the data none is.
fn marks() -> impl Fn(char) -> bool {
    let data = GlyphData::new().ok();
    move |c| {
        let of = data.as_ref().map(|data| data.general_category(u32::from(c)));
        matches!(of, Some(GeneralCategory::Mn | GeneralCategory::Mc | GeneralCategory::Me))
    }
}

/// The value of `font-variation-settings` with these values of the axes.
fn variation<'a>(at: impl Iterator<Item = (&'a str, String)>) -> String {
    let list: Vec<String> = at.map(|(tag, at)| format!("\"{tag:<4}\" {at}")).collect();
    if list.is_empty() { "normal".to_string() } else { list.join(",") }
}

/// The steps from `min` to `max`: the different `places` and the default, or even ones where those are too few or too many.
fn steps(min: f64, default: f64, max: f64, places: impl Iterator<Item = f64>) -> Vec<f64> {
    let rounded = |v: f64| (v * 1_000.0).round() / 1_000.0;
    let mut steps: Vec<f64> = places.chain([default]).map(rounded).collect();
    steps.sort_by(f64::total_cmp);
    steps.dedup();
    if PLACES.contains(&steps.len()) { steps } else { axis_stops(min, default, max, EVEN_STEPS) }
}

/// The features of the font, each with the name it gives a stylistic set or a character variant.
fn features(font: &FontRef<'_>) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    let mut add = |list: &FeatureList<'_>| {
        for record in list.feature_records().iter().take(MAX_RECORDS) {
            let tag = record.feature_tag().to_string();
            if !css_safe_tag(&tag) || (out.len() >= MAX_FEATURES && !out.contains_key(&tag)) {
                continue;
            }
            let name: &mut Option<String> = out.entry(tag).or_default();
            if name.is_some() {
                continue;
            }
            let params = record.feature(list.offset_data()).ok().and_then(|feature| feature.feature_params()).and_then(Result::ok);
            let id = match params {
                Some(FeatureParams::StylisticSet(set)) => Some(set.ui_name_id()),
                Some(FeatureParams::CharacterVariant(variant)) => Some(variant.feat_ui_label_name_id()),
                Some(FeatureParams::Size(_)) | None => None,
            };
            // An id below 256 belongs to the names of the font itself; 0 says that there is no name.
            *name = id.filter(|id| id.to_u16() >= 256).and_then(|id| name_of(font, id));
        }
    };
    if let Some(list) = font.gsub().ok().and_then(|table| table.feature_list().ok()) {
        add(&list);
    }
    if let Some(list) = font.gpos().ok().and_then(|table| table.feature_list().ok()) {
        add(&list);
    }
    out
}

fn name_of(font: &FontRef<'_>, id: StringId) -> Option<String> {
    let name = font.localized_strings(id).english_or_first()?;
    Some(short(&name.chars().take(MAX_NAME).collect::<String>())).filter(|name| !name.is_empty())
}

/// `name` on one line, without the end of a very long one.
fn short(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect::<String>().trim().to_string()
}

/// One folder or file name of a link, with everything but unreserved characters percent-encoded.
fn encoded(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    for byte in part.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            push(&mut out, format_args!("%{byte:02X}"));
        }
    }
    out
}

/// `text` as a CSS string with its quotes. HTML escapes are up to the caller.
fn css_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c == '<' || c.is_control() => push(&mut out, format_args!("\\{:x} ", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The beginning of `text` on one line: whole words of at most `most` characters, or that many characters of the first word.
fn beginning(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut long = 0_usize;
    for word in text.split_whitespace() {
        let more = word.chars().count();
        if long > 0 && long.saturating_add(more) >= most {
            break;
        }
        if long > 0 {
            out.push(' ');
        }
        out.extend(word.chars().take(most));
        long = long.saturating_add(more).saturating_add(1);
    }
    out
}

/// `language` if it is a language tag, else English, and the direction it is written in.
fn language(language: &str) -> (&str, &'static str) {
    let good = !language.is_empty() && language.len() <= 35 && language.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let language = if good { language } else { "en" };
    let first = language.split('-').next().unwrap_or_default().to_ascii_lowercase();
    (language, if RIGHT_TO_LEFT.contains(&first.as_str()) { "rtl" } else { "ltr" })
}

/// A button to choose or to switch, around `inner`, which is HTML already.
fn button(kind: &str, group: &str, id: &str, inner: &str, on: bool) -> String {
    let group = if group.is_empty() { String::new() } else { format!(" name=\"{group}\"") };
    let on = if on { " checked" } else { "" };
    format!("<label><input type=\"{kind}\"{group} id=\"{id}\"{on}><span>{inner}</span></label>")
}

/// The fonts of a page: each style once, the variable fonts last.
#[derive(Clone, Debug, PartialEq)]
pub struct WebPage {
    fonts: Vec<WebFont>,
    /// The one chosen at first.
    main: usize,
}

impl WebPage {
    /// `None` without a font. Of the files of one style in several formats the page takes one: WOFF2, WOFF, TTF, then OTF.
    pub fn new(fonts: Vec<WebFont>) -> Option<WebPage> {
        fn style(font: &WebFont) -> (&str, &str, &str, bool) {
            (&font.family, &font.style, &font.postscript, font.variable)
        }
        let mut kept: Vec<(WebFont, BTreeSet<Form>)> = Vec::new();
        for font in fonts {
            // Two files of one form are two fonts, whatever their names say.
            match kept.iter_mut().find(|(one, forms)| style(one) == style(&font) && !forms.contains(&font.form)) {
                Some((one, forms)) => {
                    forms.insert(font.form);
                    if font.form < one.form {
                        *one = font;
                    }
                }
                None => {
                    let forms = BTreeSet::from([font.form]);
                    kept.push((font, forms));
                }
            }
        }
        let mut fonts: Vec<WebFont> = kept.into_iter().map(|(font, _)| font).collect();
        fonts.sort_by_key(|font| font.variable);
        let far = |font: &WebFont| (font.italic, (font.width - 100.0).abs(), (font.weight - 400.0).abs());
        let nearer = |a: &WebFont, b: &WebFont| {
            let (a, b) = (far(a), far(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2))
        };
        let main = fonts.iter().enumerate().min_by(|a, b| nearer(a.1, b.1)).map(|(index, _)| index)?;
        Some(WebPage { fonts, main })
    }

    /// How many styles the page has.
    pub fn count(&self) -> usize {
        self.fonts.len()
    }

    /// The font chosen at first.
    pub fn main(&self) -> Option<&WebFont> {
        self.fonts.get(self.main)
    }

    /// The features of all fonts with the names the fonts give them, by tag.
    pub fn features(&self) -> Vec<(String, Option<String>)> {
        let mut out: BTreeMap<&str, Option<&str>> = BTreeMap::new();
        for (tag, name) in self.fonts.iter().flat_map(|font| &font.features) {
            let known = out.entry(tag).or_default();
            *known = known.or(name.as_deref());
        }
        out.into_iter().map(|(tag, name)| (tag.to_string(), name.map(str::to_string))).collect()
    }

    /// What each font is called among the styles.
    fn labels(&self, words: &WebWords) -> Vec<String> {
        let families: BTreeSet<&str> = self.fonts.iter().map(|font| font.family.as_str()).collect();
        let variable = self.fonts.iter().filter(|font| font.variable).count();
        let label = |font: &WebFont| {
            let style = match (font.variable, variable) {
                (false, _) => font.style.clone(),
                (true, 1) => words.variable.clone(),
                (true, _) => format!("{} {}", words.variable, font.style),
            };
            if families.len() > 1 { format!("{} {style}", font.family) } else { style }
        };
        let labels: Vec<String> = self.fonts.iter().map(label).collect();
        let several = |label: &String| labels.iter().filter(|other| *other == label).count() > 1;
        let told_apart = |(label, font): (&String, &WebFont)| if several(label) { format!("{label} ({})", font.file) } else { label.clone() };
        labels.iter().zip(&self.fonts).map(told_apart).collect()
    }

    /// The page as HTML.
    pub fn write(&self, options: &WebPageOptions) -> String {
        let Some(main) = self.main() else { return String::new() };
        let words = &options.words;
        let labels = self.labels(words);
        let buttons = self.fonts.len() <= BUTTONS;
        let features: Vec<&WebFeature> = options.features.iter().filter(|feature| css_safe_tag(&feature.tag)).take(MAX_FEATURES).collect();
        let line = if options.line.trim().is_empty() { beginning(&options.sample, LINE) } else { options.line.clone() };
        let line = escape(&line);

        // The style sheet: what each choice sets.
        let mut css = String::new();
        let mut first = format!("--face:f{};--size:{SIZE}px", self.main);
        let mut chosen = String::new();
        for (nth, font) in self.fonts.iter().enumerate() {
            push(
                &mut css,
                format_args!(
                    "@font-face{{font-family:f{nth};src:url(\"{}\") format(\"{}\")}}\n",
                    font.data.as_deref().unwrap_or(&font.href),
                    font.form.css()
                ),
            );
            let picked =
                if buttons { format!("body:has(#style-{nth}:checked)") } else { format!("body:has(#style option[value=\"{nth}\"]:checked)") };
            let settings = font.settings((0..font.axes.len()).map(|axis| format!("var(--a{nth}-{axis})")));
            push(&mut chosen, format_args!("{picked}{{--face:f{nth};--axes:{settings}}}\n"));
            if nth == self.main {
                push(&mut first, format_args!(";--axes:{settings}"));
            }
            if !font.axes.is_empty() {
                push(&mut chosen, format_args!("{picked} .axes-{nth}{{display:flex}}\n"));
            }
            for (axis, of) in font.axes.iter().enumerate() {
                push(&mut first, format_args!(";--a{nth}-{axis}:{}", num(of.default)));
                for (step, at) in of.steps.iter().enumerate() {
                    push(&mut chosen, format_args!("body:has(#a{nth}-{axis}-{step}:checked){{--a{nth}-{axis}:{}}}\n", num(*at)));
                }
            }
        }
        for size in SIZE_BUTTONS {
            push(&mut chosen, format_args!("body:has(#size-{size}:checked){{--size:{size}px}}\n"));
        }
        for (nth, feature) in features.iter().enumerate() {
            let (now, turned, then) = if feature.on { (1, ":not(:checked)", 0) } else { (0, ":checked", 1) };
            push(&mut first, format_args!(";--g{nth}:{now}"));
            push(&mut chosen, format_args!("body:has(#g{nth}{turned}){{--g{nth}:{then}}}\n"));
        }
        css.push_str(STYLE);
        push(&mut css, format_args!("body{{{first}}}\n{chosen}"));
        if !features.is_empty() {
            let list: Vec<String> = features.iter().enumerate().map(|(nth, feature)| format!("\"{:<4}\" var(--g{nth})", feature.tag)).collect();
            push(&mut css, format_args!(".f{{font-feature-settings:{}}}\n", list.join(",")));
        }

        let mut page = String::new();
        let (language, direction) = language(&options.language);
        push(
            &mut page,
            format_args!(
                "<!DOCTYPE html>\n<html lang=\"{language}\" dir=\"{direction}\">\n<head>\n<meta charset=\"utf-8\">\n\
                 <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\n{css}</style>\n</head>\n<body>\n",
                escape(&main.family)
            ),
        );
        self.bar(&mut page, words, &labels, &features, buttons);

        // A line break right after the tag is not part of the text.
        push(
            &mut page,
            format_args!(
                "<main>\n<form><textarea class=\"f own\" lang=\"\" dir=\"auto\" spellcheck=\"false\" aria-label=\"{}\">\n{}</textarea>\
                 <button type=\"reset\">{}</button></form>\n",
                escape(&words.text),
                escape(&options.sample),
                escape(&words.reset)
            ),
        );
        let rows = self.rows(&labels);
        if !rows.is_empty() {
            push(&mut page, format_args!("<h2>{}</h2>\n", escape(&words.styles)));
            for (name, number, style) in rows {
                push(
                    &mut page,
                    format_args!(
                        "<div class=\"row\"><small><bdi>{}</bdi> {}</small><p class=\"f\" lang=\"\" dir=\"auto\" style=\"{}\">{line}</p></div>\n",
                        escape(&name),
                        num(number),
                        escape(&style)
                    ),
                );
            }
        }
        push(&mut page, format_args!("<h2>{}</h2>\n", escape(&words.sizes)));
        for size in SIZES {
            push(
                &mut page,
                format_args!(
                    "<div class=\"row size\"><small>{size}</small><p class=\"f\" lang=\"\" dir=\"auto\" style=\"font-size:{size}px\">{line}</p></div>\n"
                ),
            );
        }
        push(&mut page, format_args!("<h2>{}</h2>\n<div class=\"f chars\" lang=\"\">", escape(&words.characters)));
        let is_mark = marks();
        let holds_marks = main.characters.binary_search(&'\u{A0}').is_ok();
        // The icons stand below with their names.
        for c in main.visible().filter(|c| main.icons.is_empty() || !is_private(u32::from(*c))).take(MAX_CHARACTERS) {
            let before = if holds_marks && is_mark(c) { "&nbsp;" } else { "" };
            push(&mut page, format_args!("<span>{before}{}</span>", escape(&c.to_string())));
        }
        if !main.icons.is_empty() {
            page.push_str("</div>\n<div class=\"icons\">");
            for (c, name) in &main.icons {
                let code = u32::from(*c);
                push(&mut page, format_args!("<span><b class=\"f\">&#x{code:X};</b><bdi>{}</bdi><small>U+{code:04X}</small></span>", escape(name)));
            }
        }
        push(&mut page, format_args!("</div>\n<h2>CSS</h2>\n<pre dir=\"ltr\">{}</pre>\n</main>\n", escape(&self.code())));
        if self.fonts.iter().any(|font| !font.axes.is_empty()) {
            page.push_str(AXIS_SCRIPT);
        }
        page.push_str("</body>\n</html>\n");
        page
    }

    /// The bar with the choices, which stays at the top.
    fn bar(&self, page: &mut String, words: &WebWords, labels: &[String], features: &[&WebFeature], buttons: bool) {
        page.push_str("<nav>\n");
        let styles = escape(&words.styles);
        if buttons {
            push(page, format_args!("<div role=\"radiogroup\" aria-label=\"{styles}\">"));
            for (nth, (label, font)) in labels.iter().zip(&self.fonts).enumerate() {
                // A name stands in its own style where the font has its letters.
                let own = if font.has(label) { format!(" class=\"f\" style=\"--face:f{nth};--axes:normal\"") } else { String::new() };
                let inner = format!("<b{own}><bdi>{}</bdi></b>", escape(label));
                page.push_str(&button("radio", "style", &format!("style-{nth}"), &inner, nth == self.main));
            }
            page.push_str("</div>\n");
        } else {
            push(page, format_args!("<div><select id=\"style\" aria-label=\"{styles}\">"));
            for (nth, label) in labels.iter().enumerate() {
                let on = if nth == self.main { " selected" } else { "" };
                push(page, format_args!("<option value=\"{nth}\" dir=\"auto\"{on}>{}</option>", escape(label)));
            }
            page.push_str("</select></div>\n");
        }
        for (nth, font) in self.fonts.iter().enumerate() {
            for (axis, of) in font.axes.iter().enumerate() {
                let (group, name, now) = (format!("a{nth}-{axis}"), escape(&of.name), nearest(&of.steps, of.default));
                push(page, format_args!("<div class=\"axis axes-{nth}\" role=\"radiogroup\" aria-label=\"{name}\"><em><bdi>{name}</bdi></em>"));
                for (step, at) in of.steps.iter().enumerate() {
                    page.push_str(&button("radio", &group, &format!("{group}-{step}"), &num(*at), step == now));
                }
                let (first, last) = (of.steps.first().copied().unwrap_or(of.default), of.steps.last().copied().unwrap_or(of.default));
                let (min, max, value) = (num(of.min.min(first)), num(of.max.max(last)), num(of.default));
                push(
                    page,
                    format_args!(
                        "<input type=\"range\" data-a=\"--{group}\" min=\"{min}\" max=\"{max}\" step=\"any\" value=\"{value}\" aria-label=\"{name}\" hidden>\
                         <input type=\"number\" min=\"{min}\" max=\"{max}\" step=\"any\" value=\"{value}\" aria-label=\"{name}\" hidden>"
                    ),
                );
                page.push_str("</div>\n");
            }
        }
        let size = escape(&words.size);
        push(page, format_args!("<div role=\"radiogroup\" aria-label=\"{size}\"><em>{size}</em>"));
        for size in SIZE_BUTTONS {
            page.push_str(&button("radio", "size", &format!("size-{size}"), &size.to_string(), size == SIZE));
        }
        page.push_str("</div>\n");
        if !features.is_empty() {
            push(page, format_args!("<details><summary>{}</summary><div>", escape(&words.features)));
            for (nth, feature) in features.iter().enumerate() {
                let name = format!("<bdi>{}</bdi>", escape(&short(&feature.name)));
                page.push_str(&button("checkbox", "", &format!("g{nth}"), &name, feature.on));
            }
            page.push_str("</div></details>\n");
        }
        push(page, format_args!("<div>{}</div>\n</nav>\n", button("checkbox", "", "dark", &escape(&words.dark), false)));
    }

    /// The rows of the section Styles: the name, the weight and the `style` attribute of each style, or of the instances of
    /// the variable fonts where there is no other font.
    fn rows(&self, labels: &[String]) -> Vec<(String, f64, String)> {
        let fonts = || self.fonts.iter().enumerate();
        let single = fonts().zip(labels).filter(|((_, font), _)| !font.variable);
        let mut rows: Vec<_> =
            single.map(|((nth, font), label)| (label.clone(), font.weight, format!("--face:f{nth};--axes:normal"))).take(MAX_ROWS).collect();
        if rows.is_empty() {
            let of = |(nth, font): (usize, &WebFont)| {
                let row = |one: &Named| (one.name.clone(), one.weight.unwrap_or(font.weight), format!("--face:f{nth};--axes:{}", one.settings));
                font.instances.iter().filter(|one| !one.name.is_empty()).map(row).collect::<Vec<_>>()
            };
            rows = fonts().flat_map(of).take(MAX_ROWS).collect();
        }
        rows
    }

    /// The CSS for a page of one's own.
    fn code(&self) -> String {
        type Told = (String, String);
        let single = self.fonts.iter().any(|font| !font.variable);
        let span = |range: Option<(f64, f64)>, one: f64, least: f64, most: f64, unit: &str| {
            let text = |v: f64| format!("{}{unit}", num(v.clamp(least, most)));
            range.map_or_else(|| text(one), |(min, max)| format!("{} {}", text(min), text(max)))
        };
        let told = |font: &WebFont| -> Told {
            let [weights, widths, slants] = font.ranges;
            let mut lines = format!("  font-weight: {};\n", span(weights, font.weight, 1.0, 1_000.0, ""));
            if widths.is_some() || font.width != 100.0 {
                push(&mut lines, format_args!("  font-stretch: {};\n", span(widths, font.width, 1.0, 1_000.0, "%")));
            }
            if let Some((min, max)) = slants {
                // The axis counts against the clock, CSS with it.
                push(&mut lines, format_args!("  font-style: oblique {};\n", span(Some((-max, -min)), 0.0, -90.0, 90.0, "deg")));
            } else if font.italic {
                lines.push_str("  font-style: italic;\n");
            }
            // A variable font beside single styles would be one more face for the same weights.
            (if font.variable && single { format!("{} VF", font.family) } else { font.family.clone() }, lines)
        };
        let mut all: Vec<Told> = self.fonts.iter().map(told).collect();
        // Of two faces that say the same the browser takes one: those have families of their own.
        let twice = |all: &[Told], one: &Told| all.iter().filter(|other| *other == one).count() > 1;
        let before = all.clone();
        for ((told, font), is) in all.iter_mut().zip(&self.fonts).zip(&before) {
            if twice(&before, is) {
                told.0 = format!("{} {}", font.family, font.style);
            }
        }
        let before = all.clone();
        for ((told, font), is) in all.iter_mut().zip(&self.fonts).zip(&before) {
            if twice(&before, is) {
                told.0 = font.file.clone();
            }
        }
        let mut out = String::new();
        for ((family, lines), font) in all.iter().zip(&self.fonts) {
            push(
                &mut out,
                format_args!(
                    "@font-face {{\n  font-family: {};\n{lines}  src: url(\"{}\") format(\"{}\");\n}}\n",
                    css_string(family),
                    font.href,
                    font.form.css()
                ),
            );
        }
        let family = all.get(self.main).map_or("", |(family, _)| family.as_str());
        let icons = self.fonts.get(self.main).map_or(&[][..], |font| &font.icons);
        if icons.is_empty() {
            push(&mut out, format_args!("\nbody {{\n  font-family: {}, sans-serif;\n}}", css_string(family)));
            return out;
        }
        // An icon is a class, so that a page needs no code: <span class="icon icon-NAME"></span>.
        push(&mut out, format_args!("\n.icon::before {{\n  font-family: {};\n}}", css_string(family)));
        let mut taken = BTreeSet::new();
        for (c, name) in icons {
            let code = u32::from(*c);
            let mut class = class_part(name);
            if !taken.insert(class.clone()) {
                class = format!("{class}-{code:x}");
                taken.insert(class.clone());
            }
            push(&mut out, format_args!("\n.icon-{class}::before {{ content: \"\\{code:x}\"; }}"));
        }
        out
    }
}

/// Shows the slider and the field of each axis and keeps them, the steps and the place in step.
const AXIS_SCRIPT: &str = "\
<script>
for (const axis of document.querySelectorAll('nav .axis')) {
  const slider = axis.querySelector('input[type=range]'), field = axis.querySelector('input[type=number]');
  const steps = [...axis.querySelectorAll('input[type=radio]')];
  const set = (value, from) => {
    document.body.style.setProperty(slider.dataset.a, value);
    if (from !== slider) slider.value = value;
    if (from !== field) field.value = value;
    for (const step of steps) step.checked = Number(step.nextElementSibling.textContent) === value;
  };
  const within = value => Math.min(Number(field.max), Math.max(Number(field.min), value));
  slider.oninput = () => set(Math.round(slider.value * 100) / 100, slider);
  field.oninput = () => {
    const value = field.valueAsNumber;
    if (value === within(value)) set(value, field);
  };
  field.onchange = () => set(within(Number.isFinite(field.valueAsNumber) ? field.valueAsNumber : Number(slider.value)), null);
  for (const step of steps) step.onchange = () => set(Number(step.nextElementSibling.textContent), step);
  slider.hidden = field.hidden = false;
  set(Math.round(slider.value * 100) / 100, slider);
}
</script>
";

/// A letter the font lacks, or all of them when its file is not there, shows in a typewriter face, so that nobody takes
/// another font for it.
const STYLE: &str = "\
*{box-sizing:border-box}
:root{color-scheme:light;--ink:#1b1d1f;--paper:#fff;--quiet:#6a7076;--line:#dfe2e5}
:root:has(#dark:checked){color-scheme:dark;--ink:#eceef0;--paper:#17191b;--quiet:#9aa1a8;--line:#33373b}
body{margin:0;background:var(--paper);color:var(--ink);font:14px/1.4 system-ui,sans-serif}
.f{font-family:var(--face),\"Courier New\",monospace;font-variation-settings:var(--axes);font-weight:400;font-style:normal;font-synthesis:none}
nav{position:sticky;top:0;z-index:1;display:flex;flex-wrap:wrap;gap:6px 22px;padding:10px 24px;background:var(--paper);border-bottom:1px solid var(--line)}
nav div{display:flex;flex-wrap:wrap;gap:4px}
nav .axis{display:none}
nav em{padding:5px 4px;color:var(--quiet);font-style:normal;font-weight:600}
nav label{position:relative}
nav input{position:absolute;opacity:0}
nav .axis input[type=range],nav .axis input[type=number]{position:static;opacity:1;align-self:center}
nav .axis input[type=range]{width:min(220px,50vw);accent-color:#2b7de9}
nav .axis input[type=number]{width:6.5em;padding:4px 6px;border:1px solid var(--line);border-radius:6px;background:var(--paper);color:var(--ink);font:inherit}
nav .axis input[hidden]{display:none}
nav label span{display:block;padding:5px 10px;border-radius:6px;cursor:pointer;color:var(--quiet);overflow-wrap:anywhere}
nav b{font-size:16px;line-height:20px;font-weight:400}
nav input:checked+span{background:var(--line);color:var(--ink)}
nav input:focus-visible+span,summary:focus-visible,select:focus-visible,button:focus-visible{outline:2px solid #2b7de9}
nav select{max-width:min(320px,80vw);padding:5px 8px;border:1px solid var(--line);border-radius:6px;background:var(--paper);color:var(--ink);font:inherit}
details{position:relative}
summary{padding:5px 10px;border-radius:6px;cursor:pointer;color:var(--quiet)}
details[open] summary{background:var(--line);color:var(--ink)}
details div{position:absolute;top:34px;inset-inline-start:0;width:260px;max-height:60vh;overflow:auto;flex-flow:column nowrap;padding:8px;border:1px solid var(--line);border-radius:8px;background:var(--paper);box-shadow:0 8px 24px #0002}
main{max-width:1200px;margin:auto;padding:0 24px 80px}
h2{margin:56px 0 14px;font:600 14px system-ui,sans-serif;color:var(--quiet)}
form{padding-top:28px;text-align:end}
.own{display:block;width:100%;min-height:2.8em;field-sizing:content;resize:vertical;padding:.15em 0;border:0;border-bottom:1px solid var(--line);border-radius:0;outline:0;background:none;color:inherit;font-size:var(--size);line-height:1.3;unicode-bidi:plaintext;text-align:start}
.own:focus{border-color:#2b7de9}
form button{margin-top:8px;padding:5px 10px;border:1px solid var(--line);border-radius:6px;background:none;color:var(--quiet);font:inherit;cursor:pointer}
.row{display:grid;grid-template-columns:110px minmax(0,1fr);align-items:baseline;padding:7px 0;border-top:1px solid var(--line)}
.row p{margin:0;font-size:34px;line-height:1.25;overflow-wrap:anywhere}
.size p{line-height:1.35}
small{font-size:13px;color:var(--quiet);overflow-wrap:anywhere}
.chars{display:grid;grid-template-columns:repeat(auto-fill,minmax(56px,1fr));font-size:30px;line-height:56px;text-align:center}
.chars span{border:1px solid var(--line);margin:0 -1px -1px 0}
.icons{display:grid;grid-template-columns:repeat(auto-fill,minmax(120px,1fr));gap:18px 12px;margin-top:24px;text-align:center}
.icons b{display:block;font-size:44px;line-height:1.3}
.icons bdi,.icons small{display:block;overflow-wrap:anywhere}
pre{overflow:auto;padding:16px;border:1px solid var(--line);border-radius:8px;font:13px/1.5 ui-monospace,monospace;user-select:all;-webkit-user-select:all}
@media (max-width:600px){.row{grid-template-columns:minmax(0,1fr)}.row p{font-size:28px}nav,main{padding-inline:16px}details{position:static}details div{top:100%;inset-inline:16px;width:auto}}
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_has_the_places_of_the_instances_or_even_steps() {
        assert_eq!(steps(200.0, 400.0, 800.0, [800.0, 200.0, 400.0, 800.0].into_iter()), [200.0, 400.0, 800.0]);
        assert_eq!(steps(200.0, 400.0, 800.0, [].into_iter()), [200.0, 350.0, 400.0, 500.0, 650.0, 800.0]);
        assert_eq!(steps(0.0, 0.0, 100.0, (0..60).map(f64::from)), [0.0, 25.0, 50.0, 75.0, 100.0]);
    }

    #[test]
    fn links_and_css_strings_hold_nothing_that_ends_them() {
        assert_eq!(encoded("Häfen \"1\"\\</style>.woff2"), "H%C3%A4fen%20%221%22%5C%3C%2Fstyle%3E.woff2");
        assert_eq!(encoded(".."), "..");
        assert_eq!(css_string("a\"b\\c</style>\n"), "\"a\\\"b\\\\c\\3c /style>\\a \"");
    }

    #[test]
    fn the_page_says_its_language_and_direction() {
        for (given, said) in [("de", ("de", "ltr")), ("ar-EG", ("ar-EG", "rtl")), ("", ("en", "ltr")), ("a\"><b", ("en", "ltr"))] {
            assert_eq!(language(given), said, "{given}");
        }
    }

    #[test]
    fn a_row_begins_as_the_sample_does() {
        assert_eq!(beginning("Harbor\nThe quick brown fox", 12), "Harbor The");
        assert_eq!(beginning("אבגדהוזחטיכלמנ", 5), "אבגדה");
    }
}
