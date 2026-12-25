//! Figure sets (M8.10).
//!
//! Rows: `autoFeature.onum`, `lnum`, `tnum`, `pnum`.
//!
//! A figure set is a base name and its forms: the unsuffixed glyph and the glyphs suffixed `.lf`
//! (proportional lining), `.tf` (tabular lining), `.osf` (proportional oldstyle) and `.tosf`
//! (tabular oldstyle). The handbook says the default form carries no figure suffix, so the
//! unsuffixed glyph takes the first style its set leaves free, in the order lf, osf, tf, tosf:
//! with only `.tf` forms, as in the corpus, the default is proportional lining. A set that has a
//! `.lf` form leaves open what the default is, and there the drawings decide: where most of the
//! font's figures are drawn like those of one suffix, they are of that height, and of that width
//! when the widths agree too ([`drawn_like`]). A default that is drawn like a form the set has
//! stands beside it and gets the rules of that form. Each feature maps
//! every form to the form of the other width (tnum, pnum) or the other height (onum, lnum) and
//! keeps the other property; a form without that partner gets no rule. Lines follow the glyph
//! order of the suffixed glyph of each pair, as the reference's stored tnum and pnum code does.

use std::collections::HashMap;

use super::likeness::Likeness;
use super::suffix::{Rule, base_of, single_entry};
use super::{AutoContext, AutoEntry, Generator};
use crate::FeatureError;

/// Most figure sets whose drawings are compared; the figures of a font are drawn in one style.
const MAX_SETS_READ: usize = 64;

/// The style of one form of a figure set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    /// Proportional lining (`.lf`).
    Lf,
    /// Tabular lining (`.tf`).
    Tf,
    /// Proportional oldstyle (`.osf`).
    Osf,
    /// Tabular oldstyle (`.tosf`).
    Tosf,
}

impl Style {
    const ALL: [Style; 4] = [Style::Lf, Style::Tf, Style::Osf, Style::Tosf];
    /// The order in which the unsuffixed glyph takes a style its set leaves free.
    const DEFAULT_ORDER: [Style; 4] = [Style::Lf, Style::Osf, Style::Tf, Style::Tosf];

    fn suffix(self) -> &'static str {
        match self {
            Style::Lf => "lf",
            Style::Tf => "tf",
            Style::Osf => "osf",
            Style::Tosf => "tosf",
        }
    }

    fn slot(self) -> usize {
        match self {
            Style::Lf => 0,
            Style::Tf => 1,
            Style::Osf => 2,
            Style::Tosf => 3,
        }
    }

    pub(super) fn tabular(self) -> bool {
        matches!(self, Style::Tf | Style::Tosf)
    }

    pub(super) fn oldstyle(self) -> bool {
        matches!(self, Style::Osf | Style::Tosf)
    }

    pub(super) fn from_parts(tabular: bool, oldstyle: bool) -> Style {
        match (tabular, oldstyle) {
            (false, false) => Style::Lf,
            (true, false) => Style::Tf,
            (false, true) => Style::Osf,
            (true, true) => Style::Tosf,
        }
    }
}

/// One glyph of a figure set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Form<'a> {
    pub name: &'a str,
    /// Its position in the context's glyph order.
    pub index: usize,
    /// The unsuffixed glyph.
    pub default: bool,
}

/// A base name and its figure forms.
#[derive(Clone, Debug, Default)]
pub(super) struct FigureSet<'a> {
    forms: [Option<Form<'a>>; 4],
    /// The unsuffixed glyph where it repeats the form of this style.
    twin: Option<(Style, Form<'a>)>,
}

impl<'a> FigureSet<'a> {
    pub(super) fn form(&self, style: Style) -> Option<Form<'a>> {
        self.forms.get(style.slot()).copied().flatten()
    }

    /// The unsuffixed glyph and the style it takes, when the set has one.
    pub(super) fn default_form(&self) -> Option<(Style, Form<'a>)> {
        self.twin.or_else(|| Style::ALL.into_iter().find_map(|s| self.form(s).filter(|f| f.default).map(|f| (s, f))))
    }

    /// Every glyph of the set with its style.
    fn all(&self) -> impl Iterator<Item = (Style, Form<'a>)> {
        self.twin.into_iter().chain(Style::ALL.into_iter().filter_map(|s| self.form(s).map(|f| (s, f))))
    }
}

