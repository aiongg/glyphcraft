//! The row of tabs, as in a browser: Glyphs first, then the texts, all of one width.

use craft::ui::menu::Menu;
use egui::{FontId, Id, Key, Rect, Sense, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::controls::{self, font_as, words_as};
use glyphcraft_kit::faces::{self, Face};
use glyphcraft_kit::menu::{context_menu, menu_line, menu_row};
use glyphcraft_kit::spell::written;
use glyphcraft_kit::{Cx, DraggedLine, Label, Look, Way, gap, icons, own, size, t, way};
use glyphcraft_state::{Front, Tab, TabId};
use glyphcraft_widgets::blocks::{Drawn, whole_glyph};

/// The room of the + and of the list of tabs.
const END: f32 = 30.0;

/// What the row remembers: the tab that is being renamed or dragged, and how far a full row is scrolled.
#[derive(Default)]
pub struct Tabs {
    naming: Option<(TabId, String)>,
    dragged: Option<TabId>,
    /// Where the pointer was last seen while a tab is dragged.
    at: Option<egui::Pos2>,
    /// A tab that was let go away from the row, and where.
    pub(crate) dropped: Option<(TabId, egui::Pos2)>,
    /// The row, as it was drawn last.
    pub(crate) row: Option<Rect>,
    /// The tabs of a window that was pulled out; `None` for one that has all tabs but those in `held`.
    pub(crate) own: Option<Vec<TabId>>,
    pub(crate) held: Vec<TabId>,
    scroll: f32,
    /// The tab seen last and the room and width of the tabs then, to scroll to it once when one of them changes.
    front: Front,
    seen: (f32, f32),
}

/// The width of each of `count` tabs in `room`, and whether the row scrolls.
fn width(count: usize, room: f32) -> (f32, bool) {
    let each = (room / count.max(1) as f32).min(size::TAB).floor();
    (each.max(size::TAB_MIN), each < size::TAB_MIN)
}

/// How far above or below the row a tab is let go to leave it.
const AWAY: f32 = 24.0;

impl Tabs {
    /// Whether the row of this window has the tab `id`.
    pub(crate) fn lists(&self, id: TabId) -> bool {
        self.own.as_ref().map_or_else(|| !self.held.contains(&id), |own| own.contains(&id))
    }

    fn listed<'a>(&self, cx: &Cx<'a>) -> Vec<&'a glyphcraft_state::Tab> {
        cx.desk.tabs().iter().filter(|tab| self.lists(tab.id)).collect()
    }
}

