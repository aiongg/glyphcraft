//! Fields. Each gives what was entered once it is entered, and shows what it is given: it never changes anything itself.

use craft::behavior::Mixed;
use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::text::{NumberField, TextField};
use egui::{Align, Layout, Ui, vec2};
use glyphcraft_kit::size;

/// What stands in a field whose masters or exports have different values.
pub const SEVERAL: &str = "Several Values";

/// The height of one more line in a field of several.
const LINE: f32 = 17.0;

/// Room of `width` for a field that fills it.
fn room<R>(ui: &mut Ui, width: f32, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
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
    focus: bool,
}

impl<'a> Line<'a> {
    /// `None` as `value` says that the things it stands for have different ones.
    pub fn new(name: &'a str, value: Option<&'a str>) -> Line<'a> {
        Line { name, value, gray: None, lines: 1, most: 4096, enabled: true, mono: false, focus: false }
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
    pub fn focus(self, focus: bool) -> Self {
        Line { focus, ..self }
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
        let out = room(ui, width, height, |ui| field.show(ui));
        if self.focus {
            let _ = focus::request(ui.ctx(), FocusTarget::Id(out.response.id));
        }
        out.events.committed().cloned()
    }
}

/// A field for a number.
pub struct Num<'a> {
    name: &'a str,
    value: Mixed<Option<f64>>,
    enabled: bool,
}

impl<'a> Num<'a> {
    pub fn new(name: &'a str, value: f64) -> Num<'a> {
        Num { name, value: Mixed::Same(Some(value)), enabled: true }
    }

    /// `None` says that the things it stands for have different ones.
    pub fn shared(name: &'a str, value: Option<f64>) -> Num<'a> {
        Num { name, value: value.map_or(Mixed::Mixed, |value| Mixed::Same(Some(value))), enabled: true }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Num { enabled, ..self }
    }

    /// What was entered; an emptied field gives nothing and shows its number again.
    pub fn show(self, ui: &mut Ui, width: f32) -> Option<f64> {
        let field = NumberField::new(self.name.to_owned(), Bind::given(self.value))
            .enabled(self.enabled)
            .sizing(Sizing::FillWidth)
            .id_salt(self.name.to_owned());
        room(ui, width, size::CONTROL, |ui| field.show(ui)).edit.events.committed().copied().flatten()
    }
}
