//! The page Names (card I2): what the family and its styles are called, in every language, and which style the Bold and the
//! Italic button give.

use std::rc::Rc;

use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::{DEFAULT_LANGUAGE, Font, Instance, LANGUAGES, Properties, PropertyValue};
use serde_json::{Value, json};

use super::fields::{self, Fields};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Button, Choice, List, Section, Text};
use crate::places::kit::{self, Way};
use crate::places::release::work::Desk;
use crate::places::tokens::{Look, font, part};

craft::ui::words! {
    /// The words of the page Names, and of what is wrong with a name.
    pub struct NamesWords {
        family_section: "glyphcraftInfoNames.familySection" = "Family";
        name: "glyphcraftInfoNames.name" = "Name";
        family: "glyphcraftInfoNames.family" = "Family name";
        untitled: "glyphcraftInfoNames.untitled" = "Untitled";
        postscript: "glyphcraftInfoNames.postscript" = "PostScript name";
        language: "glyphcraftInfoNames.language" = "Language";
        find_language: "glyphcraftInfoNames.findLanguage" = "Find Language";
        every_language: "glyphcraftInfoNames.everyLanguage" = "All languages";
        styles: "glyphcraftInfoNames.styles" = "Instances";
        style: template "glyphcraftInfoNames.style" = "Name of {style}";
        bold_of: "glyphcraftInfoNames.boldOf" = "Bold of";
        italic_of: "glyphcraftInfoNames.italicOf" = "Italic of";
        bold: template "glyphcraftInfoNames.bold" = "{style}: Bold of";
        italic: template "glyphcraftInfoNames.italic" = "{style}: Italic of";
        none: "glyphcraftInfoNames.none" = "None";
        no_styles: "glyphcraftInfoNames.noStyles" = "No instances";
        add_styles: "glyphcraftInfoNames.addStyles" = "Add Instances from Masters";
        shares_file: template "glyphcraftInfoNames.sharesFile" = "Same file name: {name}";
        shares_name: template "glyphcraftInfoNames.sharesName" = "Same PostScript name: {name}";
        shares_menu: template "glyphcraftInfoNames.sharesMenu" = "Same place in menus: {name}";
        open: template "glyphcraftInfoNames.open" = "Names with problems: {n}";
        unnamed: "glyphcraftInfoNames.unnamed" = "No family name";
    }
}

/// Most styles whose names are shown.
const STYLES: usize = 400;
/// The width of the lists beside the names of the styles.
const LINK: f32 = 130.0;
/// The style that a bold or an italic one belongs to when the font names none.
const REGULAR: &str = "Regular";

/// What a file says about its name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    pub index: usize,
    pub whole: bool,
    /// The family and the style in programs that list all styles, and in those that know four.
    pub menu: (String, String),
    pub office: (String, String),
    pub full: String,
    pub postscript: String,
    pub version: String,
    pub unique: String,
    /// The names it shares with other files: which name, and the name.
    pub shares: Vec<(String, String)>,
    pub error: Option<String>,
}

/// The names every style of the font writes, as the compiler makes them.
pub fn read(session: &mut Session, desk: &Desk) -> Result<Vec<Named>, String> {
    let reply = desk.run(session, "font.instance.names", &json!({}))?;
    let all = reply.get("instances").and_then(Value::as_array).into_iter().flatten();
    Ok(all.filter_map(named).collect())
}

fn named(entry: &Value) -> Option<Named> {
    let text = |of: &Value, key: &str| of.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let list = |key: &str| entry.get(key).and_then(Value::as_array).into_iter().flatten();
    // The English names Windows reads; every program has them.
    let name = |id: u64| {
        let of = |n: &&Value| n.get("id").and_then(Value::as_u64) == Some(id) && n.get("platform").and_then(Value::as_u64) == Some(3);
        let all = || list("names").filter(of);
        let english = all().find(|n| n.get("language").and_then(Value::as_u64) == Some(0x409));
        english.or_else(|| all().next()).map(|n| text(n, "text")).unwrap_or_default()
    };
    let office = (name(1), name(2));
    let or = |a: String, b: &str| if a.is_empty() { b.to_string() } else { a };
    Some(Named {
        index: usize::try_from(entry.get("index")?.as_u64()?).ok()?,
        whole: text(entry, "type") == "variable",
        menu: (or(name(16), &office.0), or(name(17), &office.1)),
        office,
        full: name(4),
        postscript: name(6),
        version: name(5),
        unique: name(3),
        shares: list("conflicts").map(|c| (text(c, "field"), text(c, "value"))).collect(),
        error: entry.get("error").and_then(Value::as_str).map(str::to_string),
    })
}

