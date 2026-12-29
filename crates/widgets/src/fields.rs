//! Fields. Each gives what was entered once it is entered, and shows what it is given: it never changes anything itself.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use craft::behavior::Mixed;
use craft::ui::contract::{Bind, Entry, FieldLayout, GlyphLabel, LabelKind, Props as _, Show as _, ShowContainer as _, SideLabel, Sizing};
use craft::ui::form::Field;
use craft::ui::pickers::ComboBox;
use craft::ui::primitives::{ColorRange, IconSpec, RangeInk, SubmitKey};
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::text::{NumberField, TextField};
use craft_ext::ui::text::text_focused;
use egui::{Align, Color32, FontId, Id, Key, Layout, Rect, Response, Ui, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::dialog::pass_return;
use glyphcraft_kit::field::{self, Holds};
use glyphcraft_kit::scrub::{self, Drag};
use glyphcraft_kit::{Cx, Look, gap, icons, size};

/// What stands in a field whose masters or exports have different values.
pub const SEVERAL: &str = "Multiple Values";
/// The same in a field too short for it.
pub const SEVERAL_SHORT: &str = "Multiple";

/// From the edge of craft's field to its text.
const INSET: f32 = 6.0;
/// The height of one more line in a field of several.
const LINE: f32 = 17.0;
/// The most letters of a field that has no limit of its own.
const MOST: usize = 65_535;

/// A wish for the cursor. It is granted once a field has it; until then the field asks again in each frame, because a window
/// that has just opened doesn't have the keys yet.
#[derive(Clone, Default)]
pub struct Cursor(Rc<Cell<bool>>);

impl Cursor {
    pub fn granted(&self) -> bool {
        self.0.get()
    }
}

/// Room of `width` for a field that fills it.
pub(crate) fn room<R>(ui: &mut Ui, width: f32, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(width.max(1.0), height), Layout::left_to_right(Align::Min), |ui| {
        ui.set_width(width.max(1.0));
        add(ui)
    })
    .inner
}

