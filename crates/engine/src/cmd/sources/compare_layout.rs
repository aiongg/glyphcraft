//! Substitutions and positioning of `font.compareGlyphs`: the compiled layout of both fonts as
//! rules per glyph ([`glyphcraft_tables::layout_rules`]), compared at every master both have.
//!
//! A variable font is read at each master's location. A source with several masters is compiled
//! once as a variable font, or at each master on its own where its masters cannot make one.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use glyphcraft_compile::Options;
use glyphcraft_model::{Font, Master, Target, axes};
use glyphcraft_tables::layout_rules::{ContextRules, LayoutWork, Rules, contextual_rules, layout_rules_within};
use glyphcraft_tables::sfnt::{SfntFont, parse_tag};
use glyphcraft_tables::{TablesError, Tag};
use serde_json::{Value, json};

use super::compare::{MatchedMaster, matched_masters};
use crate::{EngineError, Result};

/// Most masters the layout of two fonts is compared at.
const MAX_COMPARED_MASTERS: usize = 128;
/// Most bytes the reported differences may hold.
const MAX_DIFFERENCE_TEXT: usize = 200_000_000;

/// One of the two fonts: as opened, and the font file it was read from, when that is compiled.
pub(super) struct Input<'a> {
    pub font: &'a Font,
    /// What it is compiled with, its includes among it.
    pub options: Options,
    pub file: Option<SfntFont>,
}

/// The layout differences of two fonts.
#[derive(Default)]
pub(super) struct Report {
    /// The names of the masters compared, in A.
    pub masters: Vec<String>,
    pub substitutions: Vec<Value>,
    pub positioning: Vec<Value>,
    /// Contextual lookups of both fonts that were not compared, their rules being too many.
    pub skipped: usize,
    pub warnings: Vec<String>,
}

/// Compares the substitutions of `a` and `b` when `substitutions`, and their positioning when
/// `positioning`.
pub(super) fn compare(a: Input<'_>, b: Input<'_>, substitutions: bool, positioning: bool) -> Result<Report> {
    compare_within(a, b, substitutions, positioning, MAX_COMPARED_MASTERS, LayoutWork::default())
}

/// [`compare`] at no more than `most` masters, with `work` for the layout of each font. Where either
/// runs out after the first master, a warning says how many of the masters were compared.
fn compare_within(a: Input<'_>, b: Input<'_>, substitutions: bool, positioning: bool, most: usize, work: LayoutWork) -> Result<Report> {
    let mut masters = matched_masters(a.font, b.font)?;
    let matched = masters.len();
    masters.truncate(most.max(1));
    let mut report = Report::default();
    let several = masters.len() > 1;
    let mut side_a = Side::new("a", a, several, work, &mut report.warnings);
    let mut side_b = Side::new("b", b, several, work, &mut report.warnings);
    let (mut subs, mut pos) = (Differences::default(), Differences::default());
    let none = ContextRules::new();
    for (i, MatchedMaster { name, a, b }) in masters.iter().enumerate() {
        crate::work::check()?;
        let layouts = side_a.layout(a, substitutions, positioning).and_then(|la| Ok((la, side_b.layout(b, substitutions, positioning)?)));
        let (la, lb) = match layouts {
            Err(EngineError::Tables(TablesError::TooLarge { .. })) if i > 0 => break,
            layouts => layouts?,
        };
        report.masters.push(name.clone());
        let (sa, sb) = (&la.substitutions, &lb.substitutions);
        let (ca, cb) = match (&sa.contexts, &sb.contexts) {
            (Some(ca), Some(cb)) => (ca, cb),
            _ => {
                report.skipped = report.skipped.max(sa.contextual_lookups + sb.contextual_lookups);
                (&none, &none)
            }
        };
        subs.add(i, (&sa.rules, ca), (&sb.rules, cb))?;
        pos.add(i, (&la.positioning, &none), (&lb.positioning, &none))?;
    }
    if report.masters.len() < matched {
        report.warnings.push(format!(
            "the layout was compared at the first {} of the {matched} masters both fonts have: more pass the limits of one comparison",
            report.masters.len()
        ));
    }
    report.substitutions = subs.rows(&report.masters);
    report.positioning = pos.rows(&report.masters);
    Ok(report)
}