pub fn show(ui: &mut Ui, rect: Rect, tabs: &mut Tabs, cx: &Cx<'_>) {
    tabs.row = Some(rect);
    let listed = tabs.listed(cx);
    let look = Look::of(ui);
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, look.shade);
    let front = cx.tab().map_or(Front::Glyphs, |tab| Front::Tab(tab.id));
    let count = listed.len().saturating_add(1);
    let (each, scrolls) = width(count, rect.width() - END);
    let room = rect.with_max_x(rect.right() - if scrolls { END * 2.0 } else { END });
    let place_of = |front: Front| match front {
        Front::Glyphs => 0,
        Front::Tab(id) => listed.iter().position(|tab| tab.id == id).map_or(0, |at| at.saturating_add(1)),
    };
    let most = (each * count as f32 - room.width()).max(0.0);
    if ui.rect_contains_pointer(Way::of(rect).rect(room)) {
        let along = if way::from_right() { -1.0 } else { 1.0 };
        tabs.scroll -= ui.input(|input| along * input.smooth_scroll_delta().x + input.smooth_scroll_delta().y);
    }
    if tabs.front != front || tabs.seen != (room.width(), each) {
        (tabs.front, tabs.seen) = (front, (room.width(), each));
        let left = place_of(front) as f32 * each;
        tabs.scroll = tabs.scroll.clamp(left + each - room.width(), left.max(left + each - room.width()));
    }
    tabs.scroll = tabs.scroll.clamp(0.0, most);
    let scroll = tabs.scroll;
    // Places in the row are counted from the left and turned where something is drawn or pressed.
    let way = Way::of(rect);
    let cell = |at: usize| Rect::from_min_size(pos2(room.left() + at as f32 * each - scroll, rect.top()), vec2(each, rect.height()));
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(way.rect(room)).id_salt("tabs"));
    row.set_clip_rect(way.rect(room).intersect(ui.clip_rect()));
    glyphs(&row, way.rect(cell(0)), front == Front::Glyphs, cx);
    for (index, tab) in listed.iter().enumerate() {
        let own = cell(index.saturating_add(1));
        if own.intersects(room) {
            one(&mut row, way.rect(own), tab.id, front == Front::Tab(tab.id), tabs, cx);
        }
    }
    if let Some(id) = tabs.dragged {
        tabs.at = row.input(|input| input.pointer.latest_pos()).or(tabs.at);
        let away = tabs.at.filter(|at| !rect.expand2(vec2(0.0, AWAY)).contains(*at));
        if away.is_some() {
            row.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if row.input(|input| input.pointer.any_released() || !input.pointer.any_down()) {
            tabs.dragged = None;
            tabs.dropped = away.map(|at| (id, at));
            tabs.at = None;
        } else if let Some(at) = row.ctx().pointer_interact_pos().filter(|_| away.is_none()) {
            let to = ((way.x(at.x) - room.left() + tabs.scroll) / each).floor().max(1.0) as usize;
            if place_of(Front::Tab(id)) != to && to < count {
                // The place among all tabs of the one that stands there now.
                let there = listed.get(to.saturating_sub(1)).map(|tab| tab.id);
                if let Some(there) = cx.desk.tabs().iter().position(|tab| Some(tab.id) == there) {
                    cx.desk(move |desk, _| desk.move_tab(id, there));
                }
            }
        }
    }
    let after = pos2(cell(count).left().min(room.right()), rect.top());
    if square(ui, way.rect(Rect::from_min_size(after, vec2(END, rect.height()))), "plus", "New Tab") {
        cx.row("view.new-tab");
    }
    if scrolls {
        all_tabs(ui, way.rect(Rect::from_min_max(pos2(rect.right() - END, rect.top()), rect.max)), tabs, cx);
    }
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, look.tab_line));
}

/// The ground of a tab and the line after it.
fn ground(ui: &Ui, rect: Rect, front: bool, hovered: bool) {
    let look = Look::of(ui);
    let painter = ui.painter();
    if front {
        painter.rect_filled(rect, 0.0, look.tab);
    } else if hovered {
        painter.rect_filled(rect, 0.0, look.shade.lerp_to_gamma(look.tab, 0.5));
    }
    painter.vline(Way::of(rect).x(rect.right() - 0.5), rect.y_range(), Stroke::new(1.0, look.tab_line));
}

/// The name of a tab: semibold in front, quiet otherwise.
fn title(ui: &Ui, rect: Rect, words: &Label<'_>, front: bool) {
    let look = Look::of(ui);
    let (face, color) = if front { (controls::Face::Bold, look.text) } else { (controls::Face::Plain, look.quiet) };
    words_as(ui, rect, words, face, color);
}

/// Whether the app has a font for `words`. When it has none, they are drawn without a color: craft looks for a font of
/// the computer for what could not be shown.
fn shows(ui: &Ui, words: &str) -> bool {
    let font = FontId::proportional(size::WORDS);
    let has = ui.fonts_mut(|fonts| fonts.has_glyphs(&font, words));
    if !has {
        ui.painter().text(ui.clip_rect().min, egui::Align2::LEFT_TOP, words, font, egui::Color32::TRANSPARENT);
    }
    has
}

/// A letter of a line in words: its character, else `/name `, also where no font has the character.
fn said(ui: &Ui, cx: &Cx<'_>, letter: &str) -> String {
    let words = written(cx.font(), letter);
    if shows(ui, &words) { words } else { format!("/{letter} ") }
}

