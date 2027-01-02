//! Copy from Other Font: the filters kept in the other open fonts, by font, in a submenu. A click copies one into this font.

use std::sync::Arc;

use egui::Id;
use glyphcraft_kit::engine::cmd::font_view::{FONT_FILTERS, font_filters};
use glyphcraft_kit::menu::{menu_row, submenu};
use glyphcraft_kit::tongue::own;
use glyphcraft_kit::{Cx, Ui, Value, json, plain};
use glyphcraft_widgets::Asked;

pub const LABEL: &str = "Copy from Other Font";

/// A font with the filters at the top of its list, as they are stored.
type Kept = (String, Vec<Value>);

/// What the submenu shows, and the pass it was last shown in.
#[derive(Clone, Default)]
struct Shown {
    fonts: Option<Arc<Vec<Kept>>>,
    pass: u64,
}

fn text<'a>(filter: &'a Value, key: &str) -> &'a str {
    filter.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The submenu. The fonts are asked for each time it opens.
pub fn show(ui: &mut Ui, cx: &Cx<'_>, asked: &Asked) {
    submenu(ui, LABEL, |ui| {
        let id = Id::unique("filters of the other fonts");
        let pass = ui.ctx().cumulative_pass_nr();
        let mut shown: Shown = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        if shown.pass.saturating_add(2) < pass {
            shown.fonts = None;
            let (ctx, own) = (ui.ctx().clone(), cx.doc().map(|doc| doc.id));
            cx.work(move |session, _, _| {
                let others = session.documents().iter().filter(|doc| Some(doc.id) != own);
                let fonts = others.map(|doc| (doc.title.clone(), font_filters(&doc.font).iter().map(|filter| json!(filter)).collect::<Vec<_>>()));
                let fonts: Vec<Kept> = fonts.filter(|(_, filters)| !filters.is_empty()).collect();
                ctx.data_mut(|data| data.get_temp_mut_or_default::<Shown>(id).fonts = Some(Arc::new(fonts)));
                ctx.request_repaint();
                None
            });
        }
        shown.pass = pass;
        ui.data_mut(|data| data.insert_temp(id, shown.clone()));
        let Some(fonts) = shown.fonts else { return };
        if fonts.is_empty() {
            menu_row(ui, "No other open font has filters of its own", false);
        }
        for (at, (title, filters)) in fonts.iter().enumerate() {
            ui.push_id(at, |ui| {
                submenu(ui, own(title), |ui| {
                    if filters.len() > 1 && menu_row(ui, "All Filters", true) {
                        copy(cx, filters.clone());
                        asked.forget();
                    }
                    for filter in filters {
                        if menu_row(ui, own(text(filter, "name")), true) {
                            copy(cx, vec![filter.clone()]);
                            asked.forget();
                        }
                    }
                });
            });
        }
    });
}

/// Adds the filters, a folder with everything in it, to this font as one step of Undo. One whose name is taken gets a number.
fn copy(cx: &Cx<'_>, filters: Vec<Value>) {
    cx.work(move |session, _, _| {
        let mut taken: Vec<String> =
            session.font().map(|font| font_filters(font).iter().map(|own| own.name().to_owned()).collect()).unwrap_or_default();
        let mut steps = Vec::new();
        for filter in &filters {
            let name = text(filter, "name");
            let numbered = (2_u32..).map(|number| format!("{name} {number}"));
            let free = std::iter::once(name.to_owned()).chain(numbered).find(|name| !taken.contains(name))?;
            add(filter, &free, &[FONT_FILTERS.to_owned()], &mut steps);
            taken.push(free);
        }
        match session.execute("command.batch", &json!({ "label": LABEL, "steps": steps })) {
            Ok(_) if filters.len() == 1 => taken.last().map(|name| format!("“{name}” is in this font")),
            Ok(_) => Some(format!("{} filters are in this font", filters.len())),
            Err(e) => Some(plain(&e)),
        }
    });
}

/// The steps that make `filter` in the folder `inside`. Folders are only as deep as the engine lets a font keep them.
fn add(filter: &Value, name: &str, inside: &[String], steps: &mut Vec<Value>) {
    let empty = Value::Null;
    let own = |key: &str| filter.get(key).unwrap_or(&empty);
    let (command, params) = match text(filter, "kind") {
        "folder" => ("fontView.addFilterFolder", json!({ "name": name, "parent": inside })),
        "list" => ("fontView.addListFilter", json!({ "name": name, "folder": inside, "glyphs": own("glyphs") })),
        _ => ("fontView.addSmartFilter", json!({ "name": name, "folder": inside, "rules": own("rules") })),
    };
    steps.push(json!({ "command": command, "params": params }));
    let within: Vec<String> = inside.iter().cloned().chain([name.to_owned()]).collect();
    for child in own("children").as_array().into_iter().flatten() {
        add(child, text(child, "name"), &within, steps);
    }
}
