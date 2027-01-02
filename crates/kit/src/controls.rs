//! Buttons, fields, rows and sections: craft's own, with the few choices that are the same everywhere in this window.
//! A field gives what was entered, once it is entered; it never changes anything itself.

use crate::field::{self, Holds};
use crate::scrub::{self, Count, Drag};
use craft::behavior::{EditEvent, Mixed};
use craft::ui::buttons::{Button, ButtonOutput, IconButton};
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Entry, FieldLayout, GlyphLabel, LabelKind, Props as _, Show as _, ShowContainer as _, SideLabel, Sizing};
use craft::ui::form::Field;
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{WheelScope, with_env};
use craft::ui::runtime::focus::{self, FocusRequest, FocusTarget};
use craft::ui::sections::Section;
use craft::ui::style::GlyphRole;
use craft::ui::text::{NumberField, TextField};
use craft::ui::value_drag::Slider;
use craft_ext::ui::text::text_focused;
use egui::{Align, Align2, Context, FontId, Id, Rect, Response, Sense, Ui, ViewportId, vec2};

use crate::icons;
use crate::look::{Look, gap, size};
use crate::several::{self, Now};
use crate::tongue::{Label, t, told};
use crate::way::{self, Way};

/// Whether what was typed and clicked is new. egui draws a frame again when a size changed, and a part is drawn unseen to
/// measure it, with the same keys and clicks:
/// whoever reads them from `ui.input`, or adds something for each click, does it only while this is `true`.
pub fn fresh(ui: &Ui) -> bool {
    ui.ctx().current_pass_index() == 0 && ui.is_visible() && !craft::ui::runtime::measure::active(ui.ctx())
}

/// Whether Esc was pressed for what lies in the window: not for a field, an open menu or a dialog, and not beside an open
/// panel, which Esc closes. A tooltip doesn't count: one shows over each tool that was just clicked. craft takes the key
/// out of `ui.input`, so nobody finds it there.
pub fn escape(ui: &Ui) -> bool {
    !craft::ui::runtime::keys::escape_places(ui.ctx()).is_empty()
        && keys_free(ui)
        && craft::ui::runtime::overlay::open_popups(ui.ctx()).is_empty()
        && !crate::scrub::goes_on(ui.ctx())
}

fn panel_key() -> Id {
    Id::unique("glyphcraft.panel-over")
}

/// Says in the body of a panel that stands over the window beside its icon that it is a panel. craft shows it as a popup,
/// and it takes no keys away from what lies beside it.
pub fn panel_over(ui: &Ui) {
    if let Some(layer) = craft::ui::runtime::overlay::drawing_parent(ui.ctx()) {
        ui.data_mut(|data| data.insert_temp(panel_key(), layer));
    }
}

/// Whether a menu, a list or a dialog lies over what is being drawn. A window of the system beside the first one is itself a layer
/// that takes keys (`OpenFilter::Keys`): only what stands above the content counts.
fn under_another(ctx: &Context) -> bool {
    use craft::ui::runtime::overlay;
    let panel = ctx.data(|data| data.get_temp::<Id>(panel_key()));
    overlay::open_popups(ctx).iter().any(|(id, ..)| Some(*id) != panel) || overlay::covered_by_modal(ctx)
}

/// Whether the keys that are pressed are for what lies in the window: no field takes them and no menu or dialog is
/// open over it. As [`fresh`], it is `false` when a frame is drawn again.
pub fn keys_free(ui: &Ui) -> bool {
    fresh(ui) && !ui.ctx().egui_wants_keyboard_input() && !under_another(ui.ctx())
}

fn idle_key(ui: &Ui) -> Id {
    Id::unique(("glyphcraft.idle-keys", ui.ctx().viewport_id()))
}

/// Says that `id` has the keys and Return does nothing there, as on the tab of the page that is shown. A window that has
/// just opened puts the keys on such a tab. Call it in each frame, before [`or_return`].
pub fn idle_keys(ui: &Ui, id: Id) {
    if fresh(ui) {
        let key = idle_key(ui);
        ui.data_mut(|data| data.insert_temp(key, id));
    }
}

/// As [`keys_free`] for Cut, Copy and Paste of a list: the tab or menu of the pages, which has the keys of a window that was
/// just opened and does nothing with the clipboard, doesn't take them away.
pub fn clip_free(ui: &Ui) -> bool {
    let idle = ui.data(|data| data.get_temp::<Id>(idle_key(ui)));
    fresh(ui) && ui.ctx().memory(|memory| memory.focused()).is_none_or(|focused| Some(focused) == idle) && !under_another(ui.ctx())
}

fn without_cut(at: ViewportId) -> Id {
    Id::unique(("glyphcraft.no-cut", at))
}

/// Says in each frame that the rows that have the clipboard here are copied and pasted, not cut.
pub fn no_cut(ui: &Ui) {
    let ctx = ui.ctx();
    let (at, now) = (ctx.viewport_id(), ctx.cumulative_pass_nr());
    ctx.data_mut(|data| data.insert_temp(without_cut(at), now));
}

