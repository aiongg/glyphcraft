//! The panel Export at the right: what stops the export, the formats, the styles, the options, and the buttons that write.

use std::rc::Rc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Ui, Vec2, pos2, vec2};
use serde_json::json;

use super::variable::{self, Said};
use super::{FOLDERS, Files, FilesWords, REMOVED, STALE, label, statics, steps, varies};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::places::kit::panel::{self, Button, HeadIcon, IconButton, MenuRow, Row, RowTurn, Section, Text};
use crate::places::kit::{self, Icon, Way};
use crate::places::release::{Others, parts};
use crate::places::shared::line::Line;
use crate::places::tokens::{Look, font, part, size};
use crate::places::weights::family;
use crate::places::{PlaceCx, edit};

/// The rows of styles that show without scrolling in the list.
const ROWS: f32 = 24.0;
/// The size of the name of a style in its own letters.
const STYLE_NAME: f32 = 15.0;
/// In place of the formats of a style that cannot be made.
pub(super) const NONE: &str = "–";

/// What was pressed in the bottom row.
enum Foot {
    Install,
    Export,
}

impl Files {
    /// Draws the panel, called `title`. `others`: what is found in the font and its files that stops nothing.
    pub fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, title: &str, others: Others) {
        let words = Env::of(ui).words::<FilesWords>();
        let rows = [
            MenuRow::new("profiles", words.profiles.as_str()),
            MenuRow::new("settings", words.settings.as_str()),
            MenuRow::Line,
            MenuRow::new("remove", words.remove.as_str()).off(!FOLDERS),
            MenuRow::Line,
            MenuRow::new("compare", words.compare.as_str()),
        ];
        match panel::tabs(ui, cx.slot.with("export.tabs"), &[title], 0, (words.menu.as_str(), &rows)).1 {
            Some("profiles") => cx.fire(CommandRef::new("file.exportWithProfiles")),
            Some("settings") => cx.fire(CommandRef::new("file.export")),
            Some("remove") => cx.ask(REMOVED, "file.removeTestInstalls", json!({})),
            Some("compare") => cx.fire(edit::panels::compare::command()),
            _ => {}
        }
        let (count, all) = self.plan.last().map_or((0, 0), |plan| (plan.written().count(), plan.files.len()));
        // Without a font file there is no test page either.
        let page = usize::from(self.options.page && count > 0);
        let (count, all) = (count + page, all + page);
        let t = Tongue::of(ui);
        // A press may come before the check of the font as it is now is through: the files follow it.
        let (stale, waiting) = (self.stale(cx), self.due.is_some());
        let asked = !steps(self.formats, varies(cx)).is_empty();
        let main = match count {
            _ if !FOLDERS => words.export_dialog.as_str().to_string(),
            _ if waiting => words.checking.as_str().to_string(),
            _ if stale => words.export_after_check.as_str().to_string(),
            0 => words.export_none.as_str().to_string(),
            _ if count < all => words.export_some.fill(&[("n", t.count(count).as_str()), ("all", t.count(all).as_str())]),
            _ => counted(&t, &words.export, count),
        };
        let idle = self.running.is_none();
        let writes = if stale { asked } else { count > 0 && self.plan.fresh(&self.question(cx)) };
        let ready = !FOLDERS || (idle && !waiting && writes);
        let install = FOLDERS && idle;
        let (_, pressed) = panel::body_and_foot(
            ui,
            "export",
            |ui| {
                let opacity = ui.opacity();
                if stale {
                    ui.multiply_opacity(STALE);
                }
                let stops = self.stops_section(ui, cx, &words) | self.breaks_section(ui, cx, &words);
                ui.set_opacity(opacity);
                others_row(ui, cx, others, stops, &words);
                self.formats_section(ui, cx, &words);
                self.styles_section(ui, cx, &words);
                self.options_section(ui, cx, &words);
            },
            |ui| foot(ui, (words.install.as_str(), install), (&main, ready)),
        );
        match pressed {
            Some(Foot::Install) => self.install(cx),
            Some(Foot::Export) if FOLDERS => self.write(ui, cx),
            Some(Foot::Export) => cx.fire(CommandRef::new("file.export")),
            None => {}
        }
    }

    /// The formats, two beside each other.
    fn formats_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let vary = varies(cx);
        let now = self.formats;
        // By the names `Formats` keeps them under: whether each is on, and whether the font has it.
        let formats = [
            ("print", words.otf.as_str(), now.print, true),
            ("computers", words.ttf.as_str(), now.computers, true),
            ("whole", words.variable.as_str(), now.whole, vary),
            ("web", words.web.as_str(), now.web, true),
            ("woff", words.web_woff.as_str(), now.woff, true),
            ("webWhole", words.web_variable.as_str(), now.web_whole, vary),
        ];
        Section::new("export.formats", words.formats.as_str()).show(ui, cx, |ui, _| {
            for two in formats.chunks(2) {
                let line = ui.allocate_space(vec2(ui.available_width(), part::check())).1;
                let half = ((line.width() - part::L) / 2.0).max(0.0);
                let mut left = line.left();
                for (id, name, on, has) in two {
                    let at = Rect::from_min_size(pos2(left, line.top()), vec2(half, line.height()));
                    left = at.right() + part::L;
                    let at = Way::of(line).rect(at);
                    let turned = kit::part(ui, at, *id, Layout::top_down(Align::Min), |ui| panel::check(ui, name, Some(*on && *has), !has));
                    if let Some(turned) = turned
                        && let Some((_, format)) = self.formats.all().into_iter().find(|(of, _)| of == id)
                    {
                        *format = turned;
                    }
                }
            }
        });
    }

    /// Every style in its own letters with the check that makes it files of this export, and the row of the variable font. One
    /// whose files something stops has the sign of an error in place of the check, which says what. The font does not know
    /// of the checks.
    fn styles_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let stale = self.stale(cx);
        let doc = Rc::clone(&cx.view.doc);
        let styles: Vec<_> = statics(&doc.font).collect();
        let chosen = self.chosen(&doc);
        let now = self.formats;
        let single = containers(&[(now.print, "OTF"), (now.computers, "TTF"), (now.woff, "WOFF"), (now.web, "WOFF2")]);
        let outlines = if now.cff2 { "OTF" } else { "TTF" };
        let whole = containers(&[(now.whole, outlines), (now.web_whole, "WOFF2")]);
        let settings = if varies(cx) && !whole.is_empty() { self.settings(cx) } else { Vec::new() };
        let count = styles.len() + settings.len();
        let family = self.family.of(&doc);
        let plan = self.plan.last();
        let t = Tongue::of(ui);
        let stops = |style: &str| plan.and_then(|plan| Some(plan.stops(style)?.says(&t, &doc, plan, words)));
        let exported = styles.iter().filter(|(index, style)| chosen.contains(index) && stops(&label(*index, style)).is_none()).count();
        let as_the_font = styles.iter().all(|(index, style)| chosen.contains(index) == style.exports);
        let mut turned = None;
        let all = HeadIcon::new("all", Icon::Reset, words.all.as_str()).off(as_the_font);
        let section = Section::new("export.styles", words.styles.as_str()).count(exported).empty(count == 0).icon(all);
        let pressed = section.show(ui, cx, |ui, cx| {
            // In the room of the check.
            let room = part::BOX + part::M - part::S;
            let sign = |ui: &Ui, room: Rect| {
                let at = Rect::from_center_size(pos2(room.left() + part::BOX / 2.0, room.center().y), Vec2::splat(size::icon()));
                let look = Look::of(ui);
                kit::icon::paint(ui.painter(), Way::of(room).rect(at), Icon::Fault, size::icon(), if stale { look.quiet } else { look.bad });
            };
            panel::long_list(ui, "export.styles", ROWS * part::row(), styles.len(), |ui, nth| {
                let look = Look::of(ui);
                let Some((index, style)) = styles.get(nth) else { return };
                let name = family::name_of(style);
                let own = |of: &family::Style| Some(Line::at(&cx.view, &of.weight, &parts::own_letters(&doc, name)?));
                let line = family.styles.iter().find(|of| of.instance == Some(*index)).and_then(own);
                let on = chosen.contains(index);
                let why = if on { stops(&label(*index, style)) } else { None };
                let ink = if why.is_some() { look.quiet } else { look.text };
                let write = |ui: &Ui, room: Rect| {
                    if let Some(line) = &line {
                        parts::set(ui, cx, line, room, STYLE_NAME, ink);
                    }
                };
                let row = Row::new(("style", *index), name);
                let mut row = if why.is_some() { row.paint(room, &sign).quiet(NONE) } else { row.check(Some(on)).quiet(&single) };
                if line.is_some() {
                    row = row.drawn(&write);
                }
                if !style.exports {
                    row = row.sign(Icon::ExportOff, look.icon, words.off.as_str());
                }
                let (response, turn) = row.show(ui);
                if let Some(why) = why {
                    let _ = response.on_hover_text(why);
                    return;
                }
                match turn {
                    Some(RowTurn::Check(on)) => turned = Some((*index, on)),
                    Some(RowTurn::Press(_) | RowTurn::Open) => turned = Some((*index, !on)),
                    Some(RowTurn::Icon(_)) | None => {}
                }
            });
            if !settings.is_empty() {
                // Their names stand under the names of the styles, after the room of their checks.
                let bare = |_: &Ui, _: Rect| {};
                let why = stops("");
                let mark: &dyn Fn(&Ui, Rect) = if why.is_some() { &sign } else { &bare };
                let said = Said { containers: &whole, why, mark, room };
                variable::rows(ui, cx, words, &settings, &said, &mut self.unfolded, &mut self.formats.cff2);
            }
        });
        if let Some((index, on)) = turned {
            self.check(&doc, index, on);
        }
        if pressed.is_some() {
            self.picks.remove(&doc.id);
        }
    }

    /// How the files are made, and the folder they go to.
    fn options_section(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        Section::new("export.options", words.options.as_str()).show(ui, cx, |ui, cx| {
            if let Some(on) = panel::switch(ui, words.overlaps.as_str(), Some(self.options.overlaps), false) {
                self.options.overlaps = on;
            }
            if let Some(on) = panel::switch(ui, words.hint.as_str(), Some(self.options.hint), false) {
                self.options.hint = on;
            }
            if let Some(on) = panel::switch(ui, words.web_page.as_str(), Some(self.options.page), !FOLDERS) {
                self.options.page = on;
            }
            let row = panel::row(ui, words.folder.as_str());
            let side = part::slot();
            let icon = Rect::from_center_size(pos2(row.right() - side / 2.0, row.center().y), vec2(side, side));
            let field = Rect::from_min_max(row.min, pos2((icon.left() - part::S).max(row.left()), row.bottom()));
            let (icon, field) = (Way::of(row).rect(icon), Way::of(row).rect(field));
            let known = self.folder.as_ref().map(|folder| folder.to_string_lossy().into_owned());
            let shown = self.not_a_folder.clone().or(known).unwrap_or_default();
            let design = self.design.clone();
            let design: Vec<&str> = design.as_deref().into_iter().collect();
            let text = Text::new(words.folder.as_str(), Some(&shown)).bad(self.not_a_folder.is_some()).off(!FOLDERS);
            let text = text.choices(&design).choices_note(words.design_fonts.as_str());
            if let Some(typed) = text.show(ui, field) {
                self.type_folder(&typed);
            }
            if IconButton::new(Icon::Folder, words.choose.as_str()).off(!FOLDERS).show(ui, icon).clicked() {
                self.pick(ui, cx, false);
            }
        });
    }
}