/// What is open with the names, in a few words.
pub fn open(cx: &PlaceCx<'_>, names: Option<&[Named]>, words: &NamesWords) -> Option<String> {
    let family = &cx.view.doc.font.family_name;
    if family.trim().is_empty() || family.starts_with("Untitled") {
        return Some(words.unnamed.as_str().to_string());
    }
    let open = names.unwrap_or_default().iter().filter(|n| !n.shares.is_empty() || n.error.is_some()).count();
    (open > 0).then(|| words.open.fill(&[("n", cx.app.tongue.count(open).as_str())]))
}

/// What the page remembers.
#[derive(Default)]
pub struct Shown {
    /// The language whose names show, by its tag in the font; `None` for the names every language gets.
    language: Option<String>,
}

/// The text of the property `key` in the language `tag`.
fn text_in<'a>(properties: &'a Properties, key: &str, tag: &str) -> Option<&'a str> {
    match &properties.get(key)?.value {
        PropertyValue::Localized(all) => all.iter().find(|l| l.language == tag).map(|l| l.value.as_str()),
        PropertyValue::Single(text) => (tag == DEFAULT_LANGUAGE).then_some(text.as_str()),
    }
}

/// The languages names can be given in, by their tags: those the font has names in first, then the ones most people use,
/// then the others by name. The names are in the language of `t`; `usual` takes the English one.
fn languages(t: &Tongue, font: &Font, usual: impl Fn(&str) -> Option<usize>) -> Vec<(&'static str, String)> {
    let lists = std::iter::once(&font.info.properties).chain(font.instances.iter().map(|i| &i.properties));
    let mut held: Vec<&str> = Vec::new();
    for property in lists.flat_map(|p| &p.0) {
        if let PropertyValue::Localized(all) = &property.value {
            held.extend(all.iter().map(|l| l.language.as_str()));
        }
    }
    languages_holding(t, &held, usual)
}