/// Whether [`no_cut`] was said when the window `at` was drawn last.
pub fn cut_left_out(ctx: &Context, at: ViewportId) -> bool {
    let now = ctx.cumulative_pass_nr_for(at);
    ctx.data(|data| data.get_temp::<u64>(without_cut(at))).is_some_and(|said| said.saturating_add(1) >= now)
}

/// What the footer of a window `picked`, else its `main` button after a Return that nothing took. craft's footer hears Return
/// only while the keyboard is somewhere in it, or in a dialog, so a window that was just opened would not. Call it in each
/// frame, after the footer: a button or field that had the keys a frame ago took this Return itself.
pub fn or_return(ui: &Ui, picked: Option<usize>, main: Option<usize>) -> Option<usize> {
    if !fresh(ui) {
        return picked;
    }
    let held = Id::unique(("glyphcraft.footer-keys", ui.ctx().viewport_id()));
    // A part of the page may hold the keys without doing anything with Return.
    let key = idle_key(ui);
    let idle = ui.data_mut(|data| {
        let idle = data.get_temp::<Id>(key);
        data.remove::<Id>(key);
        idle
    });
    let now = ui.memory(|memory| memory.focused()).is_some_and(|focused| Some(focused) != idle)
        && focus::focused_rec(ui.ctx()).is_none_or(|rec| rec.stop.text || rec.stop.keys.takes_enter());
    let before = ui.data_mut(|data| {
        let before = data.get_temp::<bool>(held).unwrap_or_default();
        data.insert_temp(held, now);
        before
    });
    let enter = ui.input(|input| input.key_pressed(egui::Key::Enter) && input.modifiers.is_none());
    picked.or_else(|| main.filter(|_| enter && !now && !before && !under_another(ui.ctx())))
}

/// Asks for the text of the clipboard, as a menu row Paste does: the window gets it as `Event::Paste` in its next frame.
/// A `ViewportCommand::RequestPaste` would press the row Paste again.
pub fn ask_paste(ctx: &Context) {
    let at = ctx.viewport_id();
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<ViewportId>>(paste_key()).push(at));
    ctx.request_repaint_of(ViewportId::ROOT);
}

/// The windows that asked for the clipboard since the last call. The shell answers them.
pub fn paste_asked(ctx: &Context) -> Vec<ViewportId> {
    ctx.data_mut(|data| data.remove_temp(paste_key())).unwrap_or_default()
}

fn paste_key() -> Id {
    Id::unique("paste asked")
}

/// How many frames after a click on a button of the dock the keys are still taken back: a panel that opens may take
/// them for its first control a frame later.
const BACK: u8 = 2;

fn back_key(ctx: &Context) -> egui::Id {
    egui::Id::unique(("glyphcraft.keys-back", ctx.viewport_id()))
}

/// Gives the keys back to the page after a click that opened or closed something, whatever holds them but a text field.
pub fn hand_back(ctx: &Context) {
    let key = back_key(ctx);
    ctx.data_mut(|data| data.insert_temp(key, BACK));
    ctx.request_repaint();
}

/// The keys belong to the page unless a field, a list or a slider takes them: a button that was clicked, or that gets the
/// keyboard back when its menu closes, gives it up. Who goes from one control to the next with Tab keeps it. Once a frame.
pub fn free_keys(ui: &Ui) {
    let ctx = ui.ctx();
    let walks = egui::Id::unique(("glyphcraft.walks-with-tab", ctx.viewport_id()));
    let (tab, press) = ui.input(|input| (input.key_pressed(egui::Key::Tab), input.pointer.any_pressed()));
    if tab || press {
        ctx.data_mut(|data| data.insert_temp(walks, tab));
    }
    let key = back_key(ctx);
    if let Some(left) = ctx.data(|data| data.get_temp::<u8>(key)).filter(|left| *left > 0 && !press) {
        ctx.data_mut(|data| data.insert_temp(key, left - 1));
        if !ctx.text_edit_focused() {
            ctx.memory_mut(|memory| {
                if let Some(focused) = memory.focused() {
                    memory.surrender_focus(focused);
                }
            });
        }
        ctx.request_repaint();
        return;
    }
    if ctx.data(|data| data.get_temp(walks)).unwrap_or(false) || ctx.text_edit_focused() || under_another(ctx) {
        return;
    }
    ctx.memory_mut(|memory| {
        if let Some(focused) = memory.focused().filter(|_| !memory.focus_lock_filter().is_some_and(|filter| filter.vertical_arrows)) {
            memory.surrender_focus(focused);
        }
    });
}

/// A button. `true` when it was pressed.
pub fn button<'l>(ui: &mut Ui, label: impl Into<Label<'l>>) -> bool {
    let label = label.into();
    Button::new(label.shown().to_owned()).show(ui).clicked()
}

/// A button that is gray while it can't be used. `true` when it was pressed.
pub fn button_if<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, enabled: bool) -> bool {
    let label = label.into();
    Button::new(label.shown().to_owned()).enabled(enabled).show(ui).clicked()
}

/// A button that is only an icon; `tip` names it.
pub fn icon_button<'l>(ui: &mut Ui, icon: &str, tip: impl Into<Label<'l>>, enabled: bool) -> bool {
    icon_control(ui, icon, tip, enabled).clicked()
}

