//! Names: what the family and its styles are called, in every language, what menus show of them, names two files share,
//! and the names inside a file.

use std::rc::Rc;

use craft::ui::contract::{Bind, Entry, Props as _, Show as _, Sizing};
use craft::ui::pickers::Select;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::{DEFAULT_LANGUAGE, Font, LANGUAGES, Properties, PropertyValue};
use serde_json::{Value, json};

use super::parts::{self, Field, Fields, Stand};
use super::work::Desk;
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::tokens::{Look, bold, font, gap, size};

craft::ui::words! {
    /// The words of the page Names.
    pub struct NamesWords {
        title: "glyphcraftReleaseNames.title" = "Names";
        language: "glyphcraftReleaseNames.language" = "Language";
        every_language: "glyphcraftReleaseNames.everyLanguage" = "All languages";
        family: "glyphcraftReleaseNames.family" = "Family name";
        untitled: "glyphcraftReleaseNames.untitled" = "Untitled";
        styles: "glyphcraftReleaseNames.styles" = "Styles";
        style: template "glyphcraftReleaseNames.style" = "Name of {style}";
        bold: template "glyphcraftReleaseNames.bold" = "Bold button: {style}";
        italic: template "glyphcraftReleaseNames.italic" = "Italic button: {style}";
        /// On the two buttons.
        b: "glyphcraftReleaseNames.b" = "B";
        i: "glyphcraftReleaseNames.i" = "I";
        menu: template "glyphcraftReleaseNames.menu" = "Menu: {family}, {style}";
        office: template "glyphcraftReleaseNames.office" = "Four-style menu: {family}, {style}";
        off: "glyphcraftReleaseNames.off" = "Not exported";
        no_styles: "glyphcraftReleaseNames.noStyles" = "No styles";
        add_styles: "glyphcraftReleaseNames.addStyles" = "Add a style for each drawn weight";
        link: "glyphcraftReleaseNames.link" = "Link Bold and Italic";
        more: "glyphcraftReleaseNames.more" = "More…";
        in_file: "glyphcraftReleaseNames.inFile" = "Names in the file";
        file: "glyphcraftReleaseNames.file" = "File";
        full: "glyphcraftReleaseNames.full" = "Full name";
        inside: "glyphcraftReleaseNames.inside" = "PostScript name";
        version_text: "glyphcraftReleaseNames.versionText" = "Version text";
        unique: "glyphcraftReleaseNames.unique" = "Unique name";
        shares_file: template "glyphcraftReleaseNames.sharesFile" = "Same file name: {name}";
        shares_name: template "glyphcraftReleaseNames.sharesName" = "Same PostScript name: {name}";
        shares_menu: template "glyphcraftReleaseNames.sharesMenu" = "Same place in menus: {name}";
        state_open: template "glyphcraftReleaseNames.stateOpen" = "Names to look at: {n}";
        state_unnamed: "glyphcraftReleaseNames.stateUnnamed" = "No family name";
    }
}

/// Most styles whose names are shown.
const STYLES: usize = 400;
const ROW: f32 = 58.0;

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

/// How the names stand, and the words for it.
pub fn stand(cx: &PlaceCx<'_>, names: Option<&[Named]>, words: &NamesWords) -> (String, Stand) {
    let family = &cx.view.doc.font.family_name;
    if family.trim().is_empty() || family.starts_with("Untitled") {
        return (words.state_unnamed.as_str().to_string(), Stand::Open);
    }
    let open = names.unwrap_or_default().iter().filter(|n| !n.shares.is_empty() || n.error.is_some()).count();
    if open > 0 {
        return (words.state_open.fill(&[("n", open.to_string().as_str())]), Stand::Open);
    }
    (family.clone(), if names.is_some() { Stand::Done } else { Stand::Unknown })
}

/// What the page remembers.
#[derive(Default)]
pub struct Shown {
    /// The language whose names show, by its tag in the font; `None` for the names every language gets.
    language: Option<String>,
    /// The style whose names in the file show.
    file: usize,
}

/// The text of the property `key` in the language `tag`.
fn text_in<'a>(properties: &'a Properties, key: &str, tag: &str) -> Option<&'a str> {
    match &properties.get(key)?.value {
        PropertyValue::Localized(all) => all.iter().find(|l| l.language == tag).map(|l| l.value.as_str()),
        PropertyValue::Single(text) => (tag == DEFAULT_LANGUAGE).then_some(text.as_str()),
    }
}

