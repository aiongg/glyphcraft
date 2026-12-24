//! Names: what the family and its styles are called, what menus show of them, and names two files share.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::parts::{self, Field, Stand};
use super::work::Desk;
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::tokens::{Look, bold, font, gap, size};

craft::ui::words! {
    /// The words of the page Names.
    pub struct NamesWords {
        title: "glyphcraftReleaseNames.title" = "Names";
        family: "glyphcraftReleaseNames.family" = "Family name";
        family_about: "glyphcraftReleaseNames.familyAbout" = "What people look for in the font menu. Letters, figures and spaces work everywhere.";
        untitled: "glyphcraftReleaseNames.untitled" = "Untitled";
        styles: "glyphcraftReleaseNames.styles" = "Styles";
        styles_about: "glyphcraftReleaseNames.stylesAbout" = "One font for each. The name stands beside the family name in the menu.";
        style: template "glyphcraftReleaseNames.style" = "Name of {style}";
        menu: template "glyphcraftReleaseNames.menu" = "In menus: {family}, {style}";
        office: template "glyphcraftReleaseNames.office" = "In programs with only four styles: {family}, {style}";
        off: "glyphcraftReleaseNames.off" = "Not exported";
        no_styles: "glyphcraftReleaseNames.noStyles" = "The font has no styles yet, so one file is made of its first drawing.";
        add_styles: "glyphcraftReleaseNames.addStyles" = "Add a style for each drawn weight";
        link: "glyphcraftReleaseNames.link" = "Link Bold and Italic";
        link_about: "glyphcraftReleaseNames.linkAbout" = "Makes the buttons B and I of other programs find the Bold and the Italic.";
        more: "glyphcraftReleaseNames.more" = "More about the styles…";
        shares_file: template "glyphcraftReleaseNames.sharesFile" = "Another style makes a file of the same name: {name}";
        shares_name: template "glyphcraftReleaseNames.sharesName" = "Another style has the same name inside the file: {name}";
        shares_menu: template "glyphcraftReleaseNames.sharesMenu" = "Another style takes the same place in menus: {name}";
        state_open: template "glyphcraftReleaseNames.stateOpen" = "Names to look at: {n}";
        state_unnamed: "glyphcraftReleaseNames.stateUnnamed" = "The family has no name yet";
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

pub fn page(ui: &mut Ui, cx: &mut PlaceCx<'_>, names: Option<&[Named]>) {
    let words = Env::of(ui).words::<NamesWords>();
    parts::page(ui, words.title.as_str(), |ui| {
        let family = cx.view.doc.font.family_name.clone();
        let shown = Field {
            key: "family",
            title: words.family.as_str(),
            about: words.family_about.as_str(),
            text: &family,
            placeholder: words.untitled.as_str(),
        };
        if let Some(name) = parts::field(ui, cx.slot, &shown) {
            cx.run("font.info.set", json!({ "values": { "familyName": name.trim() } }));
        }
        parts::head(ui, words.styles.as_str());
        if cx.view.doc.font.instances.is_empty() {
            parts::note(ui, words.no_styles.as_str());
            ui.add_space(gap::S);
            if kit::button(ui, words.add_styles.as_str(), false, true).clicked() {
                cx.run("font.instance.addForEachMaster", json!({}));
            }
            return;
        }
        parts::note(ui, words.styles_about.as_str());
        ui.add_space(gap::S);
        styles(ui, cx, names.unwrap_or_default(), &words);
        ui.add_space(gap::L);
        parts::beside(ui, "links", |ui| {
            if kit::button(ui, words.link.as_str(), false, true).clicked() {
                cx.run("font.instance.syncStyleLinking", json!({}));
            }
            if kit::button(ui, words.more.as_str(), false, true).clicked() {
                cx.fire(CommandRef::with_params("font.info", json!({ "tab": "exports" })));
            }
        });
        ui.add_space(gap::XS);
        parts::note(ui, words.link_about.as_str());
    });
}

/// A row for every style: its name to type over, and what menus show of it.
fn styles(ui: &mut Ui, cx: &mut PlaceCx<'_>, names: &[Named], words: &NamesWords) {
    let look = Look::of(ui);
    let doc = std::rc::Rc::clone(&cx.view.doc);
    for (index, style) in doc.font.instances.iter().enumerate().take(STYLES) {
        let row = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
        if !ui.is_rect_visible(row) {
            continue;
        }
        let wide = (row.width() * 0.36).min(240.0);
        let place = Rect::from_min_size(row.min + vec2(0.0, gap::S), vec2(wide, size::control()));
        let title = words.style.fill(&[("style", style.name.as_str())]);
        let typed = kit::typed(ui, place, cx.slot.with(("release.style", index)), &title, &style.name, "", false);
        if let Some(name) = typed.entered {
            cx.run("font.instance.set", json!({ "instances": [index], "styleName": name.trim() }));
        }
        let x = place.right() + gap::L;
        let width = row.right() - x;
        let (first, second) = (row.top() + gap::S + 7.0, row.top() + gap::S + 24.0);
        if !style.exports {
            kit::lay_line(ui, pos2(x, first), words.off.as_str(), font(size::SMALL), look.quiet, width);
            continue;
        }
        let Some(named) = names.iter().find(|n| n.index == index) else { continue };
        let menu = words.menu.fill(&[("family", named.menu.0.as_str()), ("style", named.menu.1.as_str())]);
        kit::lay_line(ui, pos2(x, first), &menu, font(size::SMALL), look.text, width);
        let fault = named.error.clone().or_else(|| {
            let (field, name) = named.shares.first()?;
            let words = match field.as_str() {
                "fileName" => &words.shares_file,
                "postscriptName" => &words.shares_name,
                _ => &words.shares_menu,
            };
            Some(words.fill(&[("name", name.as_str())]))
        });
        if let Some(fault) = fault {
            kit::lay_line(ui, pos2(x, second), &fault, bold(size::SMALL), look.warn, width);
        } else if named.menu != named.office && !named.whole {
            let office = words.office.fill(&[("family", named.office.0.as_str()), ("style", named.office.1.as_str())]);
            kit::lay_line(ui, pos2(x, second), &office, font(size::SMALL), look.quiet, width);
        }
    }
}