/// The icon button itself, for what opens under it. Its drawing is `size::ICON` high on whole pixels, one unit of the
/// drawing on one point.
pub fn icon_control<'l>(ui: &mut Ui, icon: &str, tip: impl Into<Label<'l>>, enabled: bool) -> ButtonOutput {
    icon_placed(ui, icon, tip, enabled, None)
}

/// As [`icon_control`]; `on` is for a button that shows which of several is on.
pub(crate) fn icon_placed<'l>(ui: &mut Ui, icon: &str, tip: impl Into<Label<'l>>, enabled: bool, on: Option<bool>) -> ButtonOutput {
    let tip = tip.into();
    let (place, _) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::hover());
    let drawing = icons::on_pixels(place.center(), size::ICON, ui.ctx().pixels_per_point());
    let place = place.translate(drawing.center() - place.center());
    let button =
        IconButton::new(icons::id(icon)).tooltip(tip.shown().to_owned()).enabled(enabled).glyphs(GlyphRole::Tool).id_salt(tip.english().to_owned());
    match on {
        Some(on) => button.selected(on).show_at(ui, place),
        None => button.show_at(ui, place),
    }
}

/// An icon button that shows which of several is on.
pub fn icon_toggle<'l>(ui: &mut Ui, icon: &str, tip: impl Into<Label<'l>>, on: bool) -> bool {
    icon_placed(ui, icon, tip, true, Some(on)).clicked()
}

/// A button with an icon and a word that is one of several, as wide as there is room; the chosen one is gray.
pub fn choice<'l>(ui: &mut Ui, icon: &str, name: impl Into<Label<'l>>, on: bool) -> bool {
    choice_if(ui, icon, name, on, None)
}

/// As [`choice`]; `why` it can't be used now, which grays it and shows under the pointer.
pub fn choice_if<'l>(ui: &mut Ui, icon: &str, name: impl Into<Label<'l>>, on: bool, why: Option<&str>) -> bool {
    let name = name.into();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, why.is_none(), on, name.shown()));
    let look = Look::of(ui);
    let ground = match on {
        true => look.chosen,
        false if response.hovered() && why.is_none() => look.hover,
        false => egui::Color32::TRANSPARENT,
    };
    let (word, drawing) = match why {
        Some(_) => (look.quiet.gamma_multiply(0.6), look.quiet.gamma_multiply(0.6)),
        None => (look.text, if on { look.text } else { look.icon }),
    };
    ui.painter().rect_filled(rect, size::RADIUS, ground);
    let way = Way::of(rect);
    let at = egui::pos2(rect.left() + gap::xs() + size::ICON / 2.0, rect.center().y);
    crate::icons::paint(ui.painter(), way.pos(at), icon, size::ICON, drawing);
    let room = Rect::from_min_max(egui::pos2(at.x + size::ICON / 2.0 + gap::xs(), rect.top()), rect.max);
    words(ui, way.rect(room), &name, word);
    let response = match why {
        Some(why) => response.on_hover_text(told(why)),
        None => response,
    };
    why.is_none() && response.clicked()
}

/// Room of `width` for a field that fills it.
fn wide<R>(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(width, size::control()), way::from_start(Align::Center), |ui| {
        ui.set_width(width);
        add(ui)
    })
    .inner
}

/// A field for a number that one knows; one that is dragged is `Num` of the widgets. `None` as `value` shows an empty field, and a
/// field that can't be used is gray.
pub fn number<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, value: Option<f64>, enabled: bool, width: f32) -> Option<f64> {
    number_or_empty(ui, name, value, enabled, width).flatten()
}

/// [`number`] for a field that means something when it is empty: `Some(None)` when it was emptied.
pub fn number_or_empty<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, value: Option<f64>, enabled: bool, width: f32) -> Option<Option<f64>> {
    let name = name.into();
    let id = ui.scope_id().with((name.english(), "step"));
    let (least, most) = (f64::MIN, f64::MAX);
    let steps = enabled.then(|| Drag { value: value.unwrap_or(0.0), least, most, tenths: true, fraction: false, grows: false });
    let (held, stepped) = scrub::moved(ui, id, steps);
    let (mut response, mut entered) = (None, None);
    let frame = wide(ui, width, |ui| {
        let frame = Rect::from_min_size(ui.max_rect().min, vec2(width, size::control()));
        wheel_over(ui, frame, |ui| {
            roomy(ui, &name, enabled, |ui| {
                let field = NumberField::new(name.shown().to_owned(), Bind::given(held.or(value))).enabled(enabled).sizing(Sizing::FillWidth);
                let out = field.id_salt(name.english().to_owned()).label_scrub_only().show(ui);
                given_by(ui, out.response.id, "", &out.events.committed());
                entered = out.events.committed().copied().or(entered);
                response = Some(out.response.clone());
            });
        });
        frame
    });
    let Some(response) = response else { return stepped.map(Some) };
    if enabled {
        field::kept(ui, &response, Holds::Number);
    }
    scrub::arrows(ui, frame, id, steps, Count::Multiples, false, Some(response.id));
    stepped.map(Some).or(entered)
}

