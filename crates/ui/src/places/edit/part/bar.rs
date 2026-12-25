//! The bar at the top of the canvas while a glyph is open inside the held letter: its name, how many glyphs use it, which all
//! change with it and show in Glyphs by a click on the number, and the way back.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Galley, Layout, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::Font;

use super::PartView;
use crate::places::PlaceCx;
use crate::places::edit::Edit;
use crate::places::glyphs::menu::users_of;
use crate::places::kit::panel::{Button, IconButton};
use crate::places::kit::text::lay_in;
use crate::places::kit::way::Way;
use crate::places::kit::{self, Icon};
use crate::places::properties::p02_glyph::Way as Goes;
use crate::places::tokens::{Look, bold, gap, part};

craft::ui::words! {
    /// The words of the bar over a glyph that is open inside a letter.
    pub struct OpenPartWords {
        /// On the button that shows the glyphs that use the one that is open.
        in_glyphs: count "glyphcraftEditPart.inGlyphs" = "In {n} glyph" | "In {n} glyphs";
        /// Goes back to the letter, or to the glyph the open one is in.
        close: "glyphcraftEditPart.close" = "Close";
    }
}

/// How many glyphs use one, with the font and the name they were counted for.
pub(super) type Users = (Arc<Font>, Arc<str>, usize);

impl PartView {
    /// How many glyphs have `name` as a component or attached to their outline. During a change it stays: it reads every glyph of the font.
    fn count(&mut self, name: &Arc<str>, cx: &PlaceCx<'_>) -> usize {
        let font = &cx.view.doc.font;
        let kept = self.users.as_ref().filter(|(of, for_name, _)| for_name == name && (Arc::ptr_eq(of, font) || cx.changing()));
        if let Some((.., count)) = kept {
            return *count;
        }
        let count = users_of(font, &[&**name]).len();
        self.users = Some((Arc::clone(font), Arc::clone(name), count));
        count
    }
}

/// How far down from the upper edge of the canvas the bar reaches.
pub(super) fn reach() -> f32 {
    gap::S + part::head()
}

/// The bar with what is written in it.
struct Laid {
    bar: Rect,
    title: Arc<Galley>,
    /// The words of the button, and how wide it is.
    count: String,
    wide: f32,
}

impl Edit {
    fn lay_bar(&mut self, ui: &Ui, name: &Arc<str>, cx: &PlaceCx<'_>) -> Laid {
        let count = self.canvas.part_view.count(name, cx);
        let count = Env::of(ui).words::<OpenPartWords>().in_glyphs.text(count as u64, &cx.app.tongue.count(count));
        let (desk, wide) = (self.canvas.desk().shrink(gap::S), Button::new(&count).width(ui));
        let beside = part::SIDE + part::M + wide + part::XS + part::slot() + part::S;
        let title = lay_in(ui.painter(), name, bold(part::TEXT), Look::of(ui).text, desk.width() - beside);
        let room = vec2(title.size().x + beside, part::head());
        let bar = Rect::from_min_size(pos2(desk.center().x - room.x / 2.0, desk.top()), room);
        Laid { bar, title, count, wide }
    }

    /// Finds the place of the bar for this pass, before the controls of the lines show: they leave it free ([`Canvas::bar_place`]).
    /// `hidden` while Space shows the letters alone.
    pub(in crate::places::edit) fn find_part_bar(&mut self, ui: &Ui, hidden: bool, cx: &PlaceCx<'_>) {
        let time = ui.input(|i| i.time);
        self.canvas.part_view.closed = self.canvas.part_view.closed.filter(|(_, until)| time <= *until);
        let name = self.canvas.open_name().filter(|_| !hidden).cloned();
        self.canvas.part_view.bar = name.map(|name| self.lay_bar(ui, &name, cx).bar);
    }

    /// The bar, where [`Edit::find_part_bar`] found its place.
    pub(in crate::places::edit) fn part_bar(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let time = ui.input(|i| i.time);
        // What was pressed at a line in this pass can have closed what was open.
        let open = self.canvas.part_view.bar.zip(self.canvas.open_name().cloned());
        self.canvas.part_view.bar = open.as_ref().map(|(bar, _)| *bar);
        let Some(place) = self.canvas.bar_place() else { return };
        // A press on it is not one on the canvas under it.
        self.canvas.labelled.push(place);
        let cover = ui.interact(place, cx.slot.with("open part"), Sense::click_and_drag());
        let closed = self.canvas.part_view.closed;
        if let Some((_, until)) = closed {
            // The controls of the lines come back when its place is free again.
            ui.ctx().request_repaint_after(Duration::try_from_secs_f64(until - time + 0.01).unwrap_or_default());
        }
        let Some((bar, name)) = open else { return };
        let (look, words) = (Look::of(ui), Env::of(ui).words::<OpenPartWords>());
        let Laid { title, count, wide, .. } = self.lay_bar(ui, &name, cx);
        let number = Button::new(&count);
        cover.widget_info(|| WidgetInfo::labeled(Role::Label, true, &*name));
        ui.painter().rect(bar, look.radius, look.pane, look.control_edge(false), StrokeKind::Inside);

        let way = Way::of(bar);
        let left = bar.left() + part::SIDE;
        let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(left, bar.center().y), title.size())).min;
        let from = left + title.size().x + part::M;
        ui.painter().galley(at, title, look.text);
        let place = |x: f32, wide: f32| {
            let (top, bottom) = (bar.center().y - part::slot() / 2.0, bar.center().y + part::slot() / 2.0);
            way.rect(Rect::from_min_max(pos2(x, top), pos2(x + wide, bottom)))
        };
        let (shows, closes) = kit::part(ui, bar, (cx.slot, "open part"), Layout::left_to_right(Align::Center), |ui| {
            let shows = number.show(ui, place(from, wide)).clicked();
            let close = IconButton::new(Icon::Close, words.close.as_str()).key("Esc");
            (shows, close.show(ui, place(from + wide + part::XS, part::slot())).clicked())
        });
        // A second click right after the one that closed a level is not meant for this one.
        if closed.is_some() {
            return;
        }
        if closes {
            self.canvas.close_part(cx);
            self.canvas.part_view.closed = Some((bar, time + ui.ctx().options(|o| o.input_options.max_double_click_delay)));
            ui.ctx().request_repaint();
        } else if shows {
            Goes::users(&Rc::clone(&cx.view.doc), &name).go(None, cx);
        }
    }
}