/// Where the layout of a font at a master comes from.
enum Source {
    /// The same at every master.
    Static(SfntFont),
    Variable(SfntFont),
    /// The font compiled at the master.
    Masters,
}

struct Side<'a> {
    font: &'a Font,
    /// What it is compiled with.
    options: Options,
    source: Source,
    work: LayoutWork,
    /// The substitutions last listed, with the `GSUB` and `GDEF` tables they are of: most fonts
    /// have the same ones at every master.
    last: Option<([Vec<u8>; 2], Rc<Substitutions>)>,
}

#[derive(Default)]
struct Substitutions {
    rules: Rules,
    /// `None` when they are too many to list.
    contexts: Option<ContextRules>,
    contextual_lookups: usize,
}

struct Layout {
    substitutions: Rc<Substitutions>,
    positioning: Rules,
}

impl<'a> Side<'a> {
    fn new(name: &str, input: Input<'a>, several: bool, work: LayoutWork, warnings: &mut Vec<String>) -> Self {
        let font = input.font;
        let options = input.options;
        let source = match input.file {
            Some(file) if file.get(*b"fvar").is_some() => Source::Variable(file),
            Some(file) => Source::Static(file),
            // A variable font holds one value of a discrete axis.
            None if !several || font.axes.iter().any(|axis| !axis.values.is_empty()) => Source::Masters,
            None => match compile_variable(font, &options) {
                Ok(file) => Source::Variable(file),
                Err(e) => {
                    warnings.push(format!("{name}: the masters do not make a variable font ({e}), so the layout was compiled at each master"));
                    Source::Masters
                }
            },
        };
        Side { font, options, source, work, last: None }
    }

    /// The layout at the master `id`.
    fn layout(&mut self, id: &str, substitutions: bool, positioning: bool) -> Result<Layout> {
        let at: Cow<'_, SfntFont> = match &self.source {
            Source::Static(file) => Cow::Borrowed(file),
            Source::Variable(file) => {
                let location = user_location(self.font, self.font.master(id)?, file)?;
                Cow::Owned(glyphcraft_tables::instance::full::layout_instance(file, &location)?)
            }
            Source::Masters => Cow::Owned(compile_master(self.font, id, &self.options)?),
        };
        let mut layout = Layout { substitutions: Rc::default(), positioning: Rules::new() };
        if positioning {
            layout.positioning = layout_rules_within(&at, false, true, &mut self.work)?.positioning;
        }
        if substitutions {
            let tables = [*b"GSUB", *b"GDEF"].map(|tag| at.get(tag).unwrap_or_default().to_vec());
            layout.substitutions = match &self.last {
                // Glyph ids mean the same glyphs only within one file.
                Some((of, listed)) if *of == tables && !matches!(self.source, Source::Masters) => listed.clone(),
                _ => {
                    let plain = layout_rules_within(&at, true, false, &mut self.work)?;
                    let contexts = match contextual_rules(&at, &mut self.work) {
                        Ok(rules) => Some(rules),
                        Err(TablesError::TooLarge { .. }) => None,
                        Err(e) => return Err(e.into()),
                    };
                    let listed = Rc::new(Substitutions { rules: plain.substitutions, contexts, contextual_lookups: plain.skipped });
                    self.last = Some((tables, listed.clone()));
                    listed
                }
            };
        }
        Ok(layout)
    }
}

fn compile_master(font: &Font, id: &str, options: &Options) -> Result<SfntFont> {
    let compiled = glyphcraft_compile::compile(font, &Target::Master(id.to_string()), glyphcraft_compile::Flavour::TrueType, options)?;
    Ok(glyphcraft_tables::sfnt::read(&compiled.bytes, 0)?)
}

fn compile_variable(font: &Font, options: &Options) -> Result<SfntFont> {
    use glyphcraft_compile::var::{VariableOptions, compile_variable};
    let built = compile_variable(font, None, options, &VariableOptions::default())?;
    Ok(glyphcraft_tables::sfnt::read(&built.compiled.bytes, 0)?)
}

