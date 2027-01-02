//! Fields. Each gives what was entered once it is entered, and shows what it is given: it never changes anything itself.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::{Mixed, NumberCodec};
use craft::ui::contract::{Bind, Entry, FieldLayout, GlyphLabel, LabelKind, Props as _, Show as _, ShowContainer as _, SideLabel, Sizing};
use craft::ui::form::Field;
use craft::ui::pickers::ComboBox;
use craft::ui::primitives::{ColorRange, IconSpec, RangeInk, SubmitKey};
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::text::{NumberField, TextField};
use craft_ext::ui::text::text_focused;
use egui::{Align, Color32, FontId, Id, Key, Rect, Response, Sense, Ui, vec2};
use glyphcraft_engine_core::field_text::parse_number;
use glyphcraft_geom::Several;
use glyphcraft_kit::controls::{given_by, holds_nothing, wheel_over};
use glyphcraft_kit::dialog::pass_return;
use glyphcraft_kit::field::{self, Holds, INSET};
use glyphcraft_kit::scrub::{self, Count, Drag};
use glyphcraft_kit::several;
pub use glyphcraft_kit::several::{EXACT, trimmed};
use glyphcraft_kit::tongue::{Label, t};
use glyphcraft_kit::{Cx, Now, fill, gap, icons, size, way};

/// What stands in a field for words whose masters or exports have different ones.
pub const SEVERAL: &str = "Multiple Values";
/// The same in a field too short for it.
pub const SEVERAL_SHORT: &str = "Multiple";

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

/// Room of `width` for a field that fills it, and for what stands before it.
pub(crate) fn room<R>(ui: &mut Ui, width: f32, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(width.max(1.0), height), way::from_start(Align::Min), |ui| {
        ui.set_width(width.max(1.0));
        add(ui)
    })
    .inner
}

/// The most decimals the ends of a range show where the field says nothing of its decimals.
const RANGE_DECIMALS: usize = 2;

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
    name: Label<'a>,
    value: Option<&'a str>,
    gray: Option<Label<'a>>,
    lines: usize,
    most: usize,
    enabled: bool,
    mono: bool,
    cursor: Option<Cursor>,
    of: Option<&'a str>,
    tip: Option<Label<'a>>,
    icon: Option<&'a str>,
    sign: Option<&'a str>,
    group: bool,
    indented: bool,
    own_menu: bool,
}