/// `number` with at most so many decimals and no zeros at the end.
pub fn trimmed(number: f64, decimals: usize) -> String {
    if !number.is_finite() {
        return String::new();
    }
    let text = format!("{number:.decimals$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &*text };
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// The most decimals a number shows while it is edited and in its tooltip.
pub const EXACT: usize = 4;

/// Where a field was when it was drawn last. A number is shown short at rest and exact while it is edited, and the field
/// takes the text it edits in the frame in which it gets the cursor: so that frame has to be known before.
pub(crate) struct Rest(Id);

impl Rest {
    pub(crate) fn of(ui: &Ui, name: &str) -> Rest {
        Rest(ui.scope_id().with((name, "rest")))
    }

    /// Whether the field has the cursor or can get it now, by a press on it or by Tab.
    pub(crate) fn edited(&self, ui: &Ui) -> bool {
        let Some((field, rect)) = ui.data(|data| data.get_temp::<(Id, Rect)>(self.0)) else { return false };
        text_focused(ui.ctx(), field)
            || ui.input(|input| {
                let held = input.pointer.any_down() || input.pointer.any_released();
                input.key_down(Key::Tab) || held && input.pointer.interact_pos().is_some_and(|at| rect.contains(at))
            })
    }

    pub(crate) fn keep(&self, ui: &Ui, field: &Response) {
        ui.data_mut(|data| data.insert_temp(self.0, (field.id, field.rect)));
    }
}

/// A field for words.
pub struct Line<'a> {
    name: &'a str,
    value: Option<&'a str>,
    gray: Option<&'a str>,
    lines: usize,
    most: usize,
    enabled: bool,
    mono: bool,
    cursor: Option<Cursor>,
    of: Option<&'a str>,
    tip: Option<&'a str>,
    icon: Option<&'a str>,
    sign: Option<&'a str>,
    group: bool,
}

impl<'a> Line<'a> {
    /// `None` as `value` says that the things it stands for have different ones.
    pub fn new(name: &'a str, value: Option<&'a str>) -> Line<'a> {
        Line {
            name,
            value,
            gray: None,
            lines: 1,
            most: 4096,
            enabled: true,
            mono: false,
            cursor: None,
            of: None,
            tip: None,
            icon: None,
            sign: None,
            group: false,
        }
    }

    /// What counts while the field is empty, shown in gray.
    pub fn gray(self, gray: &'a str) -> Self {
        Line { gray: Some(gray), ..self }
    }

    /// Several lines.
    pub fn lines(self, lines: usize) -> Self {
        Line { lines: lines.max(1), most: MOST, ..self }
    }

    /// The most letters it takes.
    pub fn most(self, most: usize) -> Self {
        Line { most, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Line { enabled, ..self }
    }

    pub fn mono(self) -> Self {
        Line { mono: true, ..self }
    }

    /// Puts the cursor into it, once.
    pub fn cursor(self, cursor: Option<Cursor>) -> Self {
        Line { cursor, ..self }
    }

    /// What the field is about: words typed for one thing are given before another is shown.
    pub fn of(self, of: &'a str) -> Self {
        Line { of: Some(of), ..self }
    }

    /// What the pointer finds out over it.
    pub fn tip(self, tip: &'a str) -> Self {
        Line { tip: Some(tip), ..self }
    }

    /// An icon of the app inside the field, before the words.
    pub fn icon(self, icon: &'a str) -> Self {
        Line { icon: Some(icon), ..self }
    }

    /// The same with a short word, such as `U+`.
    pub fn sign(self, sign: &'a str) -> Self {
        Line { sign: Some(sign), ..self }
    }

    /// The name of a kerning group: `@o` in the color of groups, without the sign while it is edited. Empty, it says *Group*.
    pub fn group(self) -> Self {
        Line { group: true, gray: Some("Group"), ..self }
    }

    /// The height it takes.
    pub fn height(&self) -> f32 {
        page_height(self.lines)
    }

    pub fn show(self, ui: &mut Ui, width: f32) -> Option<String> {
        let rest = self.group.then(|| Rest::of(ui, self.name));
        let marked = rest.as_ref().is_some_and(|rest| !rest.edited(ui));
        let shown = |value: &str| if marked && !value.is_empty() { format!("@{value}") } else { value.to_owned() };
        let value = self.value.map_or(Mixed::Mixed, |value| Mixed::Same(shown(value)));
        let gray = if self.value.is_none() { SEVERAL } else { self.gray.unwrap_or("") };
        let height = self.height();
        let mut field = TextField::new(self.name.to_owned(), Bind::given(value))
            .enabled(self.enabled)
            .sizing(Sizing::FillWidth)
            .limit(self.most)
            .placeholder(gray.to_owned())
            .id_salt(self.name.to_owned());
        if self.lines > 1 {
            field = field.lines(self.lines).max_lines(self.lines);
        }
        if self.mono {
            field = field.mono();
        }
        if let Some(of) = self.of {
            field = field.edit_target(of);
        }
        if let Some(tip) = self.tip {
            field = field.tooltip(tip.to_owned());
        }
        if let Some(icon) = self.icon {
            field = field.leading(IconSpec::svg(icons::id(icon)));
        }
        if let Some(sign) = self.sign {
            field = field.prefix(sign.to_owned());
        }
        if marked {
            field = field.color_ranges(|text| vec![ColorRange::new(0..text.len(), RangeInk::Accent)]);
        }
        // What is typed takes the place of the text, as in a field reached with Tab.
        if self.cursor.is_some() && self.lines == 1 {
            field = field.select_on_focus().select_all(true);
        }
        let out = room(ui, width, height, |ui| field.show(ui));
        if let Some(rest) = &rest {
            rest.keep(ui, &out.response);
        }
        if let Some(cursor) = &self.cursor {
            grant(ui, cursor, &out.response);
        }
        if self.enabled && self.lines == 1 {
            field::kept(ui, &out.response, Holds::Words);
        }
        let entered = out.events.committed().cloned();
        if self.group { entered.map(|name| name.trim().trim_start_matches('@').to_owned()) } else { entered }
    }
}

/// Gives the field the cursor, if the wish is still open.
pub(crate) fn grant(ui: &Ui, cursor: &Cursor, response: &egui::Response) {
    if cursor.granted() {
        return;
    }
    // A click elsewhere is a wish of the person, which comes first.
    // The text inside the field has the cursor, not the field.
    if text_focused(ui.ctx(), response.id) || ui.input(|input| input.pointer.any_pressed()) {
        cursor.0.set(true);
    } else {
        let _ = focus::request(ui.ctx(), FocusTarget::Id(response.id));
        ui.ctx().request_repaint();
    }
}

/// A field whose words are read while they are typed, such as what a dialog shows results for. It has the magnifier of a
/// search, and `gray` stands in it while it is empty. Unlike a search field it leaves Esc to its dialog.
pub fn finding(ui: &mut Ui, name: &str, words: &mut String, gray: &str, cursor: &Cursor, width: f32) {
    let field = live(name, words, gray, MOST).leading(IconSpec::svg(icons::id("search")));
    let out = room(ui, width, size::CONTROL, |ui| field.show(ui));
    grant(ui, cursor, &out.response);
}

/// A search through a list, with the magnifier and a × while something is typed. Esc empties it first; when it is empty, Esc is
/// the dialog's.
pub fn searching(ui: &mut Ui, name: &str, words: &mut String, gray: &str, cursor: &Cursor, width: f32) {
    let field = TextField::search(name.to_owned(), Bind::bound(words)).sizing(Sizing::FillWidth).limit(MOST);
    let field = field.placeholder(gray.to_owned()).id_salt(name.to_owned());
    let out = room(ui, width, size::CONTROL, |ui| field.show(ui));
    grant(ui, cursor, &out.response);
    field::kept(ui, &out.response, Holds::Search);
}

/// The same as [`finding`] without the magnifier and for at most `most` letters. The cursor goes into it if there is a wish for it.
pub fn typing(ui: &mut Ui, name: &str, words: &mut String, gray: &str, most: usize, cursor: Option<&Cursor>, width: f32) {
    let field = live(name, words, gray, most);
    let out = room(ui, width, size::CONTROL, |ui| field.show(ui));
    if let Some(cursor) = cursor {
        grant(ui, cursor, &out.response);
    }
    field::kept(ui, &out.response, Holds::Words);
}

/// The same for a text of `lines` lines, which scrolls inside when it is longer.
pub fn page(ui: &mut Ui, name: &str, words: &mut String, gray: &str, most: usize, lines: usize, width: f32) {
    let lines = lines.max(1);
    let field = live(name, words, gray, most).lines(lines).max_lines(lines);
    room(ui, width, page_height(lines), |ui| field.show(ui));
}

/// [`page`] for a text of glyph names, of which those in `wrong` are red.
pub fn names_page(ui: &mut Ui, name: &str, words: &mut String, lines: usize, most: usize, wrong: HashSet<String>, width: f32) {
    let lines = lines.max(1);
    let ranges = move |text: &str| {
        let mut ranges = Vec::new();
        for word in text.split_whitespace().filter(|word| wrong.contains(*word)) {
            // A word of the text knows its place in it by its address.
            let from = (word.as_ptr() as usize).saturating_sub(text.as_ptr() as usize);
            ranges.push(ColorRange::new(from..from.saturating_add(word.len()), RangeInk::Bad));
        }
        ranges
    };
    let field = live(name, words, "", most).lines(lines).max_lines(lines).color_ranges(ranges);
    room(ui, width, page_height(lines), |ui| field.show(ui));
}

/// The same as [`typing`] for a text of `lines` lines in which Return stays with the dialog; ⇧Return begins a new line.
pub fn typing_lines(ui: &mut Ui, name: &str, words: &mut String, gray: &str, lines: usize, cursor: &Cursor, width: f32) {
    let lines = lines.max(1);
    let field = live(name, words, gray, MOST).lines(lines).max_lines(lines).submits().submit_key(SubmitKey::Enter);
    let out = room(ui, width, page_height(lines), |ui| field.show(ui));
    grant(ui, cursor, &out.response);
    if out.submitted {
        pass_return(ui);
    }
}

/// The height of [`page`].
pub fn page_height(lines: usize) -> f32 {
    size::CONTROL + LINE * lines.saturating_sub(1) as f32
}

fn live<'a>(name: &str, words: &'a mut String, gray: &str, most: usize) -> TextField<'a> {
    TextField::new(name.to_owned(), Bind::bound(words)).sizing(Sizing::FillWidth).limit(most).placeholder(gray.to_owned()).id_salt(name.to_owned())
}