/// Shows a field that takes the wheel only while the pointer is over `frame`, also while it has the cursor. Else the wheel
/// scrolls what is under the pointer.
pub fn wheel_over<R>(ui: &mut Ui, frame: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let over = ui.input(|input| input.pointer.hover_pos()).is_some_and(|at| frame.contains(at));
    with_env(ui, |set| set.wheel = Some(if over { WheelScope::Plain } else { WheelScope::Scroll }), add)
}

/// A field with room for the arrows before its number. craft may run `add` more than once, and each run has to show the
/// field: only one of them is seen.
fn roomy<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, enabled: bool, mut add: impl FnMut(&mut Ui)) {
    let name = name.into();
    let side = SideLabel::new().kind(LabelKind::Glyph(GlyphLabel::text(scrub::ROOM.to_owned()))).layout(FieldLayout::Inside);
    // The id is not the name alone: a slider of the same name stands beside the field, and both are under one egui id.
    let _ = Field::new(name.shown().to_owned()).side(side).id_salt((name.english(), "room")).enabled(enabled).show(ui, |ui, _| add(ui));
}

/// What a drag on a slider asks for. From `Begin` to `End` it is one step of Undo.
pub enum Slide {
    Begin,
    To(f64),
    End,
    Cancel,
    /// A value that came in one step, as typed into the field.
    Set(f64),
}

/// The number behind a slider.
const SLIDER_NUMBER: f32 = 60.0;
/// The most decimals it shows.
const SLIDER_DECIMALS: usize = 2;

/// A slider with its number behind it, for a row that has its name already. While it is dragged it keeps its own value: `now`, read
/// from the font, lags a frame behind the drag, and the slider would take that for a change from elsewhere and give the drag up.
/// Only the slider is dragged: over the number there is the text cursor.
pub fn slider_in_row<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, now: Now, range: std::ops::RangeInclusive<f64>, enabled: bool) -> Vec<Slide> {
    let label = label.into();
    let id = ui.scope_id().with((label.english(), "dragged"));
    let dragged = ui.data(|data| data.get_temp::<f64>(id));
    let value_now = dragged.or(now.one());
    let (least, most) = (*range.start(), *range.end());
    let (value, number) = match value_now {
        Some(value) => (Mixed::Same(value), Mixed::Same(Some(value))),
        None => (Mixed::Mixed, Mixed::Mixed),
    };
    let length = (ui.available_width() - SLIDER_NUMBER - ui.spacing().item_spacing.x).max(size::control());
    let slider = Slider::new(Bind::given(value), range.clone()).sizing(Sizing::FillWidth).enabled(enabled);
    // Each of these sets a place on an axis, which runs from the left as in the drawing.
    let slid = wide(ui, length, |ui| slider.ltr_axis().tooltip(label.shown().to_owned()).id_salt(label.english().to_owned()).show(ui));
    // Different numbers have no number to step: the field then only takes one for all of them.
    let mixed = value_now.is_none();
    let by_arrow = ui.scope_id().with((label.english(), "step"));
    let steps = value_now.filter(|_| enabled).map(|value| Drag { value, least, most, tenths: true, fraction: false, grows: false });
    let (_, stepped) = scrub::moved(ui, by_arrow, steps);
    let typed = if mixed {
        let field = TextField::new(label.shown().to_owned(), Bind::given(String::new())).enabled(enabled).sizing(Sizing::FillWidth);
        let field = match now.several() {
            Some(several) => field
                .placeholder(several::in_field(ui, several, SLIDER_DECIMALS, "", SLIDER_NUMBER - 2.0 * field::INSET))
                .tooltip(several::hint(&label, several, several::EXACT, "")),
            None => field,
        };
        let out = wide(ui, SLIDER_NUMBER, |ui| field.id_salt((label.english(), "number")).show(ui));
        if enabled {
            field::kept(ui, &out.response, Holds::Number);
        }
        given_by(ui, out.response.id, "", &out.events.committed());
        out.events.committed().and_then(|typed| typed.trim().replace(',', ".").parse::<f64>().ok()).filter(|typed| typed.is_finite())
    } else {
        let (mut response, mut entered) = (None, None);
        let frame = wide(ui, SLIDER_NUMBER, |ui| {
            let frame = Rect::from_min_size(ui.max_rect().min, vec2(SLIDER_NUMBER, size::control()));
            wheel_over(ui, frame, |ui| {
                roomy(ui, &label, enabled, |ui| {
                    let field = NumberField::new(label.shown().to_owned(), Bind::given(number.clone())).range(range.clone()).enabled(enabled);
                    let field = field.sizing(Sizing::FillWidth).label_scrub_only().display_max_decimals(SLIDER_DECIMALS);
                    let out = field.id_salt((label.english(), "number")).show(ui);
                    given_by(ui, out.edit.response.id, "", &out.edit.events.committed());
                    entered = out.edit.events.committed().copied().flatten().or(entered);
                    response = Some(out.edit.response);
                });
            });
            frame
        });
        if let Some(response) = response {
            if enabled {
                field::kept(ui, &response, Holds::Number);
            }
            scrub::arrows(ui, frame, by_arrow, steps, Count::Multiples, false, Some(response.id));
        }
        entered
    };
    let typed = stepped.or(typed);
    let mut asks: Vec<Slide> = typed.map(Slide::Set).into_iter().collect();
    for event in slid.events.iter() {
        match event {
            EditEvent::Begin { .. } => asks.push(Slide::Begin),
            EditEvent::Update { value, .. } => {
                ui.data_mut(|data| data.insert_temp(id, *value));
                asks.push(Slide::To(*value));
            }
            EditEvent::Commit { after, .. } => asks.extend([Slide::To(*after), Slide::End]),
            EditEvent::Cancel { .. } => asks.push(Slide::Cancel),
            EditEvent::Set { after, .. } => asks.push(Slide::Set(*after)),
            _ => {}
        }
    }
    if !ui.input(|input| input.pointer.any_down()) {
        ui.data_mut(|data| data.remove_temp::<f64>(id));
    }
    asks
}