/// A letter of a title that is put together: its words, in a font of their own where they need one, or `None` for the drawing
/// of its glyph.
struct Piece<'a> {
    words: Option<(String, Option<FontId>)>,
    glyph: &'a str,
}

/// The letters of a title that takes a drawing or a font of its own for some of them. `None` for a title that plain words can
/// show.
fn drawn_letters<'a>(ui: &Ui, tab: &'a Tab, cx: &Cx<'_>) -> Option<Vec<Piece<'a>>> {
    /// A tab shows far fewer; the rest would only be cut.
    const ENOUGH: usize = 60;
    if tab.own_name().is_some() {
        return None;
    }
    let (doc, master) = cx.doc().zip(cx.master())?;
    let line = tab.lines().iter().find(|line| !line.letters.is_empty())?;
    let letters: Vec<Piece<'a>> = line
        .letters
        .iter()
        .take(ENOUGH)
        .map(|letter| {
            let words = written(cx.font(), letter);
            let glyph = letter.as_str();
            let mut characters = words.chars();
            // Han characters in the forms of the font's language, and a mark without its letter.
            if let Some(one) = characters.next().filter(|_| characters.next().is_none())
                && (faces::differs(&words, cx.font()) || !shows(ui, &words))
                && let face @ (Face::File(..) | Face::Waiting) = Face::of(ui, one, cx.font())
            {
                let words = if face == Face::Waiting { " ".to_owned() } else { face.text(one) };
                return Piece { words: Some((words, Some(face.font(size::WORDS)))), glyph };
            }
            if shows(ui, &words) {
                return Piece { words: Some((words, None)), glyph };
            }
            let drawn = cx.letters.outline(doc, letter, master).is_some_and(|path| !path.elements().is_empty());
            Piece { words: (!drawn).then(|| (format!("/{letter} "), None)), glyph }
        })
        .collect();
    letters.iter().any(|piece| piece.words.as_ref().is_none_or(|(_, font)| font.is_some())).then_some(letters)
}

