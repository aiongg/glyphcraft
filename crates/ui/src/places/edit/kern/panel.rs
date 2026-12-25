//! The panel Kerning: its three tabs, the rows behind its three dots, and the bottom row of a tab. It works with any tool.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Ui, pos2};
use serde_json::json;

use super::super::Canvas;
use super::super::frame::panels::{PAIRS, TABLE};
use super::group::{from_font, shapes, tab as groups_tab};
use super::pairs::Which;
use super::tidy::{Clean, Part, Take};
use super::values::Pair;
use super::{Kern, KernToolWords};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::kit::panel::{self, MenuRow, Segment};
use crate::places::kit::way;
use crate::places::shared::cell;
use crate::places::shared::ink::Ink;
use crate::places::shared::line::{Line, Side, Stage};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, part};

craft::ui::words! {
    /// The words of the panel's menu that no part of the tool has.
    pub struct KernPanelWords {
        table: "glyphcraftKernPanel.table" = "Kerning Table…";
    }
}

/// The tabs of the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Pairs,
    Groups,
    Collisions,
}

/// The rows behind the three dots.
pub fn rows(ui: &Ui) -> Vec<MenuRow> {
    let env = Env::of(ui);
    let (words, own) = (env.words::<KernToolWords>(), env.words::<KernPanelWords>());
    vec![
        MenuRow::new("auto", words.kern_auto.as_str()),
        MenuRow::new("clean", words.clean.as_str()),
        MenuRow::new("small", words.remove_small.as_str()),
        MenuRow::new("compress", words.compress.as_str()),
        MenuRow::Line,
        MenuRow::new("take", words.take.as_str()),
        MenuRow::new("list", words.open_list.as_str()),
        MenuRow::new("shapes", words.shape_groups.as_str()),
        MenuRow::new("copy", words.copy_groups.as_str()),
        MenuRow::Line,
        MenuRow::new("table", own.table.as_str()),
    ]
}

/// The room of `ui` in two: what stands over the bottom row, and the bottom row, whose ground and line are drawn.
pub(super) fn over_foot(ui: &Ui) -> (Rect, Rect) {
    let all = ui.available_rect_before_wrap();
    let line = (all.bottom() - part::foot()).max(all.top());
    let look = Look::of(ui);
    ui.painter().rect_filled(Rect::from_min_max(pos2(all.left(), line), all.max), 0.0, look.pane);
    ui.painter().hline(all.x_range(), line + 0.5, look.rule());
    (Rect::from_min_max(all.min, pos2(all.right(), line)), Rect::from_min_max(pos2(all.left(), line + 1.0), all.max))
}

/// Draws `add` in `rect`, from the top down.
pub(super) fn room<R>(ui: &mut Ui, rect: Rect, name: &'static str, add: impl FnOnce(&mut Ui) -> R) -> R {
    kit::part(ui, rect, name, Layout::top_down(Align::Min), add)
}

/// The two letters of `pair` in `rect`, `size` points to the em or as much smaller as it takes, where one begins to read or
/// in the middle. The left letter stands at the left in every language.
pub(super) fn draw_pair(ui: &Ui, view: &View, ink: &Ink, pair: &Pair, (rect, size, middle): (Rect, f32, bool), colour: egui::Color32) {
    let line = Line::of(view, &[&pair.0, &pair.1]);
    let scale = (size / view.em() as f32).min(rect.width() / (line.width as f32).max(1.0));
    let left = if middle {
        rect.center().x - line.width as f32 * scale / 2.0
    } else if way::from_right() {
        rect.right() - line.width as f32 * scale
    } else {
        rect.left()
    };
    let clip = ui.painter().with_clip_rect(rect.expand2(egui::vec2(part::XS, 0.0)).intersect(ui.clip_rect()));
    let stage = Stage { origin: pos2(left, rect.center().y + view.em() as f32 * scale * 0.35), scale };
    cell::line(&clip, Look::of(ui), view, ink, &line, stage, colour);
}

