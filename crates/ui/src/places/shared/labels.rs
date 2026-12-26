//! The five color labels a glyph can have: which colors of the file each stands for, its dot, and its name, the same wherever
//! the window names a label.
//!
//! A file has twelve numbered colors and any other color. The ones near a label read as that label. Pink, the grays and a
//! color of its own read as none of them: they show as the color they are ([`Marked::Other`]).
//!
//! A person can give each label a name in Settings (`appearance.labelName.…`); one without has the name in the language of the
//! window.

use std::sync::Arc;

use craft::ui::runtime::env::Label;
use egui::{Color32, Ui};
use glyphcraft_engine::settings::{LABEL_NAMES, UserSettings, name_shows};
use glyphcraft_model::{ColorLabel, Font};

use crate::app::GlyphCraftApp;
use crate::app::models::cell_marks::label_rgb;
use crate::app::models::font_view::COLOR_LABEL_NAMES;
use crate::app::tongue::Tongue;
use crate::dialogs::prefs::words::PrefsWords;
use crate::places::tokens::Look;

craft::ui::words! {
    /// What a glyph has beside the labels. Their own names are those of Settings ([`PrefsWords`]).
    pub struct LabelWords {
        none: "glyphcraftLabels.none" = "No label";
        /// A color that is none of the numbered ones.
        other: "glyphcraftLabels.other" = "Another color";
    }
}

/// How many labels there are.
pub const LABELS: usize = LABEL_NAMES.len();

/// The color each label is given as, in their order: its number in the file, and what `glyph.setColorLabel` calls it.
pub const COLORS: [(u8, &str); LABELS] = [(1, "orange"), (0, "red"), (5, "darkGreen"), (7, "blue"), (8, "purple")];

/// The numbered colors of a file that read as each label, in the order of [`COLORS`].
pub const READS: [&[u8]; LABELS] = [&[1, 2, 3], &[0], &[4, 5], &[6, 7], &[8]];

/// The place of the names in a context.
const IN_CONTEXT: &str = "glyphcraft labels";

/// What the color of a glyph reads as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Marked {
    No,
    /// One of the labels, by its place.
    Label(usize),
    /// A color that belongs to none of the labels.
    Other(ColorLabel),
}

impl Marked {
    pub fn of(color: Option<&ColorLabel>) -> Marked {
        match color {
            None => Marked::No,
            Some(ColorLabel::Index(index)) => {
                let label = READS.iter().position(|colors| colors.contains(index));
                label.map_or(Marked::Other(ColorLabel::Index(*index)), Marked::Label)
            }
            Some(other) => Marked::Other(*other),
        }
    }

    /// The color of its dot.
    pub fn color(self, look: &Look) -> Option<Color32> {
        match self {
            Marked::No => None,
            Marked::Label(nth) => look.labels().get(nth).copied(),
            Marked::Other(color) => {
                let [r, g, b] = label_rgb(color);
                Some(Color32::from_rgb(r, g, b))
            }
        }
    }
}

/// Which of the labels a color reads as.
pub fn mark_of(color: Option<&ColorLabel>) -> Option<usize> {
    if let Marked::Label(nth) = Marked::of(color) { Some(nth) } else { None }
}

/// What the labels are called in this window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelNames {
    /// The language they are in ([`Tongue::generation`]).
    tongue: Option<u64>,
    /// The names the person gave, as stored; empty without one.
    given: [String; LABELS],
    labels: [String; LABELS],
    none: String,
    other: String,
    /// The numbered colors of a file.
    colors: [String; COLOR_LABEL_NAMES.len()],
}

impl Default for LabelNames {
    fn default() -> LabelNames {
        LabelNames::new(&Tongue::default(), Default::default())
    }
}