/// A slider alone, thin and pale, for how large something shows; it moves with the pointer. `name` is its tooltip.
pub fn bare_slider<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, value: f64, range: std::ops::RangeInclusive<f64>, width: f32) -> Option<f64> {
    let name = name.into();
    let mut now = value;
    wide(ui, width, |ui| {
        Slider::new(Bind::bound(&mut now), range)
            .sizing(Sizing::FillWidth)
            .tooltip(name.shown().to_owned())
            .id_salt(name.english().to_owned())
            .show(ui);
    });
    (now != value).then_some(now)
}

/// The round **?** at the lower left of a window or dialog with a page in the handbook; `true` when it was pressed.
pub fn help_button(ui: &mut Ui) -> bool {
    let (rect, button) = ui.allocate_exact_size(vec2(size::control(), size::control()), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Help")));
    let look = Look::of(ui);
    let ground = if button.hovered() { look.hover } else { look.paper };
    ui.painter().circle(rect.center(), size::control() / 2.0 - 1.0, ground, egui::Stroke::new(1.0, look.edge));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "?", egui::FontId::proportional(size::WORDS), look.text);
    button.on_hover_text(t("Help")).clicked()
}

/// Call it for each field that keeps its text until it is left, once it is drawn: says what it is about while it has the keys,
/// and that it gave its text, which one that keeps the keys after Return does as well.
pub fn given_by<T>(ui: &Ui, field: Id, of: &str, entered: &Option<T>) {
    if text_focused(ui.ctx(), field) {
        crate::hold(crate::Held::For(of.to_owned()));
    }
    if entered.is_some() {
        crate::give();
    }
}

/// The same for a field whose words its part reads at each key.
pub fn holds_nothing(ui: &Ui, field: Id) {
    if text_focused(ui.ctx(), field) {
        crate::hold(crate::Held::Nothing);
    }
}

/// A field for words.
pub fn text<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, value: &str, enabled: bool, width: f32) -> Option<String> {
    let name = name.into();
    let field = TextField::new(name.shown().to_owned(), Bind::given(value.to_owned()))
        .enabled(enabled)
        .sizing(Sizing::FillWidth)
        .id_salt(name.english().to_owned());
    let out = wide(ui, width, |ui| field.show(ui));
    if enabled {
        field::kept(ui, &out.response, Holds::Words);
    }
    let entered = out.events.committed().cloned();
    given_by(ui, out.response.id, "", &entered);
    entered
}

/// [`text`] with `hint` in gray while it is empty, for at most `limit` characters.
pub fn text_or<'l, 'm>(ui: &mut Ui, name: impl Into<Label<'l>>, value: &str, hint: impl Into<Label<'m>>, limit: usize, width: f32) -> Option<String> {
    let name = name.into();
    let hint = hint.into();
    let field = TextField::new(name.shown().to_owned(), Bind::given(value.to_owned()))
        .placeholder(hint.shown().to_owned())
        .sizing(Sizing::FillWidth)
        .limit(limit)
        .id_salt(name.english().to_owned());
    let out = wide(ui, width, |ui| field.show(ui));
    field::kept(ui, &out.response, Holds::Words);
    let entered = out.events.committed().cloned();
    given_by(ui, out.response.id, "", &entered);
    entered
}

/// A search field: `name` says what it finds and stands in it while it is empty, what is typed stands in `words` at once, and Esc empties it. `focus` puts the cursor in it. `true`
/// when the words changed.
pub fn search<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, words: &mut String, focus: bool, width: f32) -> bool {
    search_entered(ui, name, words, focus, width).0
}

/// [`search`], and whether Return was pressed in the field.
pub fn search_entered<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, words: &mut String, focus: bool, width: f32) -> (bool, bool) {
    let name = name.into();
    let before = words.clone();
    let mut field = TextField::search(name.shown().to_owned(), Bind::bound(&mut *words))
        .placeholder(name.shown().to_owned())
        .sizing(Sizing::FillWidth)
        .limit(256)
        .id_salt(name.english().to_owned());
    if focus {
        field = field.request_focus(FocusRequest::Take);
    }
    let out = wide(ui, width, |ui| field.show(ui));
    field::kept(ui, &out.response, Holds::Search);
    let (changed, entered) = (*words != before, out.submitted);
    holds_nothing(ui, out.response.id);
    (changed, entered)
}

pub fn check<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, on: bool) -> Option<bool> {
    let label = label.into();
    Checkbox::new(Bind::given(on)).label(label.shown().to_owned()).id_salt(label.english().to_owned()).show(ui).events.committed().copied()
}