impl Kern {
    pub fn panel(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        self.seen.follow(&cx.view.doc.font);
        if let Some(row) = self.picked.take() {
            self.menu_row(row, cx, &words);
        }
        let all = ui.available_rect_before_wrap();
        let tabs = Rect::from_min_size(all.min, egui::vec2(all.width(), part::M + part::field()));
        room(ui, tabs, "kern.tabs", |ui| {
            ui.add_space(part::M);
            let line = panel::one(ui).shrink2(egui::vec2(part::SIDE, 0.0));
            let tabs = [
                Segment::words(Tab::Pairs, words.pairs.as_str()),
                Segment::words(Tab::Groups, words.groups_tab.as_str()).key("G"),
                Segment::words(Tab::Collisions, words.collisions.as_str()).key("A"),
            ];
            if let Some(tab) = panel::segments(ui, line, Some(self.tab), &tabs) {
                self.finish(cx);
                self.tab = tab;
            }
        });
        if self.tab != Tab::Groups {
            self.close_large();
        }
        let rest = Rect::from_min_max(pos2(all.left(), tabs.bottom().min(all.bottom())), all.max);
        match self.tab {
            Tab::Pairs => room(ui, rest, "kern.pairs", |ui| self.pairs_tab(ui, canvas, cx, &words)),
            Tab::Groups => room(ui, rest, "kern.groups", |ui| groups_tab::show(self, ui, canvas, cx)),
            Tab::Collisions => room(ui, rest, "kern.collisions", |ui| self.collisions(ui, canvas, cx, &words)),
        }
        ui.allocate_rect(all, egui::Sense::hover());
    }

    /// A row behind the three dots was picked. The panel carries it out when it shows next, with its words.
    pub fn pick_row(&mut self, row: &'static str) {
        self.picked = Some(row);
    }

    fn menu_row(&mut self, row: &'static str, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        if row == "shapes" {
            self.finish(cx);
            self.tab = Tab::Groups;
            shapes::ask(self, cx);
            return;
        }
        if row == "copy" {
            self.finish(cx);
            self.tab = Tab::Groups;
            from_font::ask(self);
            return;
        }
        let rows = self.chosen_pairs();
        self.tab = Tab::Pairs;
        match row {
            "auto" => self.ask_for("dialog.autoKern", !rows.is_empty(), &rows, cx),
            // One pair alone needs no rule to go by.
            "small" => self.ask_for("dialog.removeKerningPairs", rows.len() > 1, &rows, cx),
            "compress" => self.compress(cx, words),
            "take" => {
                self.list.part = Some(Part::Take(Take::new(rows.len() > 1)));
                self.list.keys.take();
            }
            "clean" => {
                self.list.part = Some(Part::Clean(Clean::default()));
                self.list.keys.take();
            }
            "list" => self.open_pair_list(cx),
            "table" => {
                self.finish(cx);
                cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": TABLE, "show": true })));
            }
            _ => {}
        }
    }

    pub(super) fn open_pair_list(&mut self, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.pairs.which = Which::File;
        self.pairs.find.clear();
        cx.fire(CommandRef::with_params("kerning.loadPairList", json!({ "list": "pairs" })));
    }

    /// Opens the large view of the group that `glyph` has on its side `side`, with the glyph selected and the panel beside
    /// it.
    pub fn show_groups(&mut self, glyph: &str, side: Side, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.group.want(glyph, side);
        self.group.open = true;
        self.bring(Tab::Groups, cx);
    }

    /// Brings the panel and its tab `tab` in front; asked for once more, the pairs are in front again.
    pub(super) fn show_tab(&mut self, tab: Tab, cx: &mut PlaceCx<'_>) {
        if self.tab == tab && cx.old_window().view.panel_in_front(PAIRS) {
            self.tab = Tab::Pairs;
            return;
        }
        self.bring(tab, cx);
    }

    fn bring(&mut self, tab: Tab, cx: &mut PlaceCx<'_>) {
        self.tab = tab;
        cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": PAIRS.id(), "show": true })));
    }
}