/// The suffixed forms of `cx`'s figures by base name, in the order the first of each appears.
fn suffixed_sets(cx: &AutoContext) -> Vec<(&str, FigureSet<'_>)> {
    let mut sets: Vec<(&str, FigureSet<'_>)> = Vec::new();
    let mut by_base: HashMap<&str, usize> = HashMap::new();
    for (index, glyph) in cx.glyphs().iter().enumerate() {
        let Some((style, base)) = Style::ALL.into_iter().find_map(|s| base_of(&glyph.name, s.suffix()).map(|b| (s, b))) else {
            continue;
        };
        let at = match by_base.get(base) {
            Some(&at) => at,
            None => {
                sets.push((base, FigureSet::default()));
                let at = sets.len().saturating_sub(1);
                by_base.insert(base, at);
                at
            }
        };
        if let Some((_, set)) = sets.get_mut(at)
            && let Some(slot) = set.forms.get_mut(style.slot())
            && slot.is_none()
        {
            *slot = Some(Form { name: &glyph.name, index, default: false });
        }
    }
    sets
}

/// The sets whose drawings say in which style the unsuffixed figures are drawn.
fn compared<'s, 'a>(cx: &AutoContext, sets: &'s [(&'a str, FigureSet<'a>)]) -> Vec<&'s (&'a str, FigureSet<'a>)> {
    sets.iter().filter(|(base, set)| cx.has(base) && set.form(Style::Lf).is_some()).take(MAX_SETS_READ).collect()
}

/// The glyphs whose drawings and widths the figure features go by ([`drawn_like`]).
pub(super) fn measured(cx: &AutoContext) -> Vec<&str> {
    let sets = suffixed_sets(cx);
    let mut out = Vec::new();
    for (base, set) in compared(cx, &sets) {
        out.push(*base);
        out.extend(set.forms.iter().flatten().map(|form| form.name));
    }
    out
}

/// The figure sets of `cx`'s glyphs, in the order their first suffixed form appears.
pub(super) fn figure_sets(cx: &AutoContext) -> Vec<FigureSet<'_>> {
    let sets = suffixed_sets(cx);
    if sets.is_empty() {
        return Vec::new();
    }
    let positions: HashMap<&str, usize> = cx.glyphs().iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let plain = *cx.plain_figures.get_or_init(|| drawn_like(cx, &sets));
    sets.into_iter()
        .map(|(base, mut set)| {
            let Some((index, glyph)) = positions.get(base).and_then(|&i| cx.glyphs().get(i).map(|g| (i, g))) else { return set };
            let default = Form { name: &glyph.name, index, default: true };
            let seen = plain.filter(|_| set.form(Style::Lf).is_some());
            let free = Style::DEFAULT_ORDER.into_iter().find(|s| set.form(*s).is_none());
            match (seen, free) {
                (Some(style), _) if set.form(style).is_some() => set.twin = Some((style, default)),
                (seen, free) => {
                    if let Some(slot) = seen.or(free).and_then(|style| set.forms.get_mut(style.slot())) {
                        *slot = Some(default);
                    }
                }
            }
            set
        })
        .collect()
}

/// The style in which most unsuffixed figures of a font are drawn, read from the sets with a `.lf` form: that of the
/// suffix whose figures are the same drawings and as wide, else the other width of the suffix whose figures are the same
/// drawings. `None` where the drawings tell nothing: the figures are drawn like no other, or not drawn yet.
fn drawn_like(cx: &AutoContext, sets: &[(&str, FigureSet<'_>)]) -> Option<Style> {
    let read = compared(cx, sets);
    let mut by_height = None;
    for style in Style::ALL {
        let seen: Vec<Likeness> = read.iter().filter_map(|(base, set)| cx.likeness(base, set.form(style)?.name)).collect();
        let most = |found: &dyn Fn(&Likeness) -> bool| seen.iter().filter(|l| found(l)).count() * 2 > seen.len();
        if !most(&|l| l.drawing) {
            continue;
        }
        if most(&|l| l.drawing && l.width) {
            return Some(style);
        }
        by_height = by_height.or(Some(Style::from_parts(!style.tabular(), style.oldstyle())));
    }
    by_height
}

/// What a figure feature changes.
#[derive(Clone, Copy, Debug)]
enum Change {
    /// Proportional to tabular (tnum).
    Tabular,
    /// Tabular to proportional (pnum).
    Proportional,
    /// Lining to oldstyle (onum).
    Oldstyle,
    /// Oldstyle to lining (lnum).
    Lining,
}

impl Change {
    fn target(self, from: Style) -> Option<Style> {
        let (tabular, oldstyle) = (from.tabular(), from.oldstyle());
        match self {
            Change::Tabular if !tabular => Some(Style::from_parts(true, oldstyle)),
            Change::Proportional if tabular => Some(Style::from_parts(false, oldstyle)),
            Change::Oldstyle if !oldstyle => Some(Style::from_parts(tabular, true)),
            Change::Lining if oldstyle => Some(Style::from_parts(tabular, false)),
            _ => None,
        }
    }
}

/// One figure feature.
struct Figures {
    names: &'static [&'static str],
    change: Change,
}

impl Generator for Figures {
    fn names(&self) -> &'static [&'static str] {
        self.names
    }

    fn generate(&self, cx: &AutoContext) -> Result<Vec<AutoEntry>, FeatureError> {
        let Some(&tag) = self.names.first() else { return Ok(Vec::new()) };
        let mut rules = Vec::new();
        for set in figure_sets(cx) {
            for (style, source) in set.all() {
                let Some(to) = self.change.target(style) else { continue };
                let Some(target) = set.form(to) else { continue };
                let order = if target.default { source.index } else { target.index };
                rules.push(Rule { source: source.name, target: target.name, priority: 0, order });
            }
        }
        Ok(single_entry(tag, rules)?.into_iter().collect())
    }
}

static ONUM: Figures = Figures { names: &["onum"], change: Change::Oldstyle };
static LNUM: Figures = Figures { names: &["lnum"], change: Change::Lining };
static TNUM: Figures = Figures { names: &["tnum"], change: Change::Tabular };
static PNUM: Figures = Figures { names: &["pnum"], change: Change::Proportional };

/// This module's generators.
pub(super) fn generators() -> Vec<&'static dyn Generator> {
    vec![&ONUM, &TNUM, &PNUM, &LNUM]
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::glyphdata::GlyphData;
    use glyphcraft_model::{Component, Features, Font, Node, NodeKind, Path, Shape};

    use super::*;
    use crate::auto::AutoGlyph;

    fn context(names: &[&str]) -> AutoContext {
        let glyphs = names.iter().map(|n| AutoGlyph { name: (*n).to_owned(), ..AutoGlyph::default() }).collect();
        AutoContext::new(glyphs, Arc::new(Features::default())).unwrap()
    }

    fn code(generator: &dyn Generator, cx: &AutoContext) -> Option<String> {
        generator.generate(cx).unwrap().into_iter().next().map(|e| e.code)
    }

    #[test]
    fn auto_feature_tnum_and_pnum_follow_the_corpus_form() {
        let cx = context(&["zero", "one", "zero.tf", "one.tf", "colon", "colon.case", "colon.tf", "colon.case.tf"]);
        assert_eq!(code(&TNUM, &cx).unwrap(), "sub zero by zero.tf;\nsub one by one.tf;\nsub colon by colon.tf;\nsub colon.case by colon.case.tf;\n");
        assert_eq!(code(&PNUM, &cx).unwrap(), "sub zero.tf by zero;\nsub one.tf by one;\nsub colon.tf by colon;\nsub colon.case.tf by colon.case;\n");
        assert_eq!(code(&ONUM, &cx), None);
        assert_eq!(code(&LNUM, &cx), None);
    }

    #[test]
    fn auto_feature_onum_and_lnum_keep_the_width() {
        let cx = context(&["zero", "zero.tf", "zero.osf", "zero.tosf", "dollar", "dollar.osf"]);
        assert_eq!(code(&ONUM, &cx).unwrap(), "sub zero by zero.osf;\nsub zero.tf by zero.tosf;\nsub dollar by dollar.osf;\n");
        assert_eq!(code(&LNUM, &cx).unwrap(), "sub zero.tosf by zero.tf;\nsub zero.osf by zero;\nsub dollar.osf by dollar;\n");
        assert_eq!(code(&TNUM, &cx).unwrap(), "sub zero by zero.tf;\nsub zero.osf by zero.tosf;\n");
    }

    #[test]
    fn oldstyle_default_figures_take_the_free_style() {
        // `.lf` and `.tf` forms: the unsuffixed figure is proportional oldstyle.
        let cx = context(&["one", "one.lf", "one.tf"]);
        let sets = figure_sets(&cx);
        assert_eq!(sets.first().and_then(|s| s.default_form()).map(|(style, _)| style), Some(Style::Osf));
        assert_eq!(code(&LNUM, &cx).unwrap(), "sub one by one.lf;\n");
        assert_eq!(code(&ONUM, &cx).unwrap(), "sub one.lf by one;\n");
    }

    /// The context of a font with these glyphs: a name, a width and the glyph it is a copy of, moved sideways, or a height
    /// to draw it in.
    fn drawn(glyphs: &[(&str, f64, Result<&str, f64>)]) -> AutoContext {
        let mut font = Font::new("Figures");
        for &(name, width, drawing) in glyphs {
            font.add_glyph(name, vec![], width).unwrap();
            let shape = match drawing {
                Ok(of) => Shape::Component(Component::new(of, 30.0, 0.0)),
                Err(height) => {
                    let corners = [(20.0, 0.0), (width - 20.0, 0.0), (width - 60.0, height), (20.0, height)];
                    let nodes = corners.map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec();
                    Shape::Path(Path::new(true, nodes))
                }
            };
            font.glyph_mut(name).unwrap().layers.first_mut().unwrap().shapes.push(shape);
        }
        AutoContext::from_font(&font, &GlyphData::new().unwrap(), None).unwrap()
    }

    #[test]
    fn figures_drawn_like_lining_ones_are_no_oldstyle_figures() {
        // Tabular by default, with proportional forms of the same drawings; one figure is drawn anew for its width.
        let cx = drawn(&[
            ("one", 600.0, Err(700.0)),
            ("two", 600.0, Ok("two.lf")),
            ("three", 600.0, Ok("three.lf")),
            ("one.lf", 420.0, Err(700.0)),
            ("two.lf", 540.0, Err(700.0)),
            ("three.lf", 520.0, Err(690.0)),
        ]);
        assert_eq!((code(&ONUM, &cx), code(&LNUM, &cx)), (None, None));
        assert_eq!(code(&PNUM, &cx).unwrap(), "sub one by one.lf;\nsub two by two.lf;\nsub three by three.lf;\n");
        assert_eq!(code(&TNUM, &cx).unwrap(), "sub one.lf by one;\nsub two.lf by two;\nsub three.lf by three;\n");

        // As wide as the `.lf` forms, they get the rules of those forms and their names stay out of the results.
        let cx =
            drawn(&[("two", 540.0, Ok("two.lf")), ("two.lf", 540.0, Err(700.0)), ("two.tf", 600.0, Ok("two.lf")), ("two.osf", 500.0, Err(480.0))]);
        assert_eq!(code(&TNUM, &cx).unwrap(), "sub two by two.tf;\nsub two.lf by two.tf;\n");
        assert_eq!(code(&ONUM, &cx).unwrap(), "sub two by two.osf;\nsub two.lf by two.osf;\n");
        assert_eq!(code(&LNUM, &cx).unwrap(), "sub two.osf by two.lf;\n");

        // Figures of another height beside `.lf` forms are oldstyle ones, though the six is the same in both.
        let cx = drawn(&[
            ("six", 540.0, Ok("six.lf")),
            ("two", 500.0, Err(480.0)),
            ("one", 480.0, Err(480.0)),
            ("six.lf", 540.0, Err(700.0)),
            ("two.lf", 540.0, Err(700.0)),
            ("one.lf", 420.0, Err(700.0)),
        ]);
        assert_eq!(code(&LNUM, &cx).unwrap(), "sub six by six.lf;\nsub two by two.lf;\nsub one by one.lf;\n");
    }

    #[test]
    fn a_figure_form_without_its_base_still_pairs_with_its_partner() {
        let cx = context(&["seven.osf", "seven.tosf"]);
        assert_eq!(code(&TNUM, &cx).unwrap(), "sub seven.osf by seven.tosf;\n");
    }
}