impl LabelNames {
    fn new(t: &Tongue, given: [String; LABELS]) -> LabelNames {
        let (words, usual) = (t.words::<LabelWords>(), t.words::<PrefsWords>());
        let text = |label: &Label| label.as_str().to_string();
        let mut labels = [&usual.label_check, &usual.label_redraw, &usual.label_done, &usual.label_blue, &usual.label_purple].map(text);
        for (label, given) in labels.iter_mut().zip(&given) {
            if name_shows(given) {
                label.clone_from(given);
            }
        }
        LabelNames {
            tongue: t.generation(),
            labels,
            given,
            none: text(&words.none),
            other: text(&words.other),
            colors: COLOR_LABEL_NAMES.map(|name| t.name(name).into_owned()),
        }
    }

    /// The names in the window that draws `ui`; the English ones in a view without an app.
    pub fn of(ui: &Ui) -> Arc<LabelNames> {
        ui.ctx().data(|d| d.get_temp(egui::Id::unique(IN_CONTEXT))).unwrap_or_default()
    }

    /// The label at the place `nth`.
    pub fn label(&self, nth: usize) -> &str {
        self.labels.get(nth).map_or("", String::as_str)
    }

    /// What a glyph without a label has, as a choice.
    pub fn none(&self) -> &str {
        &self.none
    }

    /// The numbered color `index` of a file.
    pub fn color(&self, index: u8) -> &str {
        self.colors.get(usize::from(index)).unwrap_or(&self.other)
    }

    /// What `marked` reads as; empty without a label.
    pub fn text(&self, marked: Marked) -> &str {
        match marked {
            Marked::No => "",
            Marked::Label(nth) => self.label(nth),
            Marked::Other(ColorLabel::Index(index)) => self.color(index),
            Marked::Other(ColorLabel::Rgba(_)) => &self.other,
        }
    }

    /// The dots one chooses a label with, none first, and the place of the one that is on: `None` for `marked` while the glyphs
    /// differ. A color outside the labels has a dot of its own at the end as long as it is there.
    pub fn dots(&self, marked: Option<Marked>, look: &Look) -> (Vec<(&str, Option<Color32>)>, Option<usize>) {
        let mut dots = vec![(self.none(), None)];
        dots.extend((0..LABELS).map(|nth| (self.label(nth), Marked::Label(nth).color(look))));
        let on = marked.map(|marked| match marked {
            Marked::No => 0,
            Marked::Label(nth) => nth.saturating_add(1),
            Marked::Other(_) => {
                dots.push((self.text(marked), marked.color(look)));
                LABELS.saturating_add(1)
            }
        });
        (dots, on)
    }
}

/// What `glyph.setColorLabel` takes for the dot at the place `nth` of [`LabelNames::dots`].
pub fn given(nth: usize) -> Option<&'static str> {
    nth.checked_sub(1).and_then(|nth| COLORS.get(nth)).map(|(_, color)| *color)
}

/// The glyphs of `names` whose color changes when all of them are given the label at the place `label`, or none: one that reads
/// as it keeps its color.
pub fn without<'a>(font: &Font, names: &'a [Arc<str>], label: Option<usize>) -> Vec<&'a str> {
    let wanted = label.map_or(Marked::No, Marked::Label);
    let read = |name: &str| Marked::of(font.glyph(name).and_then(|glyph| glyph.info.color.as_ref()));
    names.iter().map(|name| &**name).filter(|name| read(name) != wanted).collect()
}

/// The names the person gave the labels.
fn given_in(settings: &UserSettings) -> [String; LABELS] {
    LABEL_NAMES.map(|id| settings.get(id).ok().and_then(|name| name.as_str().map(str::to_string)).unwrap_or_default())
}

/// Brings the names in line with the settings and the language before a frame.
pub(crate) fn follow(app: &mut GlyphCraftApp) {
    let given = given_in(app.session.settings());
    if app.labels.tongue != app.tongue.generation() || app.labels.given != given {
        app.labels = Arc::new(LabelNames::new(&app.tongue, given));
    }
    if let Some(ctx) = &app.window {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique(IN_CONTEXT), Arc::clone(&app.labels)));
    }
}
