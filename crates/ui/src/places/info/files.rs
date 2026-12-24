//! The page Files: every style with the check that makes it a file, what menus show of it, and the names in its file.

use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Ui, pos2, vec2};
use serde_json::json;

use super::InfoWords;
use crate::places::release::files::exports_check;
use crate::places::release::names::{self, NamesWords};
use crate::places::release::{self, Pages, parts};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset, kit};

craft::ui::words! {
    /// The words of the page Files.
    pub struct FilesPageWords {
        names_of: template "glyphcraftInfoFiles.namesOf" = "Names in the file: {style}";
        write: "glyphcraftInfoFiles.write" = "Write files…";
    }
}

const ROW: f32 = 46.0;

/// What the page remembers.
#[derive(Default)]
pub struct Files {
    /// The style whose names in the file show.
    open: Option<usize>,
}

impl Files {
    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, pages: &Pages) {
        let env = Env::of(ui);
        let (words, called) = (env.words::<FilesPageWords>(), env.words::<NamesWords>());
        let title = env.words::<InfoWords>().files.clone();
        parts::page(ui, title.as_str(), |ui| {
            let look = Look::of(ui);
            let doc = std::rc::Rc::clone(&cx.view.doc);
            ui.add_space(gap::S);
            if doc.font.instances.is_empty() {
                parts::note(ui, called.no_styles.as_str());
            }
            let aside = size::icon_button() + gap::S;
            for (index, style) in doc.font.instances.iter().enumerate() {
                let rect = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
                let named = pages.named().unwrap_or_default().iter().find(|named| named.index == index);
                if ui.is_rect_visible(rect) {
                    let check = Rect::from_min_size(rect.min, vec2(size::icon_button(), rect.height()));
                    kit::part(ui, check, ("check", index), Layout::left_to_right(Align::Center), |ui| exports_check(ui, cx, index));
                    let rest = Rect::from_min_max(pos2(rect.left() + aside, rect.top()), rect.max);
                    let on = self.open == Some(index);
                    let name = words.names_of.fill(&[("style", style.name.as_str())]);
                    let response = kit::press_on(ui, rest, ui.scope_id().with(("style", index)), &name, named.is_some(), on);
                    if on || response.hovered() {
                        ui.painter().rect_filled(rest, look.radius, if on { look.soft } else { look.hover });
                    }
                    kit::controls::focus_ring(ui, &response, rest, look);
                    let inside = rest.shrink2(vec2(gap::S, 0.0));
                    let (first, second) = (rest.center().y - 9.0, rest.center().y + 9.0);
                    let ink = if style.exports { look.text } else { look.quiet };
                    kit::lay_line(ui, pos2(inside.left(), first), &style.name, bold(size::TEXT), ink, inside.width());
                    if let Some(named) = named {
                        let fault = names::fault(named, &called);
                        let ink = if fault.is_some() { look.warn } else { look.quiet };
                        let under = fault.unwrap_or_else(|| called.menu.fill(&[("family", named.menu.0.as_str()), ("style", named.menu.1.as_str())]));
                        kit::lay_line(ui, pos2(inside.left(), second), &under, font(size::SMALL), ink, inside.width());
                    }
                    if response.clicked() {
                        self.open = (!on).then_some(index);
                    }
                }
                if let Some(named) = named.filter(|named| self.open == Some(index) && named.error.is_none()) {
                    inset(ui, aside + gap::S, |ui| names::record(ui, cx, named, &called));
                }
            }
            ui.add_space(gap::L);
            if kit::button(ui, words.write.as_str(), false, true).clicked() {
                cx.go(release::DEF.id, json!({ "page": "files" }));
            }
        });
    }
}