/// The quiet row under what stops the export, with the way to the panel Checks: how many other findings there are. `stops`:
/// something stands over it. It is there before they are counted, so that nothing under it moves when they are.
fn others_row(ui: &mut Ui, cx: &mut PlaceCx<'_>, others: Others, stops: bool, words: &FilesWords) {
    let look = Look::of(ui);
    let count = match others {
        Others::Found { font, files } => Some(font.saturating_add(files)),
        Others::Looking | Others::Unknown => None,
    };
    let says = match (others, count) {
        (Others::Looking, _) => words.checking.as_str().to_string(),
        (_, None) => words.not_checked.as_str().to_string(),
        (_, Some(0)) => words.no_others.as_str().to_string(),
        (_, Some(n)) => counted(&Tongue::of(ui), &words.others, n),
    };
    let rect = ui.allocate_space(vec2(ui.available_width(), part::head())).1;
    ui.painter().rect_filled(rect, 0.0, look.band);
    if stops {
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
    }
    let way = Way::of(rect);
    let left = rect.left() + part::SIDE;
    let mut right = rect.right() - part::S;
    if others != Others::Looking {
        let button = Button::new(words.show_checks.as_str());
        let wide = button.width(ui);
        let at = Rect::from_min_size(pos2(right - wide, rect.center().y - part::field() / 2.0), vec2(wide, part::field()));
        right = at.left();
        if button.show(ui, way.rect(at)).clicked() {
            if let Others::Found { font, files } = others {
                let most = if files > font { "files" } else { "font" };
                cx.go(edit::DEF.id, json!({ "checks": most }));
            }
            show_checks(cx);
        }
    }
    let room = way.rect(Rect::from_min_max(pos2(left, rect.top()), pos2(right - part::S, rect.bottom())));
    kit::lay_line(ui, room.left_center(), &says, font(part::TEXT), look.quiet, room.width());
}