/// [`languages`] where the names are in the languages `held`.
pub(crate) fn languages_holding(t: &Tongue, held: &[&str], usual: impl Fn(&str) -> Option<usize>) -> Vec<(&'static str, String)> {
    // English is what every language gets.
    let tags = LANGUAGES.iter().map(|(tag, _)| *tag).filter(|tag| *tag != "ENG");
    let mut out: Vec<(&'static str, &str)> = tags.map(|tag| (tag, glyphcraft_engine::language_name(tag).unwrap_or(tag))).collect();
    out.sort_by_cached_key(|(tag, name)| (!held.contains(tag), usual(name).unwrap_or(usize::MAX), t.name(name).into_owned()));
    out.into_iter().map(|(tag, name)| (tag, t.name(name).into_owned())).collect()
}

/// Writes `text` as the name `key` in the language `tag`, or takes the name away once it is empty.
fn set_in(fields: &mut Fields, cx: &mut PlaceCx<'_>, of: &str, (key, tag): (&str, &str), style: Option<usize>, text: &str) {
    let mut params = json!({ "scope": if style.is_some() { "instance" } else { "font" }, "key": key, "language": tag });
    if let (Some(o), Some(index)) = (params.as_object_mut(), style) {
        o.insert("targets".into(), json!([index]));
    }
    let text = text.trim();
    if text.is_empty() {
        fields.run(cx, of, "font.info.removeLocalizedValue", params);
        return;
    }
    if let Some(o) = params.as_object_mut() {
        o.insert("value".into(), json!(text));
    }
    fields.run(cx, of, "font.info.setLocalizedValue", params);
}

/// The values that make `text` the name every language gets: `key`, and `list`, whose own text for all languages would
/// go before it in the files.
fn for_all(properties: &Properties, key: &str, list: &str, text: &str) -> Value {
    let mut values = serde_json::Map::new();
    values.insert(key.to_string(), json!(text));
    if text_in(properties, list, DEFAULT_LANGUAGE).is_some() && !text.is_empty() {
        values.insert(list.to_string(), json!(text));
    }
    Value::Object(values)
}

pub fn page(ui: &mut Ui, cx: &mut PlaceCx<'_>, shown: &mut Shown, fields: &mut Fields, names: Option<&[Named]>) {
    let words = Env::of(ui).words::<NamesWords>();
    fields.unfold(cx, "info.family", &["familyName"]);
    Section::new("info.family", words.family_section.as_str()).show(ui, cx, |ui, cx| family(ui, cx, shown, fields, names, &words));
    let count = cx.view.doc.font.instances.len();
    Section::new("info.styles", words.styles.as_str()).count(count).show(ui, cx, |ui, cx| {
        if count == 0 {
            panel::empty(ui, words.no_styles.as_str());
            if fields::button(ui, Button::new(words.add_styles.as_str())).clicked() {
                cx.run("font.instance.addForEachMaster", json!({}));
            }
            return;
        }
        styles(ui, cx, shown.language.as_deref(), fields, names.unwrap_or_default(), &words);
    });
}

fn family(ui: &mut Ui, cx: &mut PlaceCx<'_>, shown: &mut Shown, fields: &mut Fields, names: Option<&[Named]>, words: &NamesWords) {
    const KEY: &str = "familyName";
    let doc = Rc::clone(&cx.view.doc);
    let family = doc.font.family_name.as_str();
    let info = &doc.font.info.properties;
    let (now, placeholder) = match &shown.language {
        Some(tag) => (text_in(info, "familyNames", tag).unwrap_or_default(), family),
        None => (family, words.untitled.as_str()),
    };
    let field = Text::new(words.family.as_str(), Some(now)).placeholder(placeholder);
    if let Some(name) = fields.text_row(ui, KEY, words.name.as_str(), field) {
        match &shown.language {
            Some(tag) => set_in(fields, cx, KEY, ("familyNames", tag), None, &name),
            None => fields.run(cx, KEY, "font.info.set", json!({ "values": for_all(info, KEY, "familyNames", name.trim()) })),
        }
    }
    // The font keeps no such name for the family: each file has its own, on the page Files. This is the part they share.
    let first = names.unwrap_or_default().iter().find(|named| !named.postscript.is_empty());
    let shared = first.map(|named| named.postscript.split('-').next().unwrap_or_default());
    let rect = panel::row(ui, words.postscript.as_str());
    Text::new(words.postscript.as_str(), Some(shared.unwrap_or_default())).off(true).show(ui, rect);
    let list = cx.language_list();
    let all = languages(&Tongue::of(ui), &doc.font, |name| list.usual_name(name));
    let every = Choice::new(None, words.every_language.as_str());
    let choices: Vec<Choice<Option<String>>> =
        std::iter::once(every).chain(all.into_iter().map(|(tag, name)| Choice::new(Some(tag.to_string()), name).note(tag))).collect();
    let name = words.language.as_str();
    let languages = List::new(name, Some(&shown.language), &choices).find(words.find_language.as_str());
    if let Some(picked) = fields.list_row(ui, "language", name, languages) {
        shown.language = picked;
    }
}

/// What is wrong with the names of a file, in a few words.
pub fn fault(t: &Tongue, named: &Named, words: &NamesWords) -> Option<String> {
    named.error.as_deref().map(|why| plain_text::refusal(t, why, None)).or_else(|| {
        let (field, name) = named.shares.first()?;
        let words = match field.as_str() {
            "fileName" => &words.shares_file,
            "postscriptName" => &words.shares_name,
            _ => &words.shares_menu,
        };
        Some(words.fill(&[("name", name.as_str())]))
    })
}

/// Which of the two buttons of a program with four styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Bold,
    Italic,
}