impl<'a> Line<'a> {
    /// `None` as `value` says that the things it stands for have different ones.
    pub fn new(name: impl Into<Label<'a>>, value: Option<&'a str>) -> Line<'a> {
        Line {
            name: name.into(),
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
            indented: false,
            own_menu: false,
        }
    }

    /// What counts while the field is empty, shown in gray.
    pub fn gray(self, gray: impl Into<Label<'a>>) -> Self {
        Line { gray: Some(gray.into()), ..self }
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
    pub fn tip(self, tip: impl Into<Label<'a>>) -> Self {
        Line { tip: Some(tip.into()), ..self }
    }

    /// Begins where a field with an icon before it does, in a column with such fields.
    pub fn indented(self) -> Self {
        Line { indented: true, ..self }
    }

    /// The caller hangs a menu of its own on the field, in the place of the one to edit its words.
    pub fn own_menu(self) -> Self {
        Line { own_menu: true, ..self }
    }

    /// An icon of the app left of the field.
    pub fn icon(self, icon: &'a str) -> Self {
        Line { icon: Some(icon), ..self }
    }

    /// A short word inside the field, before the words, such as `U+`.
    pub fn sign(self, sign: &'a str) -> Self {
        Line { sign: Some(sign), ..self }
    }

    /// The name of a kerning group: `@o` in the color of groups, without the sign while it is edited. Empty, it says *Group*.
    pub fn group(self) -> Self {
        Line { group: true, gray: Some("Group".into()), ..self }
    }

    /// The height it takes.
    pub fn height(&self) -> f32 {
        page_height(self.lines)
    }

    pub fn show(self, ui: &mut Ui, width: f32) -> Option<String> {
        self.shown(ui, width).0
    }

    /// [`Line::show`], with what the field answers to the pointer, for a menu on it.
    pub fn shown(self, ui: &mut Ui, width: f32) -> (Option<String>, egui::Response) {
        let rest = self.group.then(|| Rest::of(ui, self.name.english()));
        let marked = rest.as_ref().is_some_and(|rest| !rest.edited(ui));
        let shown = |value: &str| if marked && !value.is_empty() { format!("@{value}") } else { value.to_owned() };
        let value = self.value.map_or(Mixed::Mixed, |value| Mixed::Same(shown(value)));
        let gray = if self.value.is_none() { t(SEVERAL) } else { self.gray.as_deref().unwrap_or("") };
        let height = self.height();
        let mut field = TextField::new(self.name.shown().to_owned(), Bind::given(value))
            .enabled(self.enabled)
            .sizing(Sizing::FillWidth)
            .limit(self.most)
            .placeholder(gray.to_owned())
            .id_salt(self.name.english().to_owned());
        if self.lines > 1 {
            field = field.lines(self.lines).max_lines(self.lines);
        }
        if self.mono {
            field = field.mono();
        }
        if let Some(of) = self.of {
            field = field.edit_target(of);
        }
        if let Some(tip) = &self.tip {
            field = field.tooltip(tip.shown().to_owned());
        }
        if let Some(sign) = self.sign {
            // It belongs in front of the value in every window: `U+0041`.
            field = field.prefix(sign.to_owned()).ltr_axis();
        }
        if self.own_menu {
            field = field.own_context_menu();
        }
        if marked {
            field = field.color_ranges(|text| vec![ColorRange::new(0..text.len(), RangeInk::Accent)]);
        }
        // What is typed takes the place of the text, as in a field reached with Tab.
        if self.cursor.is_some() && self.lines == 1 {
            field = field.select_on_focus().select_all(true);
        }
        let out = if self.icon.is_some() || self.indented {
            room(ui, width, height, |ui| {
                let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
                let mark = scrub::mark(ui, self.icon, None, self.enabled);
                if self.icon.is_some() {
                    ui.interact(mark, ui.scope_id().with((self.name.english(), "hint")), Sense::hover())
                        .on_hover_text(self.tip.as_deref().unwrap_or(self.name.shown()));
                }
                ui.spacing_mut().item_spacing.x = spacing;
                room(ui, width - mark.width(), height, |ui| field.show(ui))
            })
        } else {
            room(ui, width, height, |ui| field.show(ui))
        };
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
        given_by(ui, out.response.id, self.of.unwrap_or_default(), &entered);
        let entered = if self.group { entered.map(|name| name.trim().trim_start_matches('@').to_owned()) } else { entered };
        (entered, out.response)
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
pub fn finding<'n, 'g>(ui: &mut Ui, name: impl Into<Label<'n>>, words: &mut String, gray: impl Into<Label<'g>>, cursor: &Cursor, width: f32) {
    let field = live(&name.into(), words, &gray.into(), MOST).leading(IconSpec::svg(icons::id("search")));
    let out = room(ui, width, size::control(), |ui| field.show(ui));
    holds_nothing(ui, out.response.id);
    grant(ui, cursor, &out.response);
}

/// A search through a list, with the magnifier and a × while something is typed. Esc empties it first; when it is empty, Esc is
/// the dialog's.
pub fn searching<'n, 'g>(ui: &mut Ui, name: impl Into<Label<'n>>, words: &mut String, gray: impl Into<Label<'g>>, cursor: &Cursor, width: f32) {
    let (name, gray) = (name.into(), gray.into());
    let field = TextField::search(name.shown().to_owned(), Bind::bound(words)).sizing(Sizing::FillWidth).limit(MOST);
    let field = field.placeholder(gray.shown().to_owned()).id_salt(name.english().to_owned());
    let out = room(ui, width, size::control(), |ui| field.show(ui));
    holds_nothing(ui, out.response.id);
    grant(ui, cursor, &out.response);
    field::kept(ui, &out.response, Holds::Search);
}

/// The same as [`finding`] without the magnifier and for at most `most` letters. The cursor goes into it if there is a wish for it.
pub fn typing<'n, 'g>(
    ui: &mut Ui,
    name: impl Into<Label<'n>>,
    words: &mut String,
    gray: impl Into<Label<'g>>,
    most: usize,
    cursor: Option<&Cursor>,
    width: f32,
) {
    let field = live(&name.into(), words, &gray.into(), most);
    let out = room(ui, width, size::control(), |ui| field.show(ui));
    if let Some(cursor) = cursor {
        grant(ui, cursor, &out.response);
    }
    holds_nothing(ui, out.response.id);
    field::kept(ui, &out.response, Holds::Words);
}

/// The same for a text of `lines` lines, which scrolls inside when it is longer.
pub fn page<'n, 'g>(ui: &mut Ui, name: impl Into<Label<'n>>, words: &mut String, gray: impl Into<Label<'g>>, most: usize, lines: usize, width: f32) {
    let lines = lines.max(1);
    let field = live(&name.into(), words, &gray.into(), most).lines(lines).max_lines(lines);
    let out = room(ui, width, page_height(lines), |ui| field.show(ui));
    holds_nothing(ui, out.response.id);
}

/// [`page`] for a text of glyph names, of which those in `wrong` are red.
pub fn names_page<'n>(ui: &mut Ui, name: impl Into<Label<'n>>, words: &mut String, lines: usize, most: usize, wrong: HashSet<String>, width: f32) {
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
    let field = live(&name.into(), words, &"".into(), most).lines(lines).max_lines(lines).color_ranges(ranges);
    let out = room(ui, width, page_height(lines), |ui| field.show(ui));
    holds_nothing(ui, out.response.id);
}

/// The same as [`typing`] for a text of `lines` lines in which Return stays with the dialog; ⇧Return begins a new line.
pub fn typing_lines<'n, 'g>(
    ui: &mut Ui,
    name: impl Into<Label<'n>>,
    words: &mut String,
    gray: impl Into<Label<'g>>,
    lines: usize,
    cursor: &Cursor,
    width: f32,
) {
    let lines = lines.max(1);
    let field = live(&name.into(), words, &gray.into(), MOST).lines(lines).max_lines(lines).submits().submit_key(SubmitKey::Enter);
    let out = room(ui, width, page_height(lines), |ui| field.show(ui));
    holds_nothing(ui, out.response.id);
    grant(ui, cursor, &out.response);
    if out.submitted {
        pass_return(ui);
    }
}

/// The height of [`page`].
pub fn page_height(lines: usize) -> f32 {
    size::control() + LINE * lines.saturating_sub(1) as f32
}

fn live<'a>(name: &Label<'_>, words: &'a mut String, gray: &Label<'_>, most: usize) -> TextField<'a> {
    let field = TextField::new(name.shown().to_owned(), Bind::bound(words)).sizing(Sizing::FillWidth).limit(most);
    field.placeholder(gray.shown().to_owned()).id_salt(name.english().to_owned())
}