/// Where `master` of `font` is in the variable font `file`, in user coordinates. An axis the file
/// lacks is left out.
fn user_location(font: &Font, master: &Master, file: &SfntFont) -> Result<Vec<(Tag, f64)>> {
    let in_file = glyphcraft_tables::variations::fvar_axes(file)?;
    let mut location: Vec<(Tag, f64)> = Vec::new();
    for (i, axis) in font.axes.iter().enumerate() {
        let Ok(tag) = parse_tag(&axis.tag) else { continue };
        if in_file.iter().any(|a| a.tag == tag) && !location.iter().any(|(t, _)| *t == tag) {
            location.push((tag, axes::mapping(font, i).to_user(master.location.design(&font.axes, i))));
        }
    }
    Ok(location)
}

/// What one glyph's rules differ by.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Difference {
    glyph: String,
    only_a: Vec<String>,
    only_b: Vec<String>,
    /// The contextual rules both have are tried in another order.
    order: bool,
}

/// The differences over the masters, each with the masters it is at.
#[derive(Default)]
struct Differences {
    found: BTreeMap<Difference, Vec<usize>>,
    text: usize,
}

/// The rules of one font: the plain ones, and the contextual ones with their order.
type FontRules<'r> = (&'r Rules, &'r ContextRules);

impl Differences {
    /// Compares the rules of the two fonts at the master numbered `master`.
    fn add(&mut self, master: usize, a: FontRules<'_>, b: FontRules<'_>) -> Result<()> {
        let glyphs: BTreeSet<&String> = a.0.keys().chain(a.1.keys()).chain(b.0.keys()).chain(b.1.keys()).collect();
        for glyph in glyphs {
            let (x, y) = (rules_of(a, glyph), rules_of(b, glyph));
            let order = shared_order(a.1, glyph, &y) != shared_order(b.1, glyph, &x);
            if x == y && !order {
                continue;
            }
            let only = |p: &BTreeSet<&str>, q: &BTreeSet<&str>| -> Vec<String> { p.difference(q).map(|r| r.to_string()).collect() };
            let difference = Difference { glyph: glyph.clone(), only_a: only(&x, &y), only_b: only(&y, &x), order };
            self.text = self.text.saturating_add(glyph.len() + difference.only_a.iter().chain(&difference.only_b).map(String::len).sum::<usize>());
            if self.text > MAX_DIFFERENCE_TEXT {
                return Err(EngineError::Interaction(format!(
                    "the layout of the fonts differs in more rules than one report holds ({MAX_DIFFERENCE_TEXT} bytes)"
                )));
            }
            self.found.entry(difference).or_default().push(master);
        }
        Ok(())
    }

    /// The report's rows by glyph name, those of the first masters first.
    fn rows(self, masters: &[String]) -> Vec<Value> {
        let mut found: Vec<(Difference, Vec<usize>)> = self.found.into_iter().collect();
        found.sort_by(|(x, at_x), (y, at_y)| x.glyph.cmp(&y.glyph).then_with(|| at_x.cmp(at_y)));
        found
            .into_iter()
            .map(|(d, at)| {
                let at: Vec<&String> = at.iter().filter_map(|i| masters.get(*i)).collect();
                let mut row = json!({ "glyph": d.glyph, "onlyInA": d.only_a, "onlyInB": d.only_b, "masters": at });
                if d.order
                    && let Value::Object(row) = &mut row
                {
                    row.insert("orderDiffers".into(), json!(true));
                }
                row
            })
            .collect()
    }
}

fn rules_of<'r>((plain, contexts): FontRules<'r>, glyph: &str) -> BTreeSet<&'r str> {
    let plain = plain.get(glyph).into_iter().flatten();
    let contexts = contexts.get(glyph).into_iter().flatten().flatten();
    plain.chain(contexts).map(String::as_str).collect()
}

