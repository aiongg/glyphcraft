//! Fields. Each gives what was entered once it is entered, and shows what it is given: it never changes anything itself.

use std::cell::Cell;
use std::rc::Rc;

use craft::behavior::Mixed;
use craft::ui::contract::{Bind, Entry, FieldLayout, GlyphLabel, LabelKind, Props as _, Show as _, ShowContainer as _, SideLabel, Sizing};
use craft::ui::form::Field;
use craft::ui::pickers::ComboBox;
use craft::ui::primitives::IconSpec;
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::text::{NumberField, TextField};
use egui::{Align, Layout, Ui, vec2};
use glyphcraft_kit::{icons, size};

/// What stands in a field whose masters or exports have different values.
pub const SEVERAL: &str = "Multiple Values";
/// The same in a field too short for it.
pub const SEVERAL_SHORT: &str = "Multiple";

/// The height of one more line in a field of several.
const LINE: f32 = 17.0;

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
}

impl<'a> Line<'a> {
    /// `None` as `value` says that the things it stands for have different ones.
    pub fn new(name: &'a str, value: Option<&'a str>) -> Line<'a> {
        Line { name, value, gray: None, lines: 1, most: 4096, enabled: true, mono: false, cursor: None, of: None, tip: None }
    }

    /// What counts while the field is empty, shown in gray.
    pub fn gray(self, gray: &'a str) -> Self {
        Line { gray: Some(gray), ..self }
    }

    /// Several lines.
    pub fn lines(self, lines: usize) -> Self {
        Line { lines: lines.max(1), most: 65_535, ..self }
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

    /// The height it takes.
    pub fn height(&self) -> f32 {
        size::CONTROL + LINE * self.lines.saturating_sub(1) as f32
    }

    pub fn show(self, ui: &mut Ui, width: f32) -> Option<String> {
        let value = self.value.map_or(Mixed::Mixed, |value| Mixed::Same(value.to_owned()));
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
        let out = room(ui, width, height, |ui| field.show(ui));
        if let Some(cursor) = &self.cursor {
            grant(ui, cursor, &out.response);
        }
        out.events.committed().cloned()
    }
}

/// Gives the field the cursor, if the wish is still open.
fn grant(ui: &Ui, cursor: &Cursor, response: &egui::Response) {
    if cursor.granted() {
        return;
    }
    // A click elsewhere is a wish of the person, which comes first.
    if response.has_focus() || ui.input(|input| input.pointer.any_pressed()) {
        cursor.0.set(true);
    } else {
        let _ = focus::request(ui.ctx(), FocusTarget::Id(response.id));
        ui.ctx().request_repaint();
    }
}

/// A field whose words are read while they are typed, such as what a dialog shows results for. `gray` stands in it while
/// it is empty.
pub fn typed(ui: &mut Ui, name: &str, words: &mut String, gray: &str, cursor: &Cursor, width: f32) {
    let field = TextField::new(name.to_owned(), Bind::bound(words))
        .sizing(Sizing::FillWidth)
        .limit(65_535)
        .placeholder(gray.to_owned())
        .id_salt(name.to_owned());
    let out = room(ui, width, size::CONTROL, |ui| field.show(ui));
    grant(ui, cursor, &out.response);
}

/// A field for a number.
pub struct Num<'a> {
    name: &'a str,
    value: Mixed<Option<f64>>,
    enabled: bool,
    auto: bool,
    follows: bool,
    digits: usize,
    decimals: Option<usize>,
    of: Option<&'a str>,
    before: Option<GlyphLabel>,
    scrubs: bool,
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
        Num { name, value, enabled: true, auto: false, follows: false, digits: 0, decimals: None, of: None, before: None, scrubs: false }
    }

    /// `None` leaves the field empty.
    pub fn maybe(name: &'a str, value: Option<f64>) -> Num<'a> {
        Num::with(name, Mixed::Same(value))
    }

    /// An icon of the app inside the field, before the number. A drag on it changes the number.
    pub fn icon(self, icon: &str) -> Self {
        Num { before: Some(GlyphLabel::icon(IconSpec::svg(icons::id(icon)))), scrubs: true, ..self }
    }

    /// The same with a short word, such as `X`.
    pub fn sign(self, sign: &str) -> Self {
        Num { before: Some(GlyphLabel::text(sign.to_owned())), scrubs: true, ..self }
    }

    /// The most decimals it shows; it keeps the number whole.
    pub fn decimals(self, decimals: usize) -> Self {
        Num { decimals: Some(decimals), ..self }
    }

    /// What the field is about: a number typed for one thing is given before another is shown.
    pub fn of(self, of: &'a str) -> Self {
        Num { of: Some(of), ..self }
    }

    /// The number comes from elsewhere, and stands in parentheses until one is entered here.
    pub fn follows(self, follows: bool) -> Self {
        Num { follows, ..self }
    }

    /// Fills a whole number with zeros at the left up to so many digits.
    pub fn digits(self, digits: usize) -> Self {
        Num { digits, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Num { enabled, ..self }
    }

    /// What was entered; an emptied field gives nothing and shows its number again.
    pub fn show(self, ui: &mut Ui, width: f32) -> Option<f64> {
        self.entered(ui, width).flatten()
    }

    /// What was entered; `Some(None)` when the field was emptied.
    pub fn entered(mut self, ui: &mut Ui, width: f32) -> Option<Option<f64>> {
        let Some(before) = self.before.take() else {
            return room(ui, width, size::CONTROL, |ui| self.field(ui));
        };
        let side = SideLabel::new().kind(LabelKind::Glyph(before)).layout(FieldLayout::Inside).scrub(true);
        room(ui, width, size::CONTROL, |ui| {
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
            .id_salt(self.name.to_owned());
        if let Some(decimals) = self.decimals {
            field = field.display_max_decimals(decimals);
        }
        if let Some(of) = self.of {
            field = field.edit_target(of);
        }
        if self.scrubs {
            field = field.scrub_by_label();
        }
        if digits > 0 {
            field = field.format(move |value| format!("{value:0digits$}"));
        }
        field.show(ui).edit.events.committed().copied()
    }
}

/// A field for words with a menu of the usual ones.
pub struct Combo<'a> {
    name: &'a str,
    value: Option<&'a str>,
    gray: &'a str,
    usual: &'a [String],
}

impl<'a> Combo<'a> {
    /// `None` as `value` says that the things it stands for have different ones.
    pub fn new(name: &'a str, value: Option<&'a str>, usual: &'a [String]) -> Combo<'a> {
        Combo { name, value, gray: "", usual }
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
        room(ui, width, size::CONTROL, |ui| field.show(ui)).edit.events.committed().cloned()
    }
}