/// How wide the place of an icon or a sign inside a field is, from the field's edge.
pub(crate) const HOLD: f32 = size::ICON + gap::S;

/// Where a number is held to drag it.
#[derive(Clone, Copy)]
enum Hold {
    None,
    /// The icon or the sign inside the field, so wide.
    Before(f32),
    /// The unit behind the number.
    Unit,
    /// A sign outside the field.
    At(Rect),
}

/// A field for a number. One with an icon, a sign or another place to hold is dragged there; over the number there is the text
/// cursor.
pub struct Num<'a> {
    name: &'a str,
    value: Mixed<Option<f64>>,
    enabled: bool,
    auto: bool,
    follows: bool,
    digits: usize,
    decimals: Option<usize>,
    rest: Option<usize>,
    unit: Option<&'a str>,
    of: Option<&'a str>,
    before: Option<GlyphLabel>,
    hold: Hold,
    least: f64,
    most: f64,
    grows: bool,
    fraction: bool,
    empty: Option<f64>,
    /// The text in the field and its place, once it is drawn, and where the field begins.
    text: Cell<Option<(Id, Rect)>>,
    left: Cell<f32>,
    live: bool,
    signed: bool,
    cursor: Option<Cursor>,
    tip: Option<&'a str>,
    centred: bool,
    hands_back: bool,
}