/// A title with drawings between its words, cut at the end of `rect`.
fn letters_title(ui: &Ui, rect: Rect, letters: &[Piece<'_>], front: bool, cx: &Cx<'_>) {
    let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
    let look = Look::of(ui);
    let (face, color) = if front { (controls::Face::Bold, look.text) } else { (controls::Face::Plain, look.quiet) };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let font = font_as(ui, face, size::WORDS);
    let mut at = rect.left();
    for Piece { words, glyph } in letters {
        if at >= rect.right() {
            break;
        }
        at += match words {
            Some((words, own)) => {
                let font = own.as_ref().unwrap_or(&font).clone();
                let galley = painter.layout_no_wrap(words.clone(), font, color);
                let wide = galley.size().x;
                painter.galley(controls::in_line(ui, rect.with_min_x(at), &galley, egui::Align2::LEFT_CENTER), galley, color);
                wide
            }
            None => {
                let place = Rect::from_min_size(pos2(at, rect.center().y - size::WORDS * 0.75), vec2(size::WORDS, size::WORDS * 1.5));
                whole_glyph(&painter, Drawn { letters: cx.letters, doc, master }, glyph, place, color);
                size::WORDS
            }
        };
    }
}

fn glyphs(ui: &Ui, rect: Rect, front: bool, cx: &Cx<'_>) {
    let response = ui.interact(rect, Id::unique("tab.glyphs"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, front, t("Glyphs")));
    ground(ui, rect, front, response.hovered());
    let way = Way::of(rect);
    let at = pos2(rect.left() + gap::m() + size::ICON / 2.0, rect.center().y);
    let look = Look::of(ui);
    icons::paint(ui.painter(), way.pos(at), "view-grid", size::ICON, if front { look.text } else { look.quiet });
    let words = rect.with_min_x(rect.left() + gap::m() + size::ICON + gap::s());
    title(ui, way.rect(words), &"Glyphs".into(), front);
    if response.clicked() {
        cx.desk(|_, stand| stand.front = Front::Glyphs);
    }
}

fn one(ui: &mut Ui, rect: Rect, id: TabId, front: bool, tabs: &mut Tabs, cx: &Cx<'_>) {
    let Some(tab) = cx.desk.tab(id) else { return };
    let name = tab.title(|letter| said(ui, cx, letter)).map_or_else(|| "New Tab".into(), own);
    if tabs.naming.as_ref().is_some_and(|(naming, _)| *naming == id) {
        name_field(ui, rect, id, front, tabs, cx);
        return;
    }
    let response = ui.interact(rect, Id::unique(("tab", id.number())), Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, front, name.shown()));
    let hovered = ui.rect_contains_pointer(rect);
    ground(ui, rect, front, hovered);
    let way = Way::of(rect);
    let close = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(20.0, 20.0));
    let words = rect.with_min_x(rect.left() + gap::m()).with_max_x(if hovered { close.left() } else { rect.right() - gap::s() });
    match drawn_letters(ui, tab, cx) {
        Some(letters) => letters_title(ui, way.rect(words), &letters, front, cx),
        None => title(ui, way.rect(words), &name, front),
    }
    if hovered && square(ui, way.rect(close), "close", "Close Tab") || response.middle_clicked() {
        close_tab(cx, id);
        return;
    }
    if response.double_clicked() {
        tabs.naming = Some((id, tab.own_name().unwrap_or_default().to_owned()));
    } else if response.is_pointer_button_down_on() && !front && ui.input(|input| input.pointer.primary_pressed()) {
        cx.desk(move |_, stand| stand.front = Front::Tab(id));
    }
    if response.drag_started() {
        tabs.dragged = Some(id);
    }
    // A line that is dragged here from the page of another tab.
    if response.dnd_hover_payload::<DraggedLine>().is_some_and(|line| line.0 != id) {
        ui.painter().rect_stroke(rect.shrink(1.5), 2.0, egui::Stroke::new(2.0, Look::of(ui).hold), egui::StrokeKind::Middle);
    }
    if let Some(line) = response.dnd_release_payload::<DraggedLine>().filter(|line| line.0 != id) {
        let DraggedLine(from, at) = *line;
        cx.desk(move |desk, stand| {
            desk.move_line(from, at, id);
            stand.front = Front::Tab(id);
        });
    }
    context_menu(ui, &response, "Tab", |ui| menu(ui, id, tabs, cx));
    // One letter alone looks like others that are similar: the glyph's name tells them apart.
    let glyph = tab.only_letter().filter(|glyph| *glyph != name.shown());
    response.on_hover_text(match glyph {
        Some(glyph) if tab.own_name().is_some() => format!("{name} ({glyph})"),
        Some(glyph) => glyph.to_owned(),
        None => name.shown().to_owned(),
    });
}

/// 21.2.13 The menu of a tab, about this tab also when another one is in front.
fn menu(ui: &mut Ui, id: TabId, tabs: &mut Tabs, cx: &Cx<'_>) {
    if menu_row(ui, "New Tab", true) {
        cx.row("view.new-tab");
    }
    if menu_row(ui, "Rename", true) {
        let name = cx.desk.tab(id).and_then(|tab| tab.own_name()).unwrap_or_default();
        tabs.naming = Some((id, name.to_owned()));
    }
    menu_line(ui);
    if menu_row(ui, "Close Tab", true) {
        close_tab(cx, id);
    }
    let others: Vec<TabId> = tabs.listed(cx).iter().rev().map(|tab| tab.id).filter(|other| *other != id).collect();
    if menu_row(ui, "Close Other Tabs", !others.is_empty()) {
        cx.desk(move |desk, stand| {
            // The last first, so that Reopen brings them back in the order of the row.
            for other in others {
                desk.close(other);
            }
            stand.front = Front::Tab(id);
        });
    }
    if menu_row(ui, "Reopen Closed Tab", cx.desk.can_reopen(|name| cx.font().is_some_and(|font| font.glyph(name).is_some()))) {
        cx.row("view.reopen-closed-tab");
    }
}