/// Where a number is held to drag it.
#[derive(Clone, Copy)]
enum Hold {
    None,
    /// The icon or the sign left of the field.
    Before,
    /// The unit behind the number.
    Unit,
    /// A sign outside the field.
    At(Rect),
}

/// A field for a number, with two arrows that step it. One with an icon, a sign or another place to hold is dragged there;
/// over the number there is the text cursor.
pub struct Num<'a> {
    name: Label<'a>,
    value: Mixed<Option<f64>>,
    enabled: bool,
    auto: bool,
    follows: bool,
    digits: usize,
    decimals: Option<usize>,
    rest: Option<usize>,
    unit: Option<&'a str>,
    of: Option<&'a str>,
    icon: Option<&'a str>,
    sign: Option<&'a str>,
    hold: Hold,
    plain: bool,
    relative: bool,
    least: f64,
    most: f64,
    grows: bool,
    fraction: bool,
    empty: Option<f64>,
    /// The text in the field and its place, once it is drawn, and where the field begins.
    text: Cell<Option<(Id, Rect)>>,
    frame: Cell<Rect>,
    mark: Cell<Rect>,
    live: bool,
    signed: bool,
    cursor: Option<Cursor>,
    tip: Option<Label<'a>>,
    hands_back: bool,
    again: Option<&'a Cell<bool>>,
    words: Option<Words>,
    range: Option<Label<'a>>,
    several: Option<Several>,
}