impl<'a> Num<'a> {
    pub fn new(name: &'a str, value: f64) -> Num<'a> {
        Num::with(name, Mixed::Same(Some(value)))
    }

    /// `None` says that the things it stands for have different ones.
    pub fn shared(name: &'a str, value: Option<f64>) -> Num<'a> {
        Num::with(name, value.map_or(Mixed::Mixed, |value| Mixed::Same(Some(value))))
    }

    /// An empty field that says *Auto*: the app works the number out.
    pub fn auto(name: &'a str) -> Num<'a> {
        Num { auto: true, ..Num::with(name, Mixed::Same(None)) }
    }

    fn with(name: &'a str, value: Mixed<Option<f64>>) -> Num<'a> {
        Num {
            name,
            value,
            enabled: true,
            auto: false,
            follows: false,
            digits: 0,
            decimals: None,
            rest: None,
            unit: None,
            of: None,
            before: None,
            hold: Hold::None,
            least: f64::MIN,
            most: f64::MAX,
            grows: false,
            fraction: false,
            empty: None,
            text: Cell::new(None),
            left: Cell::new(0.0),
            live: false,
            signed: false,
            cursor: None,
            tip: None,
            centred: false,
            hands_back: false,
        }
    }

    /// `None` leaves the field empty.
    pub fn maybe(name: &'a str, value: Option<f64>) -> Num<'a> {
        Num::with(name, Mixed::Same(value))
    }

    /// An icon of the app inside the field, before the number. A drag on it changes the number.
    pub fn icon(self, icon: &str) -> Self {
        Num { before: Some(GlyphLabel::icon(IconSpec::svg(icons::id(icon)))), hold: Hold::Before(HOLD), ..self }
    }

    /// The same with a short word, such as `X`.
    pub fn sign(self, sign: &str) -> Self {
        let wide = gap::S + gap::S + 7.0 * sign.chars().count() as f32;
        Num { before: Some(GlyphLabel::text(sign.to_owned())), hold: Hold::Before(wide), ..self }
    }

    /// A drag on its unit changes the number.
    pub fn by_unit(self) -> Self {
        Num { hold: Hold::Unit, ..self }
    }

    /// A drag on what stands at `sign`, outside the field, changes the number: `ui.min_rect()` for the icon a row begins with.
    pub fn held(self, sign: Rect) -> Self {
        Num { hold: Hold::At(sign), ..self }
    }

    /// How far a drag goes.
    pub fn between(self, least: f64, most: f64) -> Self {
        Num { least, most, ..self }
    }

    /// The larger the number, the larger the steps of a drag, as for a zoom; a drag upwards counts as well.
    pub fn grows(self) -> Self {
        Num { grows: true, ..self }
    }

    /// A drag keeps the fraction of the number, as for a place: the middle of a box can lie on a half.
    pub fn keeps_fraction(self) -> Self {
        Num { fraction: true, ..self }
    }

    /// Where a drag begins while the field is empty.
    pub fn from_empty(self, number: f64) -> Self {
        Num { empty: Some(number), ..self }
    }

    /// The most decimals it shows; it keeps the number whole.
    pub fn decimals(self, decimals: usize) -> Self {
        Num { decimals: Some(decimals), ..self }
    }

    /// The most decimals it shows while it isn't edited. The exact number stands in its tooltip.
    pub fn rest(self, decimals: usize) -> Self {
        Num { rest: Some(decimals), ..self }
    }

    /// Puts the cursor into it, once.
    pub fn cursor(self, cursor: Option<Cursor>) -> Self {
        Num { cursor, ..self }
    }

    /// What stands behind the number: `°`, `%`.
    pub fn unit(self, unit: &'a str) -> Self {
        Num { unit: Some(unit), ..self }
    }

    /// What the field is about: a number typed for one thing is given before another is shown.
    pub fn of(self, of: &'a str) -> Self {
        Num { of: Some(of), ..self }
    }

    /// The number comes from elsewhere, and stands in parentheses until one is entered here.
    pub fn follows(self, follows: bool) -> Self {
        Num { follows, ..self }
    }

    /// A change: what is above zero has a `+` before it.
    pub fn signed(self) -> Self {
        Num { signed: true, ..self }
    }

    /// Fills a whole number with zeros at the left up to so many digits.
    pub fn digits(self, digits: usize) -> Self {
        Num { digits, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Num { enabled, ..self }
    }

    /// The number and its unit stand in the middle of the field, as between two buttons.
    pub fn centred(self) -> Self {
        Num { centred: true, ..self }
    }

    /// Return leaves the field, so that the keys go to the canvas again: for a field that stands on it.
    pub fn hands_back(self) -> Self {
        Num { hands_back: true, ..self }
    }

    /// What the pointer over the field tells, in place of its name.
    pub fn tip(self, tip: &'a str) -> Self {
        Num { tip: Some(tip), ..self }
    }

    /// What was entered; an emptied field gives nothing and shows its number again.
    pub fn show(self, ui: &mut Ui, width: f32) -> Option<f64> {
        self.entered(ui, width).flatten()
    }

    /// The number at each key that is typed, and the old one again when Esc gives it up.
    pub fn live(self, ui: &mut Ui, width: f32) -> Option<f64> {
        Num { live: true, ..self }.show(ui, width)
    }

    /// What was entered; `Some(None)` when the field was emptied.
    pub fn entered(mut self, ui: &mut Ui, width: f32) -> Option<Option<f64>> {
        let (id, drag) = (Num::id(ui, self.name), self.drag());
        let (shown, dragged) = scrub::moved(ui, id, drag);
        if shown.is_some() {
            self.value = Mixed::Same(shown);
        }
        let entered = self.shown(ui, width);
        if let (Some((text, inner)), true) = (self.text.get(), drag.is_some() || shown.is_some()) {
            let left = self.left.get();
            let hold = match self.hold {
                Hold::None => Rect::NOTHING,
                Hold::Before(wide) => Rect::from_x_y_ranges(left..=left + wide, inner.y_range()),
                Hold::Unit => self.unit_place(ui, inner),
                Hold::At(sign) => sign,
            };
            scrub::grip(ui, hold, id, self.tip.unwrap_or(self.name), drag, Some(text));
        }
        dragged.map(Some).or(entered)
    }

    /// Whether the field `name`, shown in this `ui`, is dragged: a part that shows another field for several numbers keeps this one
    /// until the drag is over.
    pub fn dragged(ui: &Ui, name: &str) -> bool {
        scrub::holds(ui, Num::id(ui, name))
    }

    fn id(ui: &Ui, name: &str) -> Id {
        ui.scope_id().with((name, "drag"))
    }

    /// What a drag may do now; nothing where the numbers differ.
    fn drag(&self) -> Option<Drag> {
        let value = match self.value {
            _ if !self.enabled || matches!(self.hold, Hold::None) => return None,
            Mixed::Same(value) => value.or(self.empty)?,
            Mixed::Mixed => return None,
        };
        let tenths = self.digits == 0 && self.decimals != Some(0);
        value.is_finite().then_some(Drag { value, least: self.least, most: self.most, tenths, fraction: self.fraction, grows: self.grows })
    }

    /// Where the unit stands in the field.
    fn unit_place(&self, ui: &Ui, field: Rect) -> Rect {
        let unit = self.unit.unwrap_or("");
        let wide = |text: &str| {
            let text = ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), FontId::proportional(size::WORDS), Color32::BLACK));
            text.size().x
        };
        let decimals = self.decimals.filter(|_| !self.centred).unwrap_or(EXACT);
        let number = |value: f64| format!("{}{unit}", trimmed(value, decimals));
        let end = match self.value {
            Mixed::Same(Some(value)) if self.centred => field.center().x + wide(&number(value)) / 2.0,
            // craft writes the unit right behind the number, from the start of the field.
            Mixed::Same(Some(value)) => field.left() + INSET + wide(&number(value)),
            _ => field.right() - gap::XS,
        };
        Rect::from_x_y_ranges(end - wide(unit) - gap::XS / 2.0..=(end + gap::XS).min(field.right()), field.y_range())
    }

    fn shown(&mut self, ui: &mut Ui, width: f32) -> Option<Option<f64>> {
        let Some(before) = self.before.take() else {
            return room(ui, width, size::CONTROL, |ui| self.field(ui));
        };
        let side = SideLabel::new().kind(LabelKind::Glyph(before)).layout(FieldLayout::Inside);
        room(ui, width, size::CONTROL, |ui| {
            self.left.set(ui.max_rect().left());
            // craft may run the body more than once; only one run reads the input.
            let mut entered = None;
            let _ = Field::new(self.name.to_owned()).side(side).id_salt(self.name.to_owned()).enabled(self.enabled).show(ui, |ui, _| {
                entered = self.field(ui).or(entered);
            });
            entered
        })
    }

    fn field(&self, ui: &mut Ui) -> Option<Option<f64>> {
        let digits = self.digits;
        let mut field = NumberField::new(self.name.to_owned(), Bind::given(self.value.clone()))
            .enabled(self.enabled)
            .automatic(self.auto)
            .derived(self.follows)
            .sizing(Sizing::FillWidth)
            .label_scrub_only()
            .id_salt(self.name.to_owned());
        let rest = Rest::of(ui, self.name);
        let decimals = if self.rest.is_some() && !rest.edited(ui) { self.rest } else { self.decimals.or(self.rest.map(|_| EXACT)) };
        if let Some(decimals) = decimals {
            field = field.display_max_decimals(decimals);
        }
        if let (Some(short), Mixed::Same(Some(value))) = (self.rest, &self.value) {
            let (short, exact) = (trimmed(*value, short), trimmed(*value, EXACT));
            let unit = self.unit.unwrap_or("");
            field = field.tooltip(if short == exact { self.name.to_owned() } else { format!("{}: {exact}{unit}", self.name) });
        } else if self.rest.is_some() {
            field = field.tooltip(self.name.to_owned());
        }
        if let Some(tip) = self.tip {
            field = field.tooltip(tip.to_owned());
        }
        // craft centres a number in the face for code alone: a centred field leaves its own text empty at rest, and the
        // number with its unit is drawn over it below.
        if let Some(unit) = self.unit.filter(|_| !self.centred) {
            field = field.unit(unit.to_owned());
        }
        if let Some(of) = self.of {
            field = field.edit_target(of);
        }
        if digits > 0 {
            field = field.format(move |value| format!("{value:0digits$}"));
        }
        if self.signed {
            field = field.format(|value| if value > 0.0 { format!("+{}", trimmed(value, EXACT)) } else { trimmed(value, EXACT) });
        }
        if self.centred {
            field = field.format(|_| String::new());
        }
        // Read before the field takes the key.
        let enter = self.hands_back && ui.input(|input| input.key_pressed(Key::Enter));
        let out = field.show(ui);
        if enter {
            give_back(ui, out.edit.response.id, out.edit.events.committed().is_some());
        }
        if let (true, Mixed::Same(Some(value)), false) = (self.centred, &self.value, text_focused(ui.ctx(), out.edit.response.id)) {
            let look = Look::of(ui);
            let color = if self.enabled { look.text } else { look.pale };
            // A long number is cut short of the sign, never drawn over it.
            let mut room = out.edit.response.rect;
            if let Hold::Before(wide) = self.hold {
                room.min.x = room.min.x.max(self.left.get() + wide - gap::S / 2.0);
            }
            // It loses decimals until it fits; only one too long even without them is cut.
            let font = FontId::proportional(size::WORDS);
            let written = |decimals| format!("{}{}", trimmed(*value, decimals), self.unit.unwrap_or(""));
            let fits = |text: &String| ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.clone(), font.clone(), color)).size().x <= room.width();
            let most = self.rest.unwrap_or(EXACT);
            let text = (0..=most).rev().map(written).find(fits).unwrap_or_else(|| written(0));
            words_in(ui, room, &text, FontId::proportional(size::WORDS), color, egui::Align2::CENTER_CENTER);
        }
        rest.keep(ui, &out.edit.response);
        if self.enabled {
            field::kept(ui, &out.edit.response, Holds::Number);
        }
        self.text.set(Some((out.edit.response.id, out.edit.response.rect)));
        if let Some(cursor) = &self.cursor {
            grant(ui, cursor, &out.edit.response);
        }
        if self.live {
            return out.edit.events.iter().filter_map(|event| event.landed().copied()).next_back();
        }
        out.edit.events.committed().copied()
    }
}

/// A size entered into the field `name`: one of 0 or less changes nothing, and the status line says so.
pub fn above_zero(cx: &Cx<'_>, name: &str, entered: Option<f64>) -> Option<f64> {
    let new = entered?;
    if new > 0.0 {
        return Some(new);
    }
    cx.say(format!("{name} must be more than 0"));
    None
}

/// The same for a scale, which below 0 flips.
pub fn not_zero(cx: &Cx<'_>, name: &str, entered: Option<f64>) -> Option<f64> {
    let new = entered?;
    if new != 0.0 {
        return Some(new);
    }
    cx.say(format!("{name} can’t be 0"));
    None
}

/// A field for words with a menu of the usual ones.
pub struct Combo<'a> {
    name: &'a str,
    value: Option<&'a str>,
    gray: &'a str,
    usual: &'a [String],
    hands_back: bool,
}