fn close_tab(cx: &Cx<'_>, id: TabId) {
    cx.desk(move |desk, stand| {
        let next = desk.close(id);
        if stand.front == Front::Tab(id) {
            stand.front = next;
        }
    });
}

/// The field in the place of a tab's name. Cleared, the tab shows its first line again.
fn name_field(ui: &mut Ui, rect: Rect, id: TabId, front: bool, tabs: &mut Tabs, cx: &Cx<'_>) {
    ground(ui, rect, front, false);
    let Some((_, name)) = &mut tabs.naming else { return };
    let look = Look::of(ui);
    let field = egui::TextEdit::singleline(name)
        .id(Id::unique(("tab.name", id.number())))
        .font(FontId::proportional(size::WORDS))
        .text_color(look.text)
        .background_color(look.paper)
        .hint_text(t("First line"));
    let field = ui.put(rect.shrink2(vec2(gap::s(), 4.0)), field);
    let (enter, escape) = ui.input(|input| (input.key_pressed(Key::Enter), input.key_pressed(Key::Escape)));
    if !(field.lost_focus() || enter || escape) {
        if !field.has_focus() {
            field.request_focus();
        }
        return;
    }
    let name = std::mem::take(name);
    tabs.naming = None;
    if !escape {
        cx.desk(move |desk, _| {
            if let Some(tab) = desk.tab_mut(id) {
                tab.rename(&name);
            }
        });
    }
}

/// A small square button that is only an icon. Under the pointer its ground stands out from the row and from any tab.
fn square(ui: &Ui, rect: Rect, icon: &str, name: &'static str) -> bool {
    let look = Look::of(ui);
    let response = ui.interact(rect, ui.scope_id().with((name, rect.left() as i64)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t(name)));
    if response.hovered() {
        let side = rect.width().min(rect.height()).min(22.0);
        ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(side, side)), size::RADIUS, look.text.gamma_multiply(0.12));
    }
    icons::paint(ui.painter(), rect.center(), icon, size::ICON, look.quiet);
    response.on_hover_text(t(name)).clicked()
}

/// The menu at the end of a full row: every tab by its name.
fn all_tabs(ui: &mut Ui, rect: Rect, tabs: &Tabs, cx: &Cx<'_>) {
    let listed = tabs.listed(cx);
    let look = Look::of(ui);
    let response = ui.interact(rect, Id::unique("tabs.all"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("List of Tabs")));
    icons::paint(ui.painter(), rect.center(), "chevron-down", 12.0, look.quiet);
    // Glyphs is first, as in the row, and the tab in front has a check mark.
    let front = cx.tab().map(|tab| tab.id);
    let glyphs = craft::ui::contract::Entry::new(0, t("Glyphs")).checked(front.is_none());
    let texts = listed.iter().enumerate().map(|(at, tab)| {
        let mut title = tab.title(|letter| said(ui, cx, letter)).unwrap_or_else(|| t("New Tab").to_owned());
        if let Some(glyph) = tab.only_letter().filter(|glyph| *glyph != title) {
            title = format!("{title}   {glyph}");
        }
        craft::ui::contract::Entry::new(at.saturating_add(1), title).checked(front == Some(tab.id))
    });
    let entries: Vec<craft::ui::contract::Entry<usize>> = std::iter::once(glyphs).chain(texts).collect();
    let picked = Menu::new(t("List of Tabs")).opened_by(&response, craft::ui::contract::Trigger::Click).pick(ui, &entries).picked;
    let Some(picked) = picked else { return };
    let to = picked.checked_sub(1).and_then(|at| listed.get(at)).map_or(Front::Glyphs, |tab| Front::Tab(tab.id));
    cx.desk(move |_, stand| stand.front = to);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All tabs have one width: the normal one while they fit, then narrower together, down to the smallest.
    #[test]
    fn tabs_share_one_width_and_get_narrower_together() {
        assert_eq!(width(2, 900.0), (160.0, false));
        assert_eq!(width(9, 900.0), (100.0, false));
        assert_eq!(width(30, 900.0), (80.0, true));
    }
}