/// Reads typed text that is no number of the field's own, such as a thickness in units.
type Words = Arc<dyn Fn(&str) -> Option<f64> + Send + Sync>;

impl<'a> Num<'a> {
    pub fn new(name: impl Into<Label<'a>>, value: f64) -> Num<'a> {
        Num::with(name, Mixed::Same(Some(value)))
    }

    /// `None` says that the things it stands for have different ones.
    pub fn shared(name: impl Into<Label<'a>>, value: Option<f64>) -> Num<'a> {
        Num::with(name, value.map_or(Mixed::Mixed, |value| Mixed::Same(Some(value))))
    }

    /// The number all things have that the field stands for, or how far apart theirs are.
    pub fn now(name: impl Into<Label<'a>>, now: Now) -> Num<'a> {
        match now {
            Now::One(number) => Num::maybe(name, number),
            Now::Several(several) => Num { several: Some(several), ..Num::with(name, Mixed::Mixed) },
        }
    }

    /// An empty field that says *Auto*: the app works the number out.
    pub fn auto(name: impl Into<Label<'a>>) -> Num<'a> {
        Num { auto: true, ..Num::with(name, Mixed::Same(None)) }
    }

    fn with(name: impl Into<Label<'a>>, value: Mixed<Option<f64>>) -> Num<'a> {
        Num {
            name: name.into(),
            value,
            enabled: true,
            auto: false,
            follows: false,
            digits: 0,
            decimals: None,
            rest: None,
            unit: None,
            of: None,
            icon: None,
            sign: None,
            hold: Hold::None,
            plain: false,
            relative: false,
            least: f64::MIN,
            most: f64::MAX,
            grows: false,
            fraction: false,
            empty: None,
            text: Cell::new(None),
            frame: Cell::new(Rect::NOTHING),
            mark: Cell::new(Rect::NOTHING),
            live: false,
            signed: false,
            cursor: None,
            tip: None,
            hands_back: false,
            again: None,
            words: None,
            range: None,
            several: None,
        }
    }

    /// `None` leaves the field empty.
    pub fn maybe(name: impl Into<Label<'a>>, value: Option<f64>) -> Num<'a> {
        Num::with(name, Mixed::Same(value))
    }

    /// An icon of the app left of the field. A drag on it changes the number.
    pub fn icon(self, icon: &'a str) -> Self {
        Num { icon: Some(icon), hold: Hold::Before, ..self }
    }

    /// The same with a short word, such as `X`.
    pub fn sign(self, sign: &'a str) -> Self {
        Num { sign: Some(sign), hold: Hold::Before, ..self }
    }

    /// Without arrows: a number that isn't stepped, such as a version, a year or a code.
    pub fn plain(self) -> Self {
        Num { plain: true, ..self }
    }

    /// The number is a change, such as an angle to turn by: the field shows 0 again after it.
    pub fn relative(self) -> Self {
        Num { relative: true, ..self }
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

    /// What a field for different numbers shows in gray, such as the least and the largest.
    pub fn range(self, range: impl Into<Label<'a>>) -> Self {
        Num { range: Some(range.into()), ..self }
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

    /// Return leaves the field, so that the keys go to the canvas again: for a field that stands on it.
    pub fn hands_back(self) -> Self {
        Num { hands_back: true, ..self }
    }

    /// What the pointer over the field tells, in place of its name.
    pub fn tip(self, tip: impl Into<Label<'a>>) -> Self {
        Num { tip: Some(tip.into()), ..self }
    }

    /// A click on the icon or the sign sets `clicked`, in place of putting the cursor into the field.
    pub fn again(self, clicked: &'a Cell<bool>) -> Self {
        Num { again: Some(clicked), ..self }
    }

    /// `read` takes the typed text that is no number.
    pub fn words(self, read: impl Fn(&str) -> Option<f64> + Send + Sync + 'static) -> Self {
        Num { words: Some(Arc::new(read)), ..self }
    }

    /// What was entered; an emptied field gives nothing and shows its number again.
    pub fn show(self, ui: &mut Ui, width: f32) -> Option<f64> {
        self.entered(ui, width).flatten()
    }

    /// The number at each key that is typed, and the old one again when Esc gives it up.
    pub fn live(self, ui: &mut Ui, width: f32) -> Option<f64> {
        self.at_each_key().show(ui, width)
    }

    /// Gives the number at each key that is typed.
    pub fn at_each_key(self) -> Self {
        Num { live: true, ..self }
    }

    /// What was entered; `Some(None)` when the field was emptied.
    pub fn entered(mut self, ui: &mut Ui, width: f32) -> Option<Option<f64>> {
        let (id, drag, steps) = (Num::id(ui, self.name.english()), self.drag(), self.steps());
        let (shown, dragged) = scrub::moved(ui, id, drag.or(steps));
        if shown.is_some() {
            self.value = Mixed::Same(shown);
        }
        let entered = self.shown(ui, width);
        let Some((text, inner)) = self.text.get() else { return dragged.map(Some).or(entered) };
        if drag.is_some() || shown.is_some() || self.icon.is_some() || self.sign.is_some() {
            let hold = match self.hold {
                Hold::None => Rect::NOTHING,
                Hold::Before => self.mark.get(),
                Hold::Unit => self.unit_place(ui, inner),
                Hold::At(sign) => sign,
            };
            let tip = self.tip.as_deref().unwrap_or(self.name.shown());
            let clicked = scrub::grip(ui, hold, id, tip, drag, Some(text).filter(|_| self.again.is_none()));
            if let Some(again) = self.again.filter(|_| clicked) {
                again.set(true);
            }
        }
        if !self.plain && self.value != Mixed::Mixed {
            scrub::arrows(ui, self.frame.get(), id, steps, Count::Multiples, self.relative, Some(text));
        }
        dragged.map(Some).or(entered)
    }

    /// Whether the field `name`, in English, shown in this `ui`, is dragged: a part that shows another field for several numbers keeps this one
    /// until the drag is over.
    pub fn dragged(ui: &Ui, name: &str) -> bool {
        scrub::holds(ui, Num::id(ui, name))
    }

    fn id(ui: &Ui, name: &str) -> Id {
        ui.scope_id().with((name, "drag"))
    }

    /// What a drag may do now; nothing where the numbers differ.
    fn drag(&self) -> Option<Drag> {
        if matches!(self.hold, Hold::None) {
            return None;
        }
        self.from(match self.value {
            Mixed::Same(value) => value.or(self.empty)?,
            Mixed::Mixed => return None,
        })
    }

    /// The same for the arrows, which step an empty field from 0 as the arrow keys do.
    fn steps(&self) -> Option<Drag> {
        match self.value {
            _ if self.plain => None,
            Mixed::Same(value) => self.from(value.or(self.empty).unwrap_or(0.0)),
            Mixed::Mixed => None,
        }
    }

    fn from(&self, value: f64) -> Option<Drag> {
        let tenths = self.digits == 0 && self.decimals != Some(0);
        let drag = Drag { value, least: self.least, most: self.most, tenths, fraction: self.fraction, grows: self.grows };
        (self.enabled && value.is_finite()).then_some(drag)
    }

    /// Where the unit stands in the field.
    fn unit_place(&self, ui: &Ui, field: Rect) -> Rect {
        let unit = self.unit.unwrap_or("");
        let wide = |text: &str| {
            let text = ui.fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), FontId::proportional(size::WORDS), Color32::BLACK));
            text.size().x
        };
        let decimals = self.decimals.unwrap_or(EXACT);
        let number = |value: f64| format!("{}{unit}", trimmed(value, decimals));
        if way::from_right() {
            // The number begins at the other end there, after the arrows.
            let end = field.right().min(self.frame.get().right() - scrub::ARROWS) - INSET;
            return Rect::from_x_y_ranges((end - wide(unit) - gap::xs() / 2.0).max(field.left())..=end + gap::xs(), field.y_range());
        }
        let end = match self.value {
            // craft writes the unit right behind the number, from the start of the field.
            Mixed::Same(Some(value)) => field.left().max(self.frame.get().left() + scrub::ARROWS) + INSET + wide(&number(value)),
            _ => field.right() - gap::xs(),
        };
        Rect::from_x_y_ranges(end - wide(unit) - gap::xs() / 2.0..=(end + gap::xs()).min(field.right()), field.y_range())
    }

    fn shown(&mut self, ui: &mut Ui, width: f32) -> Option<Option<f64>> {
        if self.icon.is_none() && self.sign.is_none() {
            return room(ui, width, size::control(), |ui| self.framed(ui, width));
        }
        room(ui, width, size::control(), |ui| {
            let spacing = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
            let mark = scrub::mark(ui, self.icon, self.sign, self.enabled);
            ui.spacing_mut().item_spacing.x = spacing;
            self.mark.set(mark);
            let width = width - mark.width();
            room(ui, width, size::control(), |ui| self.framed(ui, width))
        })
    }

    /// The field itself, with room for its arrows. Different numbers have none to step, and need the room.
    fn framed(&self, ui: &mut Ui, width: f32) -> Option<Option<f64>> {
        self.frame.set(Rect::from_min_size(ui.max_rect().min, vec2(width.max(1.0), size::control())));
        if self.plain || self.value == Mixed::Mixed {
            return self.field(ui);
        }
        let side = SideLabel::new().kind(LabelKind::Glyph(GlyphLabel::text(scrub::ROOM.to_owned()))).layout(FieldLayout::Inside);
        // craft may run the body more than once; only one run reads the input.
        let mut entered = None;
        // At a place of its own: in a pop-up, which fits its content, craft would measure the field by its longest number.
        let field = Field::new(self.name.shown().to_owned()).side(side).id_salt(self.name.english().to_owned()).enabled(self.enabled);
        let _ = field.show_at_taking_room(ui, self.frame.get(), |ui, _| {
            entered = self.field(ui).or(entered);
        });
        entered
    }

    /// A field whose things have different numbers. It takes a number for all of them and nothing else: a step would set
    /// them all to the step from 0.
    fn several(&self, ui: &mut Ui) -> Option<Option<f64>> {
        let unit = self.unit.unwrap_or("");
        let (range, tip) = match self.several {
            Some(several) => {
                let decimals = self.rest.or(self.decimals).unwrap_or(RANGE_DECIMALS);
                let exact = self.decimals.unwrap_or(EXACT);
                let room = self.frame.get().width() - 2.0 * INSET;
                (several::in_field(ui, several, decimals, unit, room), several::hint(&self.name, several, exact, unit))
            }
            None => {
                let named = || fill!("{name}: {text}", name = self.name, text = Label::from(SEVERAL)).shown().to_owned();
                let tip = self.tip.as_deref().map_or_else(named, str::to_owned);
                (self.range.as_deref().unwrap_or("\u{2014}").to_owned(), tip)
            }
        };
        let mut field = TextField::new(self.name.shown().to_owned(), Bind::given(String::new()))
            .enabled(self.enabled)
            .sizing(Sizing::FillWidth)
            .placeholder(range)
            .tooltip(tip)
            .id_salt(self.name.english().to_owned());
        if let Some(of) = self.of {
            field = field.edit_target(of);
        }
        let out = field.show(ui);
        if self.enabled {
            field::kept(ui, &out.response, Holds::Number);
        }
        self.text.set(Some((out.response.id, out.response.rect)));
        let entered = out.events.committed().cloned();
        given_by(ui, out.response.id, self.of.unwrap_or_default(), &entered);
        let typed = entered.as_deref()?.trim();
        let typed = self.unit.map_or(typed, |unit| typed.strip_suffix(unit.trim()).unwrap_or(typed));
        parse_number(typed.trim()).ok().map(Some)
    }

    fn field(&self, ui: &mut Ui) -> Option<Option<f64>> {
        if self.value == Mixed::Mixed {
            return self.several(ui);
        }
        let digits = self.digits;
        let mut field = NumberField::new(self.name.shown().to_owned(), Bind::given(self.value.clone()))
            .enabled(self.enabled)
            .automatic(self.auto)
            .derived(self.follows)
            .sizing(Sizing::FillWidth)
            .label_scrub_only()
            .id_salt(self.name.english().to_owned());
        let rest = Rest::of(ui, self.name.english());
        let decimals = if self.rest.is_some() && !rest.edited(ui) { self.rest } else { self.decimals.or(self.rest.map(|_| EXACT)) };
        if let Some(decimals) = decimals {
            field = field.display_max_decimals(decimals);
        }
        if let (Some(short), Mixed::Same(Some(value))) = (self.rest, &self.value) {
            let (short, exact) = (trimmed(*value, short), trimmed(*value, EXACT));
            let unit = self.unit.unwrap_or("");
            let whole = || fill!("{name}: {numbers}", name = self.name, numbers = format!("{exact}{unit}")).shown().to_owned();
            field = field.tooltip(if short == exact { self.name.shown().to_owned() } else { whole() });
        } else if self.rest.is_some() {
            field = field.tooltip(self.name.shown().to_owned());
        }
        if let Some(tip) = &self.tip {
            field = field.tooltip(tip.shown().to_owned());
        }
        if let Some(read) = &self.words {
            let read = Arc::clone(read);
            let reader = Env::of(ui).units().reader(None);
            field = field.codec(NumberCodec::new(reader, self.decimals.unwrap_or(EXACT)).or_parse(move |text| read(text)));
        }
        if let Some(unit) = self.unit {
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
        // Read before the field takes the key.
        let enter = self.hands_back && ui.input(|input| input.key_pressed(Key::Enter));
        let out = wheel_over(ui, self.frame.get(), |ui| field.show(ui));
        if enter {
            give_back(ui, out.edit.response.id, out.edit.events.committed().is_some());
        }
        rest.keep(ui, &out.edit.response);
        if self.enabled {
            field::kept(ui, &out.edit.response, Holds::Number);
        }
        self.text.set(Some((out.edit.response.id, out.edit.response.rect)));
        if let Some(cursor) = &self.cursor {
            grant(ui, cursor, &out.edit.response);
        }
        given_by(ui, out.edit.response.id, self.of.unwrap_or_default(), &out.edit.events.committed());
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
    name: Label<'a>,
    value: Option<&'a str>,
    gray: Option<Label<'a>>,
    several: Option<Several>,
    usual: &'a [String],
    hands_back: bool,
}

impl<'a> Combo<'a> {
    /// `None` as `value` says that the things it stands for have different ones.
    pub fn new(name: impl Into<Label<'a>>, value: Option<&'a str>, usual: &'a [String]) -> Combo<'a> {
        Combo { name: name.into(), value, gray: None, several: None, usual, hands_back: false }
    }

    /// As [`Num::hands_back`].
    pub fn hands_back(self) -> Self {
        Combo { hands_back: true, ..self }
    }

    /// What counts while the field is empty, shown in gray.
    pub fn gray(self, gray: impl Into<Label<'a>>) -> Self {
        Combo { gray: Some(gray.into()), ..self }
    }

    /// How far apart the numbers are, for a field whose words stand for one.
    pub fn several(self, several: Option<Several>) -> Self {
        Combo { several, ..self }
    }

    pub fn show(self, ui: &mut Ui, width: f32) -> Option<String> {
        let entries: Vec<Entry<String>> = self.usual.iter().map(|words| Entry::new(words.clone(), words.clone())).collect();
        let gray = match (self.value, self.several) {
            (Some(_), _) => self.gray.as_deref().unwrap_or_default().to_owned(),
            (None, None) => t(SEVERAL).to_owned(),
            // The button of the menu stands at the end.
            (None, Some(several)) => several::in_field(ui, several, 0, "", width - 2.0 * INSET - size::control()),
        };
        let field = ComboBox::new(self.name.shown().to_owned(), Bind::given(self.value.unwrap_or_default().to_owned()), &entries)
            .placeholder(gray)
            .sizing(Sizing::FillWidth)
            .id_salt(self.name.english().to_owned());
        let enter = self.hands_back && ui.input(|input| input.key_pressed(Key::Enter));
        let out = room(ui, width, size::control(), |ui| {
            let frame = Rect::from_min_size(ui.max_rect().min, vec2(width.max(1.0), size::control()));
            wheel_over(ui, frame, |ui| field.show(ui))
        });
        let entered = out.edit.events.committed().cloned();
        given_by(ui, out.edit.response.id, "", &entered);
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