/// A box to tick whose name stands beside it already: it is said under the pointer and to those who can't see it.
pub fn check_box<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, on: bool) -> Option<bool> {
    let name = name.into();
    Checkbox::new(Bind::given(on)).tooltip(name.shown().to_owned()).id_salt(name.english().to_owned()).show(ui).events.committed().copied()
}

/// Whether Esc was pressed, for a field of egui's own that has the keys.
pub fn field_escape(ui: &Ui) -> bool {
    let pressed = !craft::ui::runtime::keys::escape_places(ui.ctx()).is_empty() || ui.input(|input| input.key_pressed(egui::Key::Escape));
    pressed && !crate::scrub::goes_on(ui.ctx())
}

/// How the typing in a field over a text ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Return: what was typed is entered.
    Entered,
    /// A click elsewhere: entered as well.
    Away,
    /// Esc: the text is what it was before.
    Left,
    /// Tab: entered, and on to the next.
    Next,
    /// ⇧Tab: entered, and back to the one before.
    Previous,
}

/// A field that stands over a text while it is changed, with the focus in it and the old text selected. When it goes on
/// being shown after it was entered, it takes the focus again.
///
/// It is craft's field: with one of egui's own, ⌘A, ⌘C, ⌘X and ⌘V also run the rows of the menu Edit.
pub fn field_in_place<'l>(ui: &mut Ui, rect: Rect, name: impl Into<Label<'l>>, words: &mut String) -> Option<Typed> {
    field_in_place_or(ui, rect, name, "", words)
}

/// [`field_in_place`] with `hint` in gray while it is empty.
pub fn field_in_place_or<'l, 'h>(
    ui: &mut Ui,
    rect: Rect,
    name: impl Into<Label<'l>>,
    hint: impl Into<Label<'h>>,
    words: &mut String,
) -> Option<Typed> {
    let (name, hint) = (name.into(), hint.into());
    // craft draws a section once only to measure it, with everything disabled; a field drawn there gives up the focus.
    if !ui.is_enabled() {
        return None;
    }
    let field = craft::ui::text::rename_field(Bind::bound(words), name.shown()).submits().tab_reports().id_salt(name.english().to_owned());
    let field = if rect.height() < size::control() - 2.0 { field.compact() } else { field };
    let field = if hint.shown().is_empty() { field } else { field.placeholder(hint.shown().to_owned()) };
    let out = field.show_at(ui, rect);
    // Whether the field had the focus when it was drawn last, one frame ago. The first frame it is there it asks for it.
    let (key, frame) = (out.response.id.with("in place"), ui.ctx().cumulative_frame_nr());
    let had = ui.data(|data| data.get_temp::<(u64, bool)>(key)).is_some_and(|(at, had)| had && frame.saturating_sub(at) <= 1);
    let ended = match out.tab {
        _ if out.escaped => Some(Typed::Left),
        Some(true) => Some(Typed::Next),
        Some(false) => Some(Typed::Previous),
        None if out.submitted => Some(Typed::Entered),
        None => (had && out.text_lost_focus).then_some(Typed::Away),
    };
    let has = ended.is_none() && (had || text_focused(ui.ctx(), out.response.id));
    if ended.is_none() && !has {
        let _ = focus::request(ui.ctx(), FocusTarget::Id(out.response.id));
        ui.ctx().request_repaint();
    }
    ui.data_mut(|data| data.insert_temp(key, (frame, has)));
    ended
}

/// [`field_in_place`] for a name: `Some(true)` once what was typed is entered, `Some(false)` when Esc gave it up.
pub fn rename_field(ui: &mut Ui, rect: Rect, name: &mut String) -> Option<bool> {
    field_in_place(ui, rect, "Name", name).map(|typed| typed != Typed::Left)
}

/// The most rows of a list that is shown whole.
pub const SHORT: usize = 12;

/// A menu of choices; gives the place of the one picked. `choices` are texts of the app, or [`Label`]s.
pub fn pick<'l, 'a>(ui: &mut Ui, name: impl Into<Label<'l>>, now: usize, choices: &[impl Clone + Into<Label<'a>>], width: f32) -> Option<usize> {
    pick_parted(ui, name, now, choices, &[], width)
}

/// [`pick`] with a line before each of the choices at `lines`.
pub fn pick_parted<'l, 'a>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    now: usize,
    choices: &[impl Clone + Into<Label<'a>>],
    lines: &[usize],
    width: f32,
) -> Option<usize> {
    let name = name.into();
    let mut entries: Vec<Entry<usize>> = Vec::with_capacity(choices.len() + lines.len());
    for (at, label) in choices.iter().enumerate() {
        if lines.contains(&at) {
            entries.push(Entry::separator());
        }
        entries.push(Entry::new(at, label.clone().into().shown().to_owned()));
    }
    let select = Select::new(name.shown().to_owned(), Bind::given(now), &entries).sizing(Sizing::FillWidth).id_salt(name.english().to_owned());
    // A short list shows all of it, without a scroll bar.
    let select = if entries.len() <= SHORT { select.lists_every_option() } else { select };
    wide(ui, width, |ui| select.show(ui)).events.committed().copied()
}