/// The contextual rules of `glyph` that `other` has too, lookup by lookup in the order they are
/// tried. Rules in one lookup exclude each other and rules in two do not, so moving a rule to
/// another lookup is another order.
fn shared_order<'r>(contexts: &'r ContextRules, glyph: &str, other: &BTreeSet<&str>) -> Vec<Vec<&'r str>> {
    let lookups = contexts.get(glyph).into_iter().flatten();
    let shared = lookups.map(|rules| rules.iter().map(String::as_str).filter(|r| other.contains(r)).collect::<Vec<_>>());
    shared.filter(|rules| !rules.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::PerAxis;

    fn contexts(lookups: &[&[&str]]) -> ContextRules {
        let lookups = lookups.iter().map(|rules| rules.iter().map(|r| r.to_string()).collect()).collect();
        ContextRules::from([("a".to_string(), lookups)])
    }

    fn rows(a: &ContextRules, b: &ContextRules) -> Vec<Value> {
        let plain = Rules::new();
        let mut d = Differences::default();
        d.add(0, (&plain, a), (&plain, b)).unwrap();
        d.rows(&["Regular".to_string()])
    }

    #[test]
    fn the_order_of_shared_rules_is_compared_within_and_across_lookups() {
        let a = contexts(&[&["one", "two"]]);
        assert!(rows(&a, &a).is_empty());
        let swapped = json!([{ "glyph": "a", "onlyInA": [], "onlyInB": [], "masters": ["Regular"], "orderDiffers": true }]);
        assert_eq!(json!(rows(&a, &contexts(&[&["two", "one"]]))), swapped);
        assert_eq!(json!(rows(&a, &contexts(&[&["one"], &["two"]]))), swapped);
        // A rule only one font has does not disturb the order of the others.
        let more = json!([{ "glyph": "a", "onlyInA": [], "onlyInB": ["new"], "masters": ["Regular"] }]);
        assert_eq!(json!(rows(&a, &contexts(&[&["new", "one", "two"]]))), more);
    }

    #[test]
    fn masters_beyond_the_limits_are_left_out_with_a_warning() {
        let mut font = Font::new("Many");
        font.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let first = Master { location: PerAxis::as_read(vec![100.0]), ..font.masters[0].clone() };
        let more = (2..5).map(|i| Master {
            id: format!("m{i}"),
            name: format!("M{i}"),
            location: PerAxis::as_read(vec![f64::from(i) * 100.0]),
            ..first.clone()
        });
        font.masters = std::sync::Arc::new(std::iter::once(first.clone()).chain(more).collect());
        // A static file without layout tables on both sides: nothing is compiled.
        let file = SfntFont::new(glyphcraft_tables::sfnt::Flavour::TrueType);
        let input = || Input { font: &font, options: Options::default(), file: Some(file.clone()) };
        let r = compare_within(input(), input(), false, true, 3, LayoutWork::default()).unwrap();
        assert_eq!(r.masters, [first.name.as_str(), "M2", "M3"]);
        assert_eq!(r.warnings.len(), 1);
        assert!(r.warnings[0].contains("the first 3 of the 4 masters"), "{:?}", r.warnings);
        let all = compare(input(), input(), false, true).unwrap();
        assert_eq!((all.masters.len(), all.warnings.len()), (4, 0));
    }

    #[test]
    fn a_difference_at_several_masters_is_one_row() {
        let rules = |text: &str| Rules::from([("A".to_string(), BTreeSet::from([text.to_string()]))]);
        let (none, a, b, c) = (ContextRules::new(), rules("kern: A -10 V"), rules("kern: A -20 V"), rules("kern: A -30 V"));
        let mut d = Differences::default();
        for (i, other) in [&b, &a, &c, &b].into_iter().enumerate() {
            d.add(i, (&a, &none), (other, &none)).unwrap();
        }
        let rows = d.rows(&["Thin", "Regular", "Bold", "Black"].map(String::from));
        let masters: Vec<&Value> = rows.iter().map(|r| &r["masters"]).collect();
        assert_eq!(masters, [&json!(["Thin", "Black"]), &json!(["Bold"])]);
    }
}
