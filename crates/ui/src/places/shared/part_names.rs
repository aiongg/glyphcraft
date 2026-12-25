//! What the parts of a glyph are called in a sentence: first what one sees, then the technical name in brackets. "The
//! accent ´ (acutecomb)", "The letter a", "The hole (path 2)". Every message, row and tooltip that names a part takes its
//! words from here.

use glyphcraft_geom::{BezPath, ParamCurve as _, Shape as _};
use glyphcraft_model::{Layer, Path, Shape};

use super::doc::Doc;
use super::order::{Kind, blank};

/// Most paths of a drawing that are looked at to tell holes from shapes.
const MAX_PATHS: usize = 200;
/// Less area than this, in square units, encloses nothing.
const MIN_AREA: f64 = 1.0;
/// In [`Part::marked`] the sign of the first part is this character, that of the second the next one, and so on. They are
/// for private use, so no font and no translation has them.
pub const MARKER: u32 = 0xE000;
/// Most parts with a marker.
pub const MAX_MARKED: usize = 16;

craft::ui::words! {
    /// What the parts of a glyph are called.
    pub struct PartWords {
        accent: template "glyphcraftParts.accent" = "The accent {part}";
        letter: template "glyphcraftParts.letter" = "The letter {part}";
        figure: template "glyphcraftParts.figure" = "The figure {part}";
        part: template "glyphcraftParts.part" = "The part {part}";
        /// The character of a glyph and its name.
        called: template "glyphcraftParts.called" = "{sign} ({name})";
        outer: template "glyphcraftParts.outer" = "The outer shape (path {path})";
        /// One of several shapes that are filled.
        shape: template "glyphcraftParts.shape" = "A shape (path {path})";
        hole: template "glyphcraftParts.hole" = "The hole (path {path})";
        add_accent: template "glyphcraftParts.addAccent" = "Add Accent to {master}";
        add_letter: template "glyphcraftParts.addLetter" = "Add Letter to {master}";
        add_figure: template "glyphcraftParts.addFigure" = "Add Figure to {master}";
        add_part: template "glyphcraftParts.addPart" = "Add Part to {master}";
    }
}

/// What a person sees in a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Accent,
    Letter,
    Figure,
    Part,
}

/// A component, as a sentence calls it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The name of its glyph.
    pub name: String,
    pub sort: Sort,
    /// Its character, as a text of its own.
    pub sign: Option<String>,
}

impl Part {
    /// The component of the glyph `name`.
    pub fn of(doc: &Doc, name: &str) -> Part {
        let entry = doc.order.entry(name);
        let sort = match entry.map(|entry| entry.kind) {
            Some(Kind::Mark) => Sort::Accent,
            Some(Kind::Upper | Kind::Lower | Kind::Letter | Kind::UpperAccented | Kind::LowerAccented) => Sort::Letter,
            Some(Kind::Figure) => Sort::Figure,
            _ => Sort::Part,
        };
        let code = entry.and_then(|entry| entry.code).filter(|code| !blank(*code)).and_then(char::from_u32);
        // A mark alone would sit on the word before it.
        let sign = code.filter(|c| doc.writes(*c)).map(|c| match alone(c) {
            Some(c) => c.to_string(),
            None if sort == Sort::Accent => format!("\u{a0}{c}"),
            None => c.to_string(),
        });
        Part { name: name.to_string(), sort, sign }
    }

    /// `´ (acutecomb)`, `a`, `_bar`.
    pub fn text(&self, words: &PartWords) -> String {
        self.with(words, self.sign.as_deref())
    }

    /// [`Part::text`] with a marker for its character, the one of the part `at` ([`MARKER`]): the glyph is drawn there.
    pub fn marked(&self, words: &PartWords, at: usize) -> String {
        let marker = u32::try_from(at).ok().filter(|_| at < MAX_MARKED).and_then(|at| char::from_u32(MARKER + at));
        match (marker, &self.sign) {
            (Some(marker), Some(_)) => self.with(words, Some(marker.to_string().as_str())),
            _ => self.text(words),
        }
    }

    /// Whether the character says it all: the letter `a`, or a figure, whose name is only its word.
    fn is_its_name(&self) -> bool {
        self.sign.as_deref().is_some_and(|sign| sign == self.name || sign.chars().all(|c| c.is_ascii_digit()))
    }

    fn with(&self, words: &PartWords, sign: Option<&str>) -> String {
        match sign {
            Some(sign) if self.is_its_name() => sign.to_string(),
            Some(sign) => words.called.fill(&[("sign", sign), ("name", self.name.as_str())]),
            None => self.name.clone(),
        }
    }

    /// `text`, what the part is called, at the beginning of a sentence: "The accent ´ (acutecomb)".
    pub fn begin(&self, words: &PartWords, text: &str) -> String {
        let template = match self.sort {
            Sort::Accent => &words.accent,
            Sort::Letter => &words.letter,
            Sort::Figure => &words.figure,
            Sort::Part => &words.part,
        };
        template.fill(&[("part", text)])
    }

    /// The button that adds the part to `master`.
    pub fn add(&self, words: &PartWords, master: &str) -> String {
        let template = match self.sort {
            Sort::Accent => &words.add_accent,
            Sort::Letter => &words.add_letter,
            Sort::Figure => &words.add_figure,
            Sort::Part => &words.add_part,
        };
        template.fill(&[("master", master)])
    }
}