/// A section of a panel with its heading; it can be folded.
pub fn section<'l>(ui: &mut Ui, heading: impl Into<Label<'l>>, add: impl FnMut(&mut Ui)) {
    let _ = Heading::new(heading).show(ui, add);
}

/// The heading of a section that also says how many things lie in it, and has buttons at its end.
pub struct Heading<'a> {
    name: Label<'a>,
    count: Option<usize>,
    buttons: &'a [HeadingButton<'a>],
    controls: Option<&'a mut dyn FnMut(&mut Ui)>,
}

/// A button at the end of a heading: its icon, what it does, and whether it can be pressed.
pub type HeadingButton<'a> = (&'a str, &'static str, bool);

impl<'a> Heading<'a> {
    /// From the start of a section to its title, past the arrow that folds it.
    const TITLE: f32 = 12.0;
    /// How much wider the bold title is than the same words in the normal weight.
    const BOLD: f32 = 1.06;

    pub fn new(name: impl Into<Label<'a>>) -> Heading<'a> {
        Heading { name: name.into(), count: None, buttons: &[], controls: None }
    }

    /// Stands beside the title, in gray; nothing for 0.
    pub fn count(self, count: usize) -> Self {
        Heading { count: Some(count).filter(|count| *count > 0), ..self }
    }

    pub fn buttons(self, buttons: &'a [HeadingButton<'a>]) -> Self {
        Heading { buttons, ..self }
    }

    /// Draws what stands at the end of the heading where plain buttons don't do, such as a button with a menu.
    pub fn controls(self, controls: &'a mut dyn FnMut(&mut Ui)) -> Self {
        Heading { controls: Some(controls), ..self }
    }

    /// Shows the section with what `add` puts into it; gives the place of the button that was pressed.
    pub fn show(self, ui: &mut Ui, mut add: impl FnMut(&mut Ui)) -> Option<usize> {
        let mut pressed = None;
        let mut section = Section::new(self.name.shown().to_owned()).id_salt(self.name.english().to_owned());
        if self.count.is_some() || !self.buttons.is_empty() || self.controls.is_some() {
            let (room, painter) = (ui.max_rect(), ui.painter().clone());
            let (name, count, buttons) = (self.name.shown().to_owned(), self.count, self.buttons);
            let mut controls = self.controls;
            let pressed = &mut pressed;
            section = section.controls(move |ui, _| {
                let mut middle = ui.max_rect().center().y;
                for (at, (icon, tip, enabled)) in buttons.iter().enumerate() {
                    if icon_button(ui, icon, *tip, *enabled) {
                        *pressed = Some(at);
                    }
                    middle = ui.min_rect().center().y;
                }
                if let Some(controls) = &mut controls {
                    controls(ui);
                    middle = ui.min_rect().center().y;
                }
                let Some(count) = count else { return };
                let font = FontId::proportional(size::WORDS);
                let color = Look::of(ui).quiet;
                let title = painter.layout_no_wrap(name.clone(), font.clone(), color).size().x * Self::BOLD;
                let way = Way::of(room);
                let at = way.pos(egui::pos2(room.left() + Self::TITLE + title + gap::s(), middle));
                painter.text(at, way.anchor(Align2::LEFT_CENTER), count, font, color);
            });
        }
        let _ = section.show(ui, |ui, _| add(ui));
        pressed
    }
}

/// A row of a panel: its name, and the field after it.
pub fn field_row<'l, R>(ui: &mut Ui, name: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::from_start(Align::Center), |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(size::LABEL, size::control()), Sense::hover());
        words(ui, rect, name, Look::of(ui).quiet);
        add(ui)
    })
    .inner
}

/// A short name before a field of a bar.
pub fn caption<'l>(ui: &mut Ui, name: impl Into<Label<'l>>) {
    ui.add_space(gap::xs());
    ui.label(egui::RichText::new(name.into().shown()).font(FontId::proportional(size::SMALL)).color(Look::of(ui).quiet));
}

/// A row of a list that can be chosen, `rect` for its content. Draw the content over the ground it paints.
pub fn list_row(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, chosen: bool, height: f32) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click_and_drag()).union(response);
    let look = Look::of(ui);
    if chosen {
        ui.painter().rect_filled(rect, size::RADIUS, look.chosen);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    (rect.shrink2(vec2(gap::s(), 0.0)), response)
}

/// How much wider the widest of `names` is in the language of the window than in English: a place that fits the English grows by it.
pub fn longer(ui: &Ui, names: &[Label<'_>]) -> f32 {
    let wide = |words: &str| ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size::WORDS), egui::Color32::PLACEHOLDER).size().x;
    let widest = |(shown, english): (f32, f32), name: &Label<'_>| (shown.max(wide(name.shown())), english.max(wide(name.english())));
    let (shown, english) = names.iter().fold((0.0, 0.0), widest);
    (shown - english).max(0.0).ceil()
}

/// One line of words at the start of `rect`, cut with … where it doesn't fit. The `rect` of this and of the functions below is where
/// the line stands on the screen; `align` is for a window that reads from the left, and they turn it themselves.
pub fn words<'l>(ui: &Ui, rect: Rect, text: impl Into<Label<'l>>, colour: egui::Color32) {
    words_in(ui, rect, text, FontId::proportional(size::WORDS), colour, Align2::LEFT_CENTER);
}