impl Key {
    fn flag(self) -> &'static str {
        match self {
            Key::Bold => "isBold",
            Key::Italic => "isItalic",
        }
    }

    fn is_on(self, style: &Instance) -> bool {
        match self {
            Key::Bold => style.is_bold,
            Key::Italic => style.is_italic,
        }
    }

    /// The style `style` is the bold or the italic one of; empty for none.
    fn base(self, style: &Instance) -> &str {
        if self.is_on(style) { style.link_style.as_deref().filter(|name| !name.is_empty()).unwrap_or(REGULAR) } else { "" }
    }
}

/// The parameters that make the style `index` the bold or the italic one of `base`, or of none when `base` is empty. The
/// link stays while the other button leads to the style too.
fn link(key: Key, index: usize, style: &Instance, base: &str) -> Value {
    let mut params = json!({ "instances": [index] });
    let other = if key == Key::Bold { Key::Italic } else { Key::Bold };
    if let Some(o) = params.as_object_mut() {
        o.insert(key.flag().to_string(), json!(!base.is_empty()));
        if !base.is_empty() || !other.is_on(style) {
            o.insert("linkStyle".into(), json!(base));
        }
    }
    params
}

/// Whether the font has a style that slants: only then there is something to be the italic of.
fn slants(font: &Font) -> bool {
    font.instances.iter().any(|style| style.is_italic || ["Italic", "Oblique"].iter().any(|word| style.name.contains(word)))
}