/// The form of a combining mark that stands by itself.
fn alone(mark: char) -> Option<char> {
    Some(match mark {
        '\u{300}' => '`',
        '\u{301}' => '\u{b4}',
        '\u{302}' => '\u{2c6}',
        '\u{303}' => '\u{2dc}',
        '\u{304}' => '\u{af}',
        '\u{306}' => '\u{2d8}',
        '\u{307}' => '\u{2d9}',
        '\u{308}' => '\u{a8}',
        '\u{30a}' => '\u{2da}',
        '\u{30b}' => '\u{2dd}',
        '\u{30c}' => '\u{2c7}',
        '\u{327}' => '\u{b8}',
        '\u{328}' => '\u{2db}',
        _ => return None,
    })
}

/// What a person sees in a path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outline {
    /// The only one that is filled.
    #[default]
    Outer,
    /// One of several that are filled.
    Shape,
    Hole,
}

impl Outline {
    /// What the path `at` of `layer` is, counted from 0 among its paths.
    pub fn of(layer: &Layer, at: usize) -> Outline {
        let drawn = |path: &Path| path.closed.then(|| path.to_bez().ok()).flatten().map(|bez| (bez.area(), bez));
        let paths = layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
        let all: Vec<Option<(f64, BezPath)>> =
            paths.take(MAX_PATHS).map(|path| drawn(path).filter(|(area, _)| area.is_finite() && area.abs() >= MIN_AREA)).collect();
        // It cuts a hole where it takes back the ink of the paths it lies in.
        let hole = |i: usize| {
            let Some(Some((own, path))) = all.get(i) else { return false };
            let Some(corner) = path.segments().next().map(|segment| segment.start()) else { return false };
            let around = all.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, other)| other.as_ref());
            let ink: f64 = around.filter(|(_, other)| other.winding(corner) != 0).map(|(area, _)| area.signum()).sum();
            ink.abs() > 0.5 && (ink + own.signum()).abs() < 0.5
        };
        if hole(at) {
            return Outline::Hole;
        }
        let filled = (0..all.len()).filter(|i| !hole(*i)).count();
        if filled > 1 { Outline::Shape } else { Outline::Outer }
    }

    /// "The hole (path 2)": the path `path`, counted from 1, at the beginning of a sentence.
    pub fn begin(self, words: &PartWords, path: usize) -> String {
        let template = match self {
            Outline::Outer => &words.outer,
            Outline::Shape => &words.shape,
            Outline::Hole => &words.hole,
        };
        template.fill(&[("path", path.to_string().as_str())])
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The ring of an o, a dot beside it, and a hole that runs either way as the font has it.
    #[test]
    fn a_hole_is_told_from_a_shape_whichever_way_the_font_runs() {
        let turned = |mut path: Path| {
            path.reverse();
            path
        };
        let (ring, inner, dot) = (Path::rect(0.0, 0.0, 400.0, 500.0), Path::rect(100.0, 100.0, 300.0, 400.0), Path::rect(600.0, 0.0, 680.0, 80.0));
        let layer = |paths: Vec<Path>| Layer { shapes: paths.into_iter().map(Shape::Path).collect(), ..Layer::new("m", 700.0) };
        let kinds = |paths: Vec<Path>| {
            let layer = layer(paths);
            (0..layer.shapes.len()).map(|i| Outline::of(&layer, i)).collect::<Vec<_>>()
        };
        assert_eq!(kinds(vec![ring.clone(), turned(inner.clone())]), [Outline::Outer, Outline::Hole]);
        assert_eq!(kinds(vec![turned(ring.clone()), inner.clone()]), [Outline::Outer, Outline::Hole]);
        assert_eq!(kinds(vec![ring.clone(), turned(inner.clone()), dot]), [Outline::Shape, Outline::Hole, Outline::Shape]);
        // It lies inside and fills: two shapes that overlap.
        assert_eq!(kinds(vec![ring, inner]), [Outline::Shape, Outline::Shape]);
        assert_eq!(kinds(vec![Path::new(false, Vec::new())]), [Outline::Outer]);
    }

    #[test]
    fn a_part_is_called_by_its_character_and_then_by_its_name() {
        let words = PartWords::default();
        let part = |name: &str, sort, sign: Option<&str>| Part { name: name.into(), sort, sign: sign.map(str::to_string) };
        for (part, called, button) in [
            (part("acutecomb", Sort::Accent, Some("\u{b4}")), "The accent \u{b4} (acutecomb)", "Add Accent to Bold"),
            (part("a", Sort::Letter, Some("a")), "The letter a", "Add Letter to Bold"),
            (part("one", Sort::Figure, Some("1")), "The figure 1", "Add Figure to Bold"),
            (part("_bar", Sort::Part, None), "The part _bar", "Add Part to Bold"),
        ] {
            assert_eq!((part.begin(&words, &part.text(&words)).as_str(), part.add(&words, "Bold").as_str()), (called, button));
        }
        assert_eq!(part("acutecomb", Sort::Accent, Some("\u{b4}")).marked(&words, 1), "\u{e001} (acutecomb)");
        assert_eq!(part("_bar", Sort::Part, None).marked(&words, 0), "_bar");
    }
}