impl<'a> Combo<'a> {
    /// `None` as `value` says that the things it stands for have different ones.
    pub fn new(name: &'a str, value: Option<&'a str>, usual: &'a [String]) -> Combo<'a> {
        Combo { name, value, gray: "", usual, hands_back: false }
    }

    /// As [`Num::hands_back`].
    pub fn hands_back(self) -> Self {
        Combo { hands_back: true, ..self }
    }

    /// What counts while the field is empty, shown in gray.
    pub fn gray(self, gray: &'a str) -> Self {
        Combo { gray, ..self }
    }

    pub fn show(self, ui: &mut Ui, width: f32) -> Option<String> {
        let entries: Vec<Entry<String>> = self.usual.iter().map(|words| Entry::new(words.clone(), words.clone())).collect();
        let gray = if self.value.is_none() { SEVERAL } else { self.gray };
        let field = ComboBox::new(self.name.to_owned(), Bind::given(self.value.unwrap_or_default().to_owned()), &entries)
            .placeholder(gray.to_owned())
            .sizing(Sizing::FillWidth)
            .id_salt(self.name.to_owned());
        let enter = self.hands_back && ui.input(|input| input.key_pressed(Key::Enter));
        let out = room(ui, width, size::CONTROL, |ui| field.show(ui));
        let entered = out.edit.events.committed().cloned();
        if enter {
            give_back(ui, out.edit.response.id, entered.is_some());
        }
        entered
    }
}

/// Takes the keys from the field a Return was typed into.
fn give_back(ui: &Ui, field: Id, entered: bool) {
    if entered || text_focused(ui.ctx(), field) {
        ui.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
    }
}
