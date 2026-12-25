//! What one chooses in Proof: the page, its text, the format and the color of the paper, and where a press on a letter
//! leads.

use std::ops::RangeInclusive;

use craft::ui::runtime::env::Env;
use egui::{Color32, Ui};

use super::{OWN, ProofWords};
use crate::places::edit;
use crate::places::tokens::{DARK, LIGHT};

/// How much of the warm tone is in cream paper.
const WARM: f32 = 0.12;

/// The pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Page {
    #[default]
    Text,
    /// A line in many sizes.
    Sizes,
    Glyphs,
    Styles,
    Kerning,
    Languages,
}

impl Page {
    pub(super) const ALL: [Page; 6] = [Page::Text, Page::Sizes, Page::Glyphs, Page::Styles, Page::Kerning, Page::Languages];

    /// Its name in what is kept.
    pub fn id(self) -> &'static str {
        match self {
            Page::Text => "text",
            Page::Sizes => "sizes",
            Page::Glyphs => "glyphs",
            Page::Styles => "styles",
            Page::Kerning => "kerning",
            Page::Languages => "languages",
        }
    }

    pub(super) fn name(self, words: &ProofWords) -> &str {
        match self {
            Page::Text => words.text_page.as_str(),
            Page::Sizes => words.waterfall.as_str(),
            Page::Glyphs => words.glyphs.as_str(),
            Page::Styles => words.all_styles.as_str(),
            Page::Kerning => words.kerning.as_str(),
            Page::Languages => words.languages.as_str(),
        }
    }

    /// Whether it shows the text one chooses.
    pub(super) fn reads(self) -> bool {
        matches!(self, Page::Text | Page::Sizes | Page::Styles)
    }

    /// Whether the size of its text is one's own to set.
    pub(super) fn sized(self) -> bool {
        !matches!(self, Page::Sizes | Page::Glyphs)
    }

    /// The size its text has until one sets another, in points. The lines of a page to compare are larger than those to read.
    pub(super) fn usual_points(self) -> f64 {
        match self {
            Page::Text | Page::Sizes | Page::Glyphs => 12.0,
            Page::Styles => 24.0,
            Page::Kerning => 20.0,
            Page::Languages => 16.0,
        }
    }

    /// Its columns until one sets others, and how many it may have. The glyph table counts its cells.
    pub(super) fn columns(self) -> (usize, RangeInclusive<usize>) {
        match self {
            Page::Text => (2, 1..=6),
            Page::Glyphs => (12, 6..=24),
            Page::Kerning => (4, 1..=12),
            Page::Sizes | Page::Styles | Page::Languages => (1, 1..=1),
        }
    }

    pub(super) fn has_columns(self) -> bool {
        self.columns().1 != (1..=1)
    }
}

/// What the page reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Wording {
    /// The sample text of a language.
    #[default]
    Sample,
    Capitals,
    /// Every glyph with words it stands in.
    Letters,
    /// What one typed.
    Own,
    /// The text of a file.
    File,
}

impl Wording {
    pub(super) const ALL: [Wording; 5] = [Wording::Sample, Wording::Capitals, Wording::Letters, Wording::Own, Wording::File];

    pub(super) fn id(self) -> &'static str {
        match self {
            Wording::Sample => "sample",
            Wording::Capitals => "capitals",
            Wording::Letters => "letters",
            Wording::Own => OWN,
            Wording::File => "file",
        }
    }

    /// Whether it is a text of a person, which stands on the page once and as it is.
    pub(super) fn is_ones_own(self) -> bool {
        matches!(self, Wording::Own | Wording::File)
    }

    pub(super) fn name(self, words: &ProofWords) -> &str {
        match self {
            Wording::Sample => words.samples.as_str(),
            Wording::Capitals => words.capitals.as_str(),
            Wording::Letters => words.letters.as_str(),
            Wording::Own => words.own.as_str(),
            Wording::File => words.file.as_str(),
        }
    }
}

/// The format of the paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    A4,
    A3,
    Letter,
}

impl Format {
    pub(super) const ALL: [Format; 3] = [Format::A4, Format::A3, Format::Letter];

    /// Its name in what is kept, and for the Print dialog.
    pub(super) fn id(self) -> &'static str {
        match self {
            Format::A4 => "a4",
            Format::A3 => "a3",
            Format::Letter => "letter",
        }
    }

    pub(super) fn name(self, words: &ProofWords) -> &str {
        match self {
            Format::A4 => words.a4.as_str(),
            Format::A3 => words.a3.as_str(),
            Format::Letter => words.letter.as_str(),
        }
    }

    /// Its width and height in points.
    pub(super) fn points(self) -> [f32; 2] {
        match self {
            Format::A4 => [595.276, 841.89],
            Format::A3 => [841.89, 1190.551],
            Format::Letter => [612.0, 792.0],
        }
    }
}

/// The color of the paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paper {
    #[default]
    White,
    Cream,
    Black,
}

/// The paper, the letters on it, and what is written beside them.
#[derive(Clone, Copy)]
pub(super) struct PaperLook {
    pub ground: Color32,
    pub ink: Color32,
    pub note: Color32,
}

impl Paper {
    pub(super) const ALL: [Paper; 3] = [Paper::White, Paper::Cream, Paper::Black];

    pub(super) fn id(self) -> &'static str {
        match self {
            Paper::White => "white",
            Paper::Cream => "cream",
            Paper::Black => "black",
        }
    }

    pub(super) fn name(self, words: &ProofWords) -> &str {
        match self {
            Paper::White => words.white.as_str(),
            Paper::Cream => words.cream.as_str(),
            Paper::Black => words.black.as_str(),
        }
    }

    /// Paper has its color whatever the window looks like.
    pub(super) fn look(self) -> PaperLook {
        let look = if self == Paper::Black { DARK } else { LIGHT };
        let [warm, ..] = LIGHT.marks;
        let ground = if self == Paper::Cream { look.paper.lerp_to_gamma(warm, WARM) } else { look.paper };
        PaperLook { ground, ink: look.ink, note: look.quiet }
    }
}

/// Where a press on a letter leads: to Edit, with Select or with its tool Spacing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum To {
    #[default]
    Edit,
    Space,
}

impl To {
    pub(super) const ALL: [To; 2] = [To::Edit, To::Space];

    pub(super) fn id(self) -> &'static str {
        match self {
            To::Edit => "edit",
            To::Space => "space",
        }
    }

    /// The button of Edit's tool, for [`crate::places::Seen::tool`].
    pub(super) fn tool(self) -> Option<&'static str> {
        (self == To::Space).then_some("space")
    }

    pub(super) fn title(self, ui: &Ui) -> String {
        match self {
            To::Edit => (edit::DEF.title)(ui),
            To::Space => Env::of(ui).words::<edit::EditWords>().space.as_str().to_string(),
        }
    }
}