/// The languages names can be given in, by their tags: those the font has names in first, then the ones most people use,
/// then the others by name.
fn languages(font: &Font, usual: impl Fn(&str) -> Option<usize>) -> Vec<(&'static str, String)> {
    let lists = std::iter::once(&font.info.properties).chain(font.instances.iter().map(|i| &i.properties));
    let mut held: Vec<&str> = Vec::new();
    for property in lists.flat_map(|p| &p.0) {
        if let PropertyValue::Localized(all) = &property.value {
            held.extend(all.iter().map(|l| l.language.as_str()));
        }
    }
    // English is what every language gets.
    let tags = LANGUAGES.iter().map(|(tag, _)| *tag).filter(|tag| *tag != "ENG");
    let mut out: Vec<(&'static str, String)> = tags.map(|tag| (tag, glyphcraft_engine::language_name(tag).unwrap_or(tag).to_string())).collect();
    out.sort_by_cached_key(|(tag, name)| (!held.contains(tag), usual(name).unwrap_or(usize::MAX), name.clone()));
    out
}

/// The switch between the languages.
fn language(ui: &mut Ui, cx: &mut PlaceCx<'_>, shown: &mut Shown, words: &NamesWords) {
    let list = cx.language_list();
    let rect = parts::named(ui, words.language.as_str(), size::control());
    let mut entries = vec![Entry::new(DEFAULT_LANGUAGE.to_string(), words.every_language.clone())];
    let all = languages(&cx.view.doc.font, |name| list.usual_name(name));
    entries.extend(all.into_iter().map(|(tag, name)| Entry::new(tag.to_string(), name)));
    let now = shown.language.clone().unwrap_or_else(|| DEFAULT_LANGUAGE.to_string());
    let rect = Rect::from_min_size(rect.min, vec2(rect.width().min(240.0), rect.height()));
    let picked = kit::part(ui, rect, "language", Layout::left_to_right(Align::Center), |ui| {
        let select = Select::new(words.language.clone(), Bind::given(now), &entries).searchable().sizing(Sizing::FillWidth);
        select.show(ui).events.committed().cloned()
    });
    if let Some(tag) = picked {
        shown.language = (tag != DEFAULT_LANGUAGE).then_some(tag);
    }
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
    parts::page(ui, words.title.as_str(), |ui| {
        ui.add_space(gap::S);
        language(ui, cx, shown, &words);
        let doc = Rc::clone(&cx.view.doc);
        let family = doc.font.family_name.as_str();
        let info = &doc.font.info.properties;
        let field = |text, placeholder| Field { key: "familyName", title: words.family.as_str(), text, placeholder };
        match shown.language.clone() {
            Some(tag) => {
                let now = text_in(info, "familyNames", &tag).unwrap_or_default();
                if let Some(name) = parts::field(ui, cx, fields, &field(now, family)) {
                    set_in(fields, cx, "familyName", ("familyNames", &tag), None, &name);
                }
            }
            None => {
                if let Some(name) = parts::field(ui, cx, fields, &field(family, words.untitled.as_str())) {
                    let values = for_all(info, "familyName", "familyNames", name.trim());
                    fields.run(cx, "familyName", "font.info.set", json!({ "values": values }));
                }
            }
        }
        parts::head(ui, words.styles.as_str());
        if doc.font.instances.is_empty() {
            parts::note(ui, words.no_styles.as_str());
            ui.add_space(gap::S);
            if kit::button(ui, words.add_styles.as_str(), false, true).clicked() {
                cx.run("font.instance.addForEachMaster", json!({}));
            }
            return;
        }
        styles(ui, cx, shown.language.as_deref(), fields, names.unwrap_or_default(), &words);
        ui.add_space(gap::M);
        parts::beside(ui, "links", |ui| {
            if kit::button(ui, words.link.as_str(), false, true).clicked() {
                cx.run("font.instance.syncStyleLinking", json!({}));
            }
            if kit::button(ui, words.more.as_str(), false, true).clicked() {
                cx.fire(CommandRef::with_params("font.info", json!({ "page": "more", "scope": "instance" })));
            }
        });
        in_file(ui, cx, shown, names.unwrap_or_default(), &words);
    });
}

/// The names inside the file of a style. A press on one leads to where it is set by hand.
fn in_file(ui: &mut Ui, cx: &mut PlaceCx<'_>, shown: &mut Shown, names: &[Named], words: &NamesWords) {
    let known: Vec<&Named> = names.iter().filter(|n| n.error.is_none()).collect();
    let Some(first) = known.first() else { return };
    let named = known.iter().find(|n| n.index == shown.file).unwrap_or(first);
    cx.folded_section(ui, "names in the file", words.in_file.as_str(), |ui, cx| {
        let entries: Vec<Entry<usize>> = known.iter().map(|n| Entry::new(n.index, n.full.clone())).collect();
        if let Some(index) = kit::pick(ui, words.file.as_str(), &named.index, &entries, ui.available_width().min(260.0)) {
            shown.file = index;
        }
        record(ui, cx, named, words);
    });
}

/// The names `named` holds, each of which one presses to set it by hand.
pub fn record(ui: &mut Ui, cx: &mut PlaceCx<'_>, named: &Named, words: &NamesWords) {
    let rows = [
        (&words.full, &named.full, "postscriptFullNames"),
        (&words.inside, &named.postscript, "postscriptFontName"),
        (&words.version_text, &named.version, "versionString"),
        (&words.unique, &named.unique, "uniqueID"),
    ];
    for (name, value, key) in rows {
        if parts::computed(ui, name.as_str(), value).clicked() {
            let at = json!({ "page": "more", "scope": "instance", "target": named.index, "key": key });
            cx.fire(CommandRef::with_params("font.info", at));
        }
    }
}

/// What is wrong with the names of a file, in a few words.
pub fn fault(named: &Named, words: &NamesWords) -> Option<String> {
    named.error.clone().or_else(|| {
        let (field, name) = named.shares.first()?;
        let words = match field.as_str() {
            "fileName" => &words.shares_file,
            "postscriptName" => &words.shares_name,
            _ => &words.shares_menu,
        };
        Some(words.fill(&[("name", name.as_str())]))
    })
}

/// A button with one letter that is on or off.
fn letter(ui: &mut Ui, at: Rect, id: (&'static str, usize), letter: &str, name: &str, on: bool) -> bool {
    let look = Look::of(ui);
    let response = kit::press_on(ui, at, ui.scope_id().with(id), name, true, on);
    if on || response.hovered() {
        ui.painter().rect_filled(at, look.radius, if on { look.soft } else { look.hover });
    }
    kit::controls::focus_ring(ui, &response, at, look);
    kit::say(ui, at.center(), egui::Align2::CENTER_CENTER, letter, bold(size::TEXT), if on { look.hold } else { look.quiet });
    response.on_hover_text(name).clicked()
}

/// A row for every style: its name to type over, the buttons it answers to, and what menus show of it.
fn styles(ui: &mut Ui, cx: &mut PlaceCx<'_>, language: Option<&str>, fields: &mut Fields, names: &[Named], words: &NamesWords) {
    let look = Look::of(ui);
    let doc = Rc::clone(&cx.view.doc);
    for (index, style) in doc.font.instances.iter().enumerate().take(STYLES) {
        let row = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
        if !ui.is_rect_visible(row) {
            continue;
        }
        let wide = (row.width() * 0.36).min(240.0);
        let place = Rect::from_min_size(row.min + vec2(0.0, gap::S), vec2(wide, size::control()));
        let title = words.style.fill(&[("style", style.name.as_str())]);
        let id = cx.slot.with((cx.place, "style", index));
        let key = format!("style {index}");
        match language {
            Some(tag) => {
                let now = text_in(&style.properties, "styleNames", tag).unwrap_or_default();
                if let Some(name) = kit::typed(ui, place, id, &title, now, &style.name, false).entered {
                    set_in(fields, cx, &key, ("styleNames", tag), Some(index), &name);
                }
            }
            None => {
                if let Some(name) = kit::typed(ui, place, id, &title, &style.name, "", false).entered {
                    let values = for_all(&style.properties, "name", "styleNames", name.trim());
                    fields.run(cx, &key, "font.info.set", json!({ "scope": "instance", "targets": [index], "values": values }));
                }
            }
        }
        let mut x = place.right() + gap::S;
        let buttons = [("isBold", &words.b, &words.bold, style.is_bold), ("isItalic", &words.i, &words.italic, style.is_italic)];
        for (flag, mark, name, on) in buttons {
            let at = Rect::from_min_size(pos2(x, place.top()), vec2(size::control(), size::control()));
            x = at.right() + gap::XS;
            if letter(ui, at, (flag, index), mark.as_str(), &name.fill(&[("style", style.name.as_str())]), on) {
                let mut params = json!({ "instances": [index] });
                if let Some(o) = params.as_object_mut() {
                    o.insert(flag.to_string(), json!(!on));
                }
                fields.run(cx, &key, "font.instance.set", params);
            }
        }
        x += gap::S;
        let width = row.right() - x;
        let (first, second) = (row.top() + gap::S + 7.0, row.top() + gap::S + 24.0);
        if !style.exports {
            kit::lay_line(ui, pos2(x, first), words.off.as_str(), font(size::SMALL), look.quiet, width);
        } else if let Some(named) = names.iter().find(|n| n.index == index) {
            let menu = words.menu.fill(&[("family", named.menu.0.as_str()), ("style", named.menu.1.as_str())]);
            kit::lay_line(ui, pos2(x, first), &menu, font(size::SMALL), look.text, width);
            if let Some(fault) = fault(named, words) {
                kit::lay_line(ui, pos2(x, second), &fault, bold(size::SMALL), look.warn, width);
            } else if named.menu != named.office && !named.whole {
                let office = words.office.fill(&[("family", named.office.0.as_str()), ("style", named.office.1.as_str())]);
                kit::lay_line(ui, pos2(x, second), &office, font(size::SMALL), look.quiet, width);
            }
        }
        fields.fault(ui, &key);
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Font, Localized, Property, PropertyValue};

    use super::{for_all, languages, text_in};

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
        let all = languages(&font(), |name| (name == "Greek").then_some(0));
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
}