/// Opens the panel Checks in Edit.
pub fn show_checks(cx: &mut PlaceCx<'_>) {
    cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": edit::panels::checks::DEF.id, "show": true })));
}

/// The two buttons of the bottom row, each with its words and whether it can be pressed.
fn foot(ui: &mut Ui, install: (&str, bool), export: (&str, bool)) -> Option<Foot> {
    let line = ui.available_rect_before_wrap();
    let way = Way::of(line);
    let at = |left: f32, wide: f32| way.rect(Rect::from_min_size(pos2(left, line.center().y - part::field() / 2.0), vec2(wide, part::field())));
    let main = Button::new(export.0).key("Enter").main().off(!export.1);
    let wide = main.width(ui).min(line.width() - 2.0 * part::S).max(0.0);
    let exports = main.show(ui, at(line.right() - part::S - wide, wide)).clicked();
    let test = Button::new(install.0).off(!install.1);
    let room = (line.width() - wide - 3.0 * part::S).max(0.0);
    let wide = test.width(ui).min(room);
    let installs = test.show(ui, at(line.left() + part::S, wide)).clicked();
    match (exports, installs) {
        (true, _) => Some(Foot::Export),
        (_, true) => Some(Foot::Install),
        _ => None,
    }
}

/// The containers that are on, as a row says them.
fn containers(all: &[(bool, &str)]) -> String {
    all.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<Vec<_>>().join(" · ")
}