/// One line of words in `rect`, cut with … where it doesn't fit.
pub fn words_in<'l>(ui: &Ui, rect: Rect, text: impl Into<Label<'l>>, font: FontId, colour: egui::Color32, align: Align2) {
    let text = text.into();
    let mut job = egui::text::LayoutJob::simple_singleline(text.shown().to_owned(), font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.0));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(in_line(ui, rect, &galley, Way::of(rect).anchor(align)), galley, colour);
}

/// Where a line of words stands in `rect`. The letters of some scripts make its row higher; it stands on the same baseline as
/// the words beside it all the same.
pub fn in_line(ui: &Ui, rect: Rect, galley: &egui::Galley, align: Align2) -> egui::Pos2 {
    let at = align.align_size_within_rect(galley.size(), rect).min;
    let baseline = |galley: &egui::Galley| galley.rows.first().and_then(|row| row.glyphs.first()).map(|glyph| glyph.pos.y);
    let Some(font) = galley.job.sections.first().map(|section| section.format.font_id.clone()) else { return at };
    let usual = ui.fonts_mut(|fonts| fonts.layout_no_wrap("x".to_owned(), FontId::proportional(font.size), egui::Color32::BLACK));
    if galley.rows.len() != 1 || (galley.size().y - usual.size().y).abs() < 0.5 {
        return at;
    }
    let top = align.align_size_within_rect(egui::vec2(galley.size().x, usual.size().y), rect).min.y;
    baseline(&usual).zip(baseline(galley)).map_or(at, |(usual, own)| egui::pos2(at.x, top + usual - own))
}

/// A name in `rect`, cut with … in its middle where it doesn't fit: names of glyphs often differ only at their ends.
pub fn name_in(ui: &Ui, rect: Rect, name: &str, font: FontId, colour: egui::Color32, align: Align2) {
    let laid = |text: String| ui.fonts_mut(|fonts| fonts.layout_no_wrap(text, font.clone(), colour));
    let mut galley = laid(name.to_owned());
    if galley.size().x > rect.width() {
        let letters: Vec<char> = name.chars().collect();
        // The most letters that fit beside the …, half of them from each end.
        let cut = |kept: usize| {
            let start = letters.iter().take(kept.div_ceil(2));
            let end = letters.iter().skip(letters.len().saturating_sub(kept / 2));
            start.chain([&'\u{2026}']).chain(end).collect::<String>()
        };
        let (mut fits, mut over) = (0, letters.len());
        while over.saturating_sub(fits) > 1 {
            let kept = fits.midpoint(over);
            if laid(cut(kept)).size().x > rect.width() {
                over = kept;
            } else {
                fits = kept;
            }
        }
        galley = laid(cut(fits));
    }
    ui.painter().galley(in_line(ui, rect, &galley, Way::of(rect).anchor(align)), galley, colour);
}

/// How the words of a row stand out from others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Plain,
    Bold,
    Italic,
}

/// Like [`words`], bold or in italics.
pub fn words_as<'l>(ui: &Ui, rect: Rect, text: impl Into<Label<'l>>, face: Face, color: egui::Color32) {
    words_as_in(ui, rect, text, face, size::WORDS, color, Align2::LEFT_CENTER);
}

/// Like [`words_in`], bold or in italics and `high` points high.
pub fn words_as_in<'l>(ui: &Ui, rect: Rect, text: impl Into<Label<'l>>, face: Face, high: f32, color: egui::Color32, align: Align2) {
    let text = text.into();
    let format = egui::TextFormat { font_id: font_as(ui, face, high), color, italics: face == Face::Italic, ..Default::default() };
    let mut job = egui::text::LayoutJob::single_section(text.shown().to_owned(), format);
    job.break_on_newline = false;
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.0));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(in_line(ui, rect, &galley, Way::of(rect).anchor(align)), galley, color);
}

/// The font of words in this face, to measure them.
pub fn font_as(ui: &Ui, face: Face, high: f32) -> FontId {
    let bold = egui::FontFamily::Name(craft::ui::fonts::SEMIBOLD.into());
    // A family that isn't installed would end the app.
    let has = face == Face::Bold && ui.ctx().fonts(|fonts| fonts.definitions().families.contains_key(&bold));
    FontId::new(high, if has { bold } else { egui::FontFamily::Proportional })
}

/// Says for this frame that Return has a use of its own in the field that has the keys, such as *Find Next*: the window
/// does not leave the field.
pub fn keep_return(ctx: &Context) {
    let id = keeps_return(ctx);
    ctx.data_mut(|data| data.insert_temp(id, true));
}

/// Whether [`keep_return`] was called in this window of the system since the last call.
pub fn take_keeps_return(ctx: &Context) -> bool {
    let id = keeps_return(ctx);
    ctx.data_mut(|data| data.remove_temp::<bool>(id)).is_some()
}

fn keeps_return(ctx: &Context) -> Id {
    Id::unique(("glyphcraft.keeps-return", ctx.viewport_id()))
}