/// A row for every style: its name to type over, and the styles it is the bold and the italic one of.
fn styles(ui: &mut Ui, cx: &mut PlaceCx<'_>, language: Option<&str>, fields: &mut Fields, names: &[Named], words: &NamesWords) {
    let look = Look::of(ui);
    let t = Tongue::of(ui);
    let doc = Rc::clone(&cx.view.doc);
    let mut keys = vec![(Key::Bold, &words.bold_of, &words.bold)];
    if slants(&doc.font) {
        keys.push((Key::Italic, &words.italic_of, &words.italic));
    }
    // The field of the name keeps half of the row.
    let wide = LINK.min(((ui.available_width() / 2.0) / keys.len() as f32 - part::M).max(0.0));
    let cells = |row: Rect| -> (Rect, Vec<Rect>) {
        let way = Way::of(row);
        let left = row.right() - keys.len() as f32 * (wide + part::M);
        let lists = (0..keys.len()).map(|nth| {
            let x = left + part::M + nth as f32 * (wide + part::M);
            way.rect(Rect::from_min_size(pos2(x, row.top()), vec2(wide, row.height())))
        });
        (way.rect(Rect::from_min_max(row.min, pos2(left, row.bottom()))), lists.collect())
    };
    let (title, heads) = cells(panel::one(ui));
    let head = |rect: Rect, words: &str| kit::lay_line(ui, rect.left_center(), words, font(part::TEXT), look.quiet, rect.width());
    head(title, words.name.as_str());
    for (rect, (_, title, _)) in heads.iter().zip(&keys) {
        head(*rect, title.as_str());
    }
    for (index, style) in doc.font.instances.iter().enumerate().take(STYLES) {
        let row = panel::one(ui);
        let key = format!("style {index}");
        let wrong = names.iter().find(|n| n.index == index).filter(|_| style.exports).and_then(|named| fault(&t, named, words));
        if ui.is_rect_visible(row) {
            let (place, lists) = cells(row);
            {
                // `push_id` would take a row of its own.
                let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(("style", index)).max_rect(row));
                let title = words.style.fill(&[("style", style.name.as_str())]);
                let (now, placeholder) = match language {
                    Some(tag) => (text_in(&style.properties, "styleNames", tag).unwrap_or_default(), style.name.as_str()),
                    None => (style.name.as_str(), ""),
                };
                let field = Text::new(&title, Some(now)).placeholder(placeholder).bad(wrong.is_some());
                match (fields.text(ui, &key, field, place), language) {
                    (Some(name), Some(tag)) => set_in(fields, cx, &key, ("styleNames", tag), Some(index), &name),
                    (Some(name), None) => {
                        let values = for_all(&style.properties, "name", "styleNames", name.trim());
                        fields.run(cx, &key, "font.info.set", json!({ "scope": "instance", "targets": [index], "values": values }));
                    }
                    (None, _) => {}
                }
                for (rect, (which, _, name)) in lists.iter().zip(&keys) {
                    let now = which.base(style).to_string();
                    let others = doc.font.instances.iter().filter(|other| other.kind.is_none() && other.name != style.name);
                    let mut bases = vec![String::new()];
                    for base in others.map(|other| other.name.clone()).chain([now.clone()]) {
                        if !bases.contains(&base) {
                            bases.push(base);
                        }
                    }
                    let words_of = |base: &String| if base.is_empty() { words.none.as_str().to_string() } else { base.clone() };
                    let choices: Vec<Choice<String>> = bases.iter().map(|base| Choice::new(base.clone(), words_of(base))).collect();
                    let name = name.fill(&[("style", style.name.as_str())]);
                    // A variable font is no style of four.
                    if let Some(base) = List::new(&name, Some(&now), &choices).off(style.kind.is_some()).show(ui, *rect) {
                        fields.run(cx, &key, "font.instance.set", link(*which, index, style, &base));
                    }
                }
            }
        }
        if let Some(wrong) = &wrong {
            fields::lines(ui, wrong, look.bad);
        }
        fields.fault(ui, &key);
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Font, Instance, Localized, Property, PropertyValue};
    use serde_json::json;

    use super::{Key, for_all, languages, link, text_in};
    use crate::app::tongue::Tongue;

    fn font() -> Font {
        let mut font = Font::new("Test");
        let name = |language: &str, value: &str| Localized { language: language.into(), value: value.into(), extra: Default::default() };
        let value = PropertyValue::Localized(vec![name("dflt", "Test"), name("THA", "ทดสอบ")]);
        std::sync::Arc::make_mut(&mut font.info).properties.0.push(Property { key: "familyNames".into(), value, extra: Default::default() });
        font
    }

    /// The languages the font has names in come first, then those the list of languages puts at the top.
    #[test]
    fn languages_with_names_come_first() {
        let all = languages(&Tongue::default(), &font(), |name| (name == "Greek").then_some(0));
        let tags: Vec<&str> = all.iter().map(|(tag, _)| *tag).collect();
        assert_eq!(tags.first().copied(), Some("THA"));
        assert_eq!(all.get(1).map(|(_, name)| name.as_str()), Some("Greek"));
        assert!(tags.len() > 50 && !tags.contains(&"ENG"));
    }

    /// The text for all languages in the list of names goes before the plain name in the files, so both change.
    #[test]
    fn the_name_for_all_languages_is_one_name() {
        let font = font();
        let info = &font.info.properties;
        assert_eq!(text_in(info, "familyNames", "THA"), Some("ทดสอบ"));
        assert_eq!(for_all(info, "familyName", "familyNames", "New"), serde_json::json!({ "familyName": "New", "familyNames": "New" }));
        assert_eq!(for_all(&Default::default(), "familyName", "familyNames", "New"), serde_json::json!({ "familyName": "New" }));
    }

    /// A style that is no longer the bold one of another keeps its link while it is the italic one.
    #[test]
    fn a_style_is_the_bold_one_of_another() {
        let mut style = Instance { is_bold: true, ..Instance::default() };
        assert_eq!((Key::Bold.base(&style), Key::Italic.base(&style)), ("Regular", ""));
        assert_eq!(link(Key::Bold, 2, &style, "Light"), json!({ "instances": [2], "isBold": true, "linkStyle": "Light" }));
        assert_eq!(link(Key::Bold, 2, &style, ""), json!({ "instances": [2], "isBold": false, "linkStyle": "" }));
        style.is_italic = true;
        assert_eq!(link(Key::Bold, 2, &style, ""), json!({ "instances": [2], "isBold": false }));
    }
}
