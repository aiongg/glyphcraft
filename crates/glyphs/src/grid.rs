//! The cells: the drawing and the name of each glyph. Only the cells that are seen are drawn.

use egui::{Align2, FontId, Rect, ScrollArea, Sense, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::Glyph;
use glyphcraft_kit::{Cx, Front, Look, Ui, View, gap, size};

use crate::Glyphs;

const NAME: f32 = 18.0;

impl Glyphs {
    pub(crate) fn grid(&mut self, ui: &mut Ui, page: Rect, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let Some(master) = cx.master() else { return };
        let names = if self.details { NAME * 2.0 } else { NAME };
        let page = page.shrink2(vec2(gap::S, 0.0));
        let columns = ((page.width() - gap::S) / self.side).floor().max(1.0) as usize;
        // The cells share what is left of the row, so that the grid ends at the edge.
        let cell = vec2((page.width() - gap::S) / columns as f32, self.side + names);
        let rows = doc.font.glyphs.len().div_ceil(columns);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(page).id_salt("grid"));
        inner.spacing_mut().item_spacing = egui::Vec2::ZERO;
        ScrollArea::vertical().auto_shrink(false).show_rows(&mut inner, cell.y, rows, |ui, seen| {
            for row in seen {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), cell.y), Sense::hover());
                for column in 0..columns {
                    let Some(at) = row.checked_mul(columns).and_then(|first| first.checked_add(column)) else { break };
                    let Some(glyph) = doc.font.glyphs.iter().nth(at) else { break };
                    let own = Rect::from_min_size(pos2(line.left() + column as f32 * cell.x, line.top()), cell);
                    self.cell(ui, own, names, glyph, doc, master, cx);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(&mut self, ui: &mut Ui, rect: Rect, names: f32, glyph: &Glyph, doc: &DocState, master: &str, cx: &Cx<'_>) {
        let look = Look::of(ui);
        let chosen = cx.stand.picked.contains(&glyph.name);
        let response = ui.interact(rect, ui.scope_id().with(&glyph.name), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, &glyph.name));
        let inner = rect.shrink(2.0);
        if chosen {
            ui.painter().rect_filled(inner, size::RADIUS, look.soft);
        } else if response.hovered() {
            ui.painter().rect_filled(inner, size::RADIUS, look.hover);
        }
        let (drawing, below) = inner.split_top_bottom_at_y(inner.bottom() - names);
        let empty = cx.letters.outline(doc, &glyph.name, master).is_none_or(|path| path.elements().is_empty());
        let character = glyph.unicodes.first().and_then(|code| char::from_u32(*code)).filter(|c| !c.is_control() && !c.is_whitespace());
        if let Some(character) = character.filter(|_| empty) {
            let font = FontId::proportional(drawing.height() * 0.6);
            ui.painter().text(drawing.center(), Align2::CENTER_CENTER, character, font, look.line);
        } else {
            cx.letters.paint_in(ui.painter(), doc, &glyph.name, master, drawing.shrink(3.0), look.ink);
        }
        let small = FontId::proportional(size::SMALL);
        let (name, more) = below.split_top_bottom_at_y(below.top() + NAME.min(below.height()));
        words_in(ui, name.shrink2(vec2(3.0, 0.0)), &glyph.name, small.clone(), if chosen { look.text } else { look.quiet }, Align2::CENTER_CENTER);
        if self.details
            && let Some(code) = glyph.unicodes.first()
        {
            words_in(ui, more, &format!("{code:04X}"), small, look.quiet, Align2::CENTER_CENTER);
        }
        if response.double_clicked() {
            open(glyph.name.clone(), cx);
        } else if response.clicked() {
            self.choose(ui, glyph.name.clone(), doc, cx);
        }
    }

    /// A click selects one glyph; with ⌘ it adds or takes away, with ⇧ it selects up to it.
    fn choose(&mut self, ui: &Ui, name: String, doc: &DocState, cx: &Cx<'_>) {
        let keys = ui.input(|input| input.modifiers);
        let place = |name: &str| doc.font.glyphs.iter().position(|glyph| glyph.name == name);
        if keys.shift
            && let Some((from, to)) = self.last.as_deref().and_then(place).zip(place(&name))
        {
            let many = from.abs_diff(to).saturating_add(1);
            let names: Vec<String> = doc.font.glyphs.iter().skip(from.min(to)).take(many).map(|glyph| glyph.name.clone()).collect();
            cx.desk(move |_, stand| stand.picked.extend(names));
            return;
        }
        self.last = Some(name.clone());
        cx.desk(move |_, stand| {
            if !keys.command {
                stand.picked.clear();
                stand.picked.insert(name);
            } else if !stand.picked.remove(&name) {
                stand.picked.insert(name);
            }
        });
    }
}

/// Opens the glyph, or all that are selected when it is one of them. One letter stands large, several in one line.
fn open(name: String, cx: &Cx<'_>) {
    let picked = &cx.stand.picked;
    let names: Vec<String> = match cx.font() {
        Some(font) if picked.len() > 1 && picked.contains(&name) => {
            font.glyphs.iter().map(|glyph| &glyph.name).filter(|name| picked.contains(*name)).cloned().collect()
        }
        _ => vec![name],
    };
    let master = cx.master().map(str::to_owned);
    cx.desk(move |desk, stand| {
        let before = desk.tabs().len();
        let Some(id) = desk.open(&names) else { return };
        stand.front = Front::Tab(id);
        if desk.tabs().len() == before {
            return;
        }
        if let Some(tab) = desk.tab_mut(id) {
            if let Some(line) = tab.line_mut(0) {
                line.master = master;
            }
            tab.go(if names.len() == 1 { View::Letter } else { View::Line });
        }
    });
}
