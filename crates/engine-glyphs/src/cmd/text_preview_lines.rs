//! `textPreview.layout` with `lines`: many short lines in one call, each laid out by itself, and for each mark the
//! glyph and the anchors that hold it (row `textPreview.layout`).
//!
//! [`lines`] is the same for a caller in Rust: a window asks once for everything it shows at one place on the axes.
//! The shaping is `glyphcraft_textlayout::strings`'. The font a line is shaped with is the document's as it is now
//! (`crate::live_lines`): substitutions, kerning, marks and advances of the place asked for.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glyphcraft_features::evaluate::script_tags;
use glyphcraft_interp::InterpError;
use glyphcraft_model::alternates::switches_at;
use glyphcraft_model::{Font, Glyph, GlyphTable};
use glyphcraft_textlayout::shaping::{FeatureSetting, Tag};
use glyphcraft_textlayout::strings::{self, AnchorAt, Held, Look, MAX_STRING_ITEMS, Reach, Shown, StringGlyph, StringLine};
use glyphcraft_textlayout::{Charmap, PreviewShaper, opentype_language};
use serde_json::{Map, Value, json};

use super::preview_line::{Place, place};
use super::text_preview::{Spoken, features_of};
use super::*;
use crate::EngineError;
use crate::finished::is_left_out_at;
use crate::interp_cache::{InterpCache, SessionInterpExt as _, ViewError, unblended};
use crate::live_lines::Wanted;
use crate::params::Params;
use crate::preview_shapers::PreviewPlace;

/// Most lines of one call.
pub const MAX_LINES: usize = 2_000;
/// Most characters and glyphs of all lines of one call.
pub const MAX_LINE_ITEMS: usize = 20_000;

/// What stands in one line.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineText {
    Text(String),
    /// Glyphs by name; they join, combine and kern as typed ones do.
    Glyphs(Vec<String>),
}

/// Lines to lay out, all at one place and shaped alike.
#[derive(Clone, Debug)]
pub struct LinesAsk {
    pub lines: Vec<LineText>,
    pub place: Place,
    /// OpenType script and language; `None` is the shaper's own choice from the text.
    pub script: Option<Tag>,
    pub language: Option<Tag>,
    /// A language by its BCP 47 tag (`sr-Latn`), in the place of `script` and `language`.
    pub locale: Option<String>,
    /// Features beyond the defaults, or turning defaults off.
    pub features: Vec<FeatureSetting>,
    /// The direction of every line; `None`: that of its first letter.
    pub rtl: Option<bool>,
    /// At a master, a glyph with another form for a range of weights that holds there counts as that form, as the window
    /// draws it; `false`: as the master has it.
    pub forms: bool,
    /// At a master, a glyph whose drawing there is left out of the interpolation counts as the others make it, as a style at that
    /// place has it ([`crate::finished`]). Goes with `forms`, and like those it gives its width alone where a glyph of the lines
    /// does not blend: a mark on it then stands as on the drawing.
    pub finished: bool,
}

impl LinesAsk {
    /// `lines` at `place` with the default features, in the forms a font has there.
    pub fn new(lines: Vec<LineText>, place: Place) -> Self {
        Self { lines, place, script: None, language: None, locale: None, features: Vec::new(), rtl: None, forms: true, finished: false }
    }
}

/// The lines laid out, in the order asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    pub units_per_em: f64,
    /// The lines are shaped; `false`: one glyph per item side by side, and `message` says why.
    pub shaped: bool,
    pub message: Option<String>,
    /// From [`lines_now`] while an interaction is open: the automatic feature code they are shaped with may be out of date. Keep
    /// nothing made of them, and ask again; the font may be the same when the interaction is over.
    pub passing: bool,
    pub lines: Vec<StringLine>,
}

/// Lays out `ask`'s lines in the active document.
pub fn lines(s: &mut Session, ask: &LinesAsk) -> Result<Lines> {
    let shape = Shape::of(s, ask)?;
    let made = crate::live_lines::shaper(s, &ask.place, &mut |finder| gids_of(&shape.lines(finder, &|_| None), finder))?;
    match shape.taken(s, made)? {
        Taken::Lines(lines) => Ok(lines),
        Taken::At(ask) => lines(s, &ask),
    }
}

/// [`lines`] for a window, which must not wait while a whole font is built: `Err` is the build the lines take. It runs
/// on another thread, `crate::live_lines::keep_built` gives its result to the session, and the lines are asked again.
pub fn lines_now(s: &mut Session, ask: &LinesAsk) -> Result<std::result::Result<Lines, Box<Wanted>>> {
    let shape = Shape::of(s, ask)?;
    match crate::live_lines::shaper_now(s, &ask.place, &mut |finder| gids_of(&shape.lines(finder, &|_| None), finder))? {
        Ok((made, passing)) => {
            let lines = match shape.taken(s, made)? {
                Taken::Lines(lines) => Ok(lines),
                Taken::At(ask) => lines_now(s, &ask)?,
            };
            Ok(lines.map(|lines| Lines { passing: passing || lines.passing, ..lines }))
        }
        Err(wanted) => Ok(Err(wanted)),
    }
}

/// The lines of `ask` for the time until [`lines_now`] has them: letters join, combine and kern as in the last font built,
/// at the widths they have now. `None` for a line with a glyph or a character that the font or that build lacks.
pub fn lines_before(s: &mut Session, ask: &LinesAsk) -> Result<Vec<Option<StringLine>>> {
    let shape = Shape::of(s, ask)?;
    let items = plain_names(s, &shape.font, &ask.lines);
    let mut out: Vec<Option<StringLine>> = ask.lines.iter().map(|_| None).collect();
    for (shaper, held) in crate::live_lines::shapers_before(s, &ask.place) {
        let there = |name: &Arc<str>| {
            let in_shaper = held.as_ref().is_none_or(|held| shaper.glyph_id(name).is_some_and(|gid| held.contains(&gid)));
            in_shaper && shape.font.glyphs.get(name).is_some()
        };
        let whole = |line: &StringLine, items: &[Option<Arc<str>>]| {
            let shows = |g: &StringGlyph| match &g.shown {
                Shown::Glyph(name) => there(name),
                Shown::Missing(_) => items.get(g.item).is_none_or(Option::is_none),
            };
            line.error.is_none() && line.glyphs.iter().all(shows)
        };
        let lines = shape.lines(&shaper, &|_| None);
        let good: Vec<bool> = lines.iter().zip(&items).zip(&out).map(|((line, items), done)| done.is_none() && whole(line, items)).collect();
        let shown: Vec<StringLine> = lines.into_iter().zip(&good).filter(|(_, good)| **good).map(|(line, _)| line).collect();
        if shown.is_empty() {
            continue;
        }
        let dress = Dress::of(s, &ask.place, &[names_of(&shown)])?;
        let widths = shape.forms(s, &shown)?.map(|forms| forms.widths).unwrap_or_default();
        let advance = |name: &str| widths.get(name).copied().or_else(|| dress.advance(name));
        let lines = shape.lines(&shaper, &|gid| shaper.glyph_name(gid).and_then(|name| advance(name)));
        for ((mut line, slot), _) in lines.into_iter().zip(&mut out).zip(good).filter(|(_, good)| *good) {
            strings::hold(&mut line, &|name| dress.anchors(name));
            *slot = Some(line);
        }
    }
    Ok(out)
}

/// What a shaper gives for an ask.
enum Taken {
    Lines(Lines),
    /// The same lines asked for at the location of their master, where every glyph can be made.
    At(LinesAsk),
}

/// The glyphs of some lines at a master that have another form there.
struct Forms {
    /// The location of the master, in design coordinates.
    location: Vec<f64>,
    /// Every glyph of the lines can be made there.
    whole: bool,
    /// The widths of the other forms.
    widths: HashMap<String, i32>,
}

/// An ask within the limits, ready to be shaped.
struct Shape<'a> {
    ask: &'a LinesAsk,
    font: Arc<Font>,
    units_per_em: f64,
    language: Option<String>,
}

impl<'a> Shape<'a> {
    fn of(s: &Session, ask: &'a LinesAsk) -> Result<Shape<'a>> {
        let refuse = |message: String| EngineError::BadParams { command: "textPreview.layout".into(), message };
        if ask.lines.len() > MAX_LINES {
            return Err(refuse(format!("`lines` holds at most {MAX_LINES} lines")));
        }
        let counts: Vec<usize> = ask
            .lines
            .iter()
            .map(|l| match l {
                LineText::Text(text) => text.chars().take(MAX_LINE_ITEMS + 1).count(),
                LineText::Glyphs(names) => names.len(),
            })
            .collect();
        if counts.iter().any(|n| *n > MAX_STRING_ITEMS) {
            return Err(refuse(format!("one of `lines` holds at most {MAX_STRING_ITEMS} characters or glyphs")));
        }
        if counts.iter().sum::<usize>() > MAX_LINE_ITEMS {
            return Err(refuse(format!("`lines` hold at most {MAX_LINE_ITEMS} characters and glyphs together")));
        }
        let font = Arc::clone(&s.doc()?.font);
        let units_per_em = f64::from(font.units_per_em.max(1));
        let language = match (ask.script, ask.language) {
            _ if ask.locale.is_some() => ask.locale.clone(),
            (None, None) => None,
            (script, language) => opentype_language(script.unwrap_or(Tag::new(b"DFLT")), language.unwrap_or(Tag::new(b"dflt"))),
        };
        Ok(Shape { ask, font, units_per_em, language })
    }

    /// What to say when marks have places on their letters, and the font has its features for marks in other language
    /// systems than the text's.
    fn marks_left_out(&self, shaper: &PreviewShaper, lines: &[StringLine], dress: &Dress) -> Option<String> {
        let asked = self.ask.script.filter(|script| *script != Tag::new(b"DFLT"));
        let of_glyph = |name: &Arc<str>| -> Vec<Tag> {
            let codes = self.font.glyphs.get(name).map(|g| g.unicodes.as_slice()).unwrap_or_default();
            codes.first().map(|c| script_tags(*c)).unwrap_or_default()
        };
        // A script has at most two tags: a character with more is one that several scripts share.
        let of_one_script = |tags: &Vec<Tag>| (1..=2).contains(&tags.len());
        let mut scripts: BTreeSet<Vec<Tag>> = BTreeSet::new();
        for (base, mark) in lines.iter().flat_map(|l| strings::unheld(l, &|name| dress.anchors(name))) {
            let tags = match asked {
                Some(script) => Some(vec![script]),
                None => Some(of_glyph(base)).filter(of_one_script).or_else(|| Some(of_glyph(mark)).filter(of_one_script)),
            };
            scripts.extend(tags);
        }
        let (script, language) = scripts.iter().find_map(|tags| shaper.without_marks(tags, self.ask.language))?;
        let (script, language) = (script.to_string(), language.to_string());
        let system = format!("{} {}", script.trim_end(), language.trim_end());
        Some(format!(
            "Marks are not put on their base glyphs: the font has its features for marks, but not for the language system `{system}`. Feature code lists it with `languagesystem {system};`"
        ))
    }

    /// The lines as `shaper` has them, with the advance of a glyph from `advance` where that gives one.
    fn lines(&self, shaper: &PreviewShaper, advance: &dyn Fn(u16) -> Option<i32>) -> Vec<StringLine> {
        let look = Look { shaper, language: self.language.as_deref(), features: &self.ask.features, advance, units_per_em: self.units_per_em };
        self.ask.lines.iter().map(|line| strings::shape_string(&reaches(&self.font, shaper, line), self.ask.rtl, &look)).collect()
    }

    /// What takes another form at the master of the ask than the master has it, among the glyphs `lines` show: those a
    /// feature put there too. A window draws a glyph by the same rule ([`switches_at`]): made at the location, and as the
    /// master has it when it, or a part of it, cannot be made. For the finished font that goes for one whose drawing is left
    /// out or missing as well.
    fn forms(&self, s: &mut Session, lines: &[StringLine]) -> Result<Option<Forms>> {
        let Place::Master(id) = &self.ask.place else { return Ok(None) };
        let Ok(master) = self.font.master(id) else { return Ok(None) };
        if !self.ask.forms {
            return Ok(None);
        }
        let location: Vec<f64> = (0..self.font.axes.len()).map(|i| master.location.design(&self.font.axes, i)).collect();
        let names: BTreeSet<Arc<str>> = names_of(lines).into_iter().flatten().collect();
        let data = s.glyph_data()?;
        let between = self.ask.finished.then(|| glyphcraft_compile::followers::of(&self.font, Some(&data))).flatten().map(Arc::new);
        // A metrics key can lead to a left-out drawing too.
        let follows = |glyph: &Glyph| {
            let there = |font: &Font| font.glyph(&glyph.name).and_then(|g| g.layer(id)).map(|l| l.width);
            between.as_deref().is_some_and(|between| there(between) != there(&self.font))
        };
        let left_out = |glyph: &Glyph| self.ask.finished && (is_left_out_at(&self.font, glyph, id) || follows(glyph));
        let other_form = |glyph: &Glyph| switches_at(&self.font, glyph, &location) || left_out(glyph);
        let switches = |name: &&Arc<str>| self.font.glyph(name).is_some_and(|glyph| other_form(glyph));
        let other: Vec<&Arc<str>> = names.iter().filter(switches).collect();
        if other.is_empty() {
            return Ok(None);
        }
        let all: Vec<String> = names.iter().map(|name| name.to_string()).collect();
        let refuse = |message: String| EngineError::BadParams { command: "textPreview.layout".into(), message };
        let view = match &between {
            Some(between) => InterpCache::new().location_drawings(between, 0, &location, &all).map_err(ViewError::from),
            None => s.location_drawings(&location, &all),
        };
        let view = match view.map_err(|e| e.refusing(refuse)) {
            Ok(view) => view,
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(_) => return Ok(None),
        };
        let made = |name: &Arc<str>| unblended(&self.font, Some(&view), name).is_none();
        let width = |name: &Arc<str>| {
            let layer = view.glyph(name)?.layer(&view.masters.first()?.id)?;
            Some((name.to_string(), layer.width)).filter(|(_, width)| width.is_finite()).map(|(name, width)| (name, width.round() as i32))
        };
        let widths = other.into_iter().filter(|name| made(name)).filter_map(width).collect();
        Ok(Some(Forms { whole: names.iter().all(made), location, widths }))
    }

    /// The lines as `made` shapes them. With other forms at a master they are asked for at its location, where marks and
    /// kerning go by the forms too; where a glyph cannot be made there, the forms give their widths alone.
    fn taken(&self, s: &mut Session, made: crate::live_lines::Made) -> Result<Taken> {
        let forms = match &made {
            Ok(shaper) => self.forms(s, &self.lines(shaper, &|_| None))?,
            Err(_) => None,
        };
        match forms {
            Some(forms) if forms.whole => Ok(Taken::At(LinesAsk { place: Place::Location(forms.location), ..self.ask.clone() })),
            forms => self.finish(s, made, &forms.map(|forms| forms.widths).unwrap_or_default()).map(Taken::Lines),
        }
    }

    /// The lines as `made` shapes them, or side by side when there is no shaper; `widths` go before those of the shaper.
    fn finish(&self, s: &mut Session, made: crate::live_lines::Made, widths: &HashMap<String, i32>) -> Result<Lines> {
        let (ask, units_per_em) = (self.ask, self.units_per_em);
        let standin = match (&made, &ask.place) {
            (Err(_), Place::Master(m)) => super::text_preview::as_far_as_right(s, &PreviewPlace::Master(m.clone()))?,
            (Err(_), Place::Instance(i)) => super::text_preview::as_far_as_right(s, &PreviewPlace::Instance(*i))?,
            _ => (None, None),
        };
        let (shaper, wrong) = match (made, standin) {
            (Ok(shaper), _) => (shaper, None),
            (Err(_), (Some(shaper), wrong)) => (shaper, wrong),
            (Err(why), _) => {
                let names = plain_names(s, &self.font, &ask.lines);
                let dress = Dress::of(s, &ask.place, &names)?;
                let lines = names.iter().map(|line| plain_line(line, &dress, units_per_em, ask.rtl)).collect();
                return Ok(Lines { units_per_em, shaped: false, message: Some(format!("The text is not shaped: {why}")), passing: false, lines });
            }
        };
        let mut lines = self.lines(&shaper, &|gid| shaper.glyph_name(gid).and_then(|name| widths.get(name.as_ref())).copied());
        let dress = Dress::of(s, &ask.place, &[names_of(&lines)])?;
        for line in &mut lines {
            strings::hold(line, &|name| dress.anchors(name));
        }
        let message = wrong.or_else(|| lines.iter().find_map(|l| l.error.clone())).or_else(|| self.marks_left_out(&shaper, &lines, &dress));
        Ok(Lines { units_per_em, shaped: true, message, passing: false, lines })
    }
}

/// The glyph ids of the glyphs `lines` show.
fn gids_of(lines: &[StringLine], shaper: &PreviewShaper) -> Vec<u16> {
    names_of(lines).iter().flatten().filter_map(|name| shaper.glyph_id(name)).collect()
}

/// The glyphs a text of many lines shows, each line read by itself.
pub(super) fn glyphs_of_text(
    font: &Font,
    shaper: &PreviewShaper,
    text: &str,
    rtl: Option<bool>,
    features: &[FeatureSetting],
    language: Option<&str>,
) -> Vec<u16> {
    let look = Look { shaper, language, features, advance: &|_| None, units_per_em: 1.0 };
    let mut gids = BTreeSet::new();
    for line in text.split(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
        let reach = reaches(font, shaper, &LineText::Text(line.to_string()));
        for part in reach.chunks(MAX_STRING_ITEMS) {
            gids.extend(gids_of(&[strings::shape_string(part, rtl, &look)], shaper));
        }
    }
    gids.into_iter().collect()
}

/// The items of a line as the shaper reads them. A glyph the preview font lacks is left out.
fn reaches(font: &Font, shaper: &PreviewShaper, line: &LineText) -> Vec<Reach> {
    match line {
        LineText::Text(text) => {
            let known = shaper.nominal(text.chars());
            text.chars().zip(known).map(|(c, gid)| if gid.is_some() { Reach::Glyph(c) } else { Reach::Missing(c) }).collect()
        }
        // A glyph that is not there keeps its place in the count of items.
        LineText::Glyphs(names) => names.iter().map(|n| shaper.char_of(font, n, None).map_or(Reach::Missing('\u{FFFD}'), Reach::Glyph)).collect(),
    }
}

fn names_of(lines: &[StringLine]) -> Vec<Option<Arc<str>>> {
    let mut seen = std::collections::HashSet::new();
    let shown = lines.iter().flat_map(|l| &l.glyphs).filter_map(|g| match &g.shown {
        Shown::Glyph(name) => Some(name),
        Shown::Missing(_) => None,
    });
    shown.filter(|n| seen.insert(Arc::clone(n))).map(|n| Some(Arc::clone(n))).collect()
}

/// The characters of the font last asked about, and the glyphs they were read from. A window lays its lines out without a
/// shaper of the font in every frame until a build is done.
#[derive(Default)]
struct Letters(Option<(GlyphTable, Arc<Charmap>)>);

fn charmap(s: &mut Session, font: &Font) -> Arc<Charmap> {
    let same = |(a, b): (&Arc<Glyph>, &Arc<Glyph>)| Arc::ptr_eq(a, b) || (a.name == b.name && a.unicodes == b.unicodes && a.export == b.export);
    let kept = &mut s.slot_mut::<Letters>().0;
    let now = font.glyphs.as_arcs();
    let known = kept.take().filter(|(of, _)| of.len() == now.len() && of.as_arcs().iter().zip(now).all(same));
    let map = known.map_or_else(|| Arc::new(Charmap::new(font)), |(_, map)| map);
    *kept = Some((font.glyphs.clone(), Arc::clone(&map)));
    map
}

/// The glyph of each item of each line by its code point or name.
fn plain_names(s: &mut Session, font: &Font, lines: &[LineText]) -> Vec<Vec<Option<Arc<str>>>> {
    let map = charmap(s, font);
    let of = |line: &LineText| match line {
        LineText::Text(text) => text.chars().map(|c| map.glyph(c).cloned()).collect(),
        LineText::Glyphs(names) => names.iter().map(|n| font.glyphs.get(n).map(|g| Arc::from(g.name.as_str()))).collect(),
    };
    lines.iter().map(of).collect()
}

/// A line without shaping: its glyphs side by side.
fn plain_line(names: &[Option<Arc<str>>], dress: &Dress, units_per_em: f64, rtl: Option<bool>) -> StringLine {
    let mut line = StringLine { rtl: rtl.unwrap_or(false), ..StringLine::default() };
    let mut order: Vec<(usize, &Option<Arc<str>>)> = names.iter().enumerate().collect();
    if line.rtl {
        order.reverse();
    }
    for (item, name) in order {
        let (shown, advance) = match name {
            Some(name) => (Shown::Glyph(Arc::clone(name)), dress.advance(name).map_or(0.0, f64::from)),
            None => (Shown::Missing('\u{FFFD}'), units_per_em / 2.0),
        };
        line.glyphs.push(StringGlyph { shown, item, x: line.length, y: 0.0, advance, on: None });
        line.length += advance;
    }
    line
}

/// The advances and anchors of some glyphs at a place.
#[derive(Default)]
struct Dress {
    advances: HashMap<String, i32>,
    anchors: HashMap<String, Vec<AnchorAt>>,
}

impl Dress {
    fn of(s: &mut Session, place: &Place, lines: &[Vec<Option<Arc<str>>>]) -> Result<Dress> {
        let mut names: Vec<String> = lines.iter().flatten().flatten().map(|n| n.to_string()).collect();
        names.sort_unstable();
        names.dedup();
        let p = Params::new("textPreview.layout", &Value::Null)?;
        let (view, master) = super::preview_line::view_at(s, &p, place, &names, false)?;
        let mut part = Font::clone(&view);
        let held = crate::interp_cache::with_parts(&view, &names);
        part.glyphs = GlyphTable::from_glyphs(held.iter().filter_map(|n| view.glyphs.get(n).cloned()).collect());
        let mut out = Dress::default();
        for g in part.glyphs.iter() {
            if let Some(layer) = g.layer(&master)
                && layer.width.is_finite()
            {
                out.advances.insert(g.name.clone(), layer.width.round() as i32);
            }
        }
        let data = s.glyph_data_of(s.doc()?)?;
        let font = Arc::clone(&s.doc()?.font);
        let own = match crate::interp_cache::anchors_at(&font, &data, place, &names) {
            Ok(own) => own.and_then(|own| Some((own.masters.first()?.id.clone(), own))),
            Err(InterpError::Cancelled) => return Err(EngineError::Cancelled),
            Err(_) => None,
        };
        let (master, part) = own.unwrap_or((master, part));
        let anchors = glyphcraft_components::propagate::effective_anchors_for_master_with(&part, Some(&data), &master);
        let anchors = anchors.map(|a| a.anchors).unwrap_or_default();
        out.anchors = anchors.into_iter().map(|(name, list)| (name, list.into_iter().map(|a| (a.name, a.x, a.y)).collect())).collect();
        Ok(out)
    }

    fn advance(&self, name: &str) -> Option<i32> {
        self.advances.get(name).copied()
    }

    fn anchors(&self, name: &str) -> &[AnchorAt] {
        self.anchors.get(name).map_or(&[], Vec::as_slice)
    }
}

/// `textPreview.layout` with `lines`.
pub(super) fn query(s: &mut Session, p: &Params) -> Result<Value> {
    if let Some(key) = ["text", "font", "color", "palette", "orientation", "runs"].iter().find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("give `lines` without `{key}`")));
    }
    let bad = || p.bad("each of `lines` is a string or a list of glyph names");
    let lines = p.opt_array("lines")?.ok_or_else(bad)?;
    if lines.len() > MAX_LINES {
        return Err(p.bad(format!("`lines` holds at most {MAX_LINES} lines")));
    }
    let lines = lines
        .iter()
        .map(|line| match line {
            Value::String(text) => Ok(LineText::Text(text.clone())),
            Value::Array(names) => {
                names.iter().map(|n| n.as_str().map(str::to_string)).collect::<Option<Vec<_>>>().map(LineText::Glyphs).ok_or_else(bad)
            }
            _ => Err(bad()),
        })
        .collect::<Result<Vec<_>>>()?;
    let spoken = Spoken::of(p)?;
    let locale = spoken.locale.is_some().then(|| spoken.shaped()).flatten();
    let rtl = match p.opt_str("direction")? {
        None | Some("default") => None,
        Some("ltr") => Some(false),
        Some("rtl") => Some(true),
        Some(_) => return Err(p.bad("`direction` must be 'default', 'ltr' or 'rtl'")),
    };
    let font = Arc::clone(&s.doc()?.font);
    let ask = LinesAsk {
        lines,
        place: place(p, &font)?,
        script: spoken.script,
        language: spoken.language,
        locale,
        features: features_of(p)?,
        rtl,
        forms: false,
        finished: false,
    };
    let made = self::lines(s, &ask)?;
    let data = s.glyph_data()?;
    let master = match &ask.place {
        Place::Master(id) => id.clone(),
        Place::Instance(_) | Place::Location(_) => font.default_master()?.id.clone(),
    };
    // By the item of the text each glyph came from, and whether another glyph holds it.
    let of_line = |line: &StringLine| -> Vec<(usize, String, bool)> {
        let name = |g: &StringGlyph| if let Shown::Glyph(name) = &g.shown { Some((g.item, name.to_string(), g.on.is_some())) } else { None };
        line.glyphs.iter().filter_map(name).collect()
    };
    let named: Vec<Vec<(usize, String, bool)>> = made.lines.iter().map(of_line).collect();
    let lines = named.iter().map(|line| line.iter().map(|(item, name, held)| (*item, name.as_str(), *held)).collect());
    let missing = super::missing_anchors::missing_anchors(&font, &data, &master, lines);
    let mut out = made.json();
    if let Some(map) = out.as_object_mut() {
        map.insert("missingAnchors".into(), missing);
    }
    Ok(out)
}

impl Lines {
    /// As `textPreview.layout` replies.
    pub fn json(&self) -> Value {
        let lines: Vec<Value> = self
            .lines
            .iter()
            .map(|l| json!({"length": l.length, "rtl": l.rtl, "glyphs": l.glyphs.iter().map(glyph_json).collect::<Vec<_>>()}))
            .collect();
        json!({"unitsPerEm": self.units_per_em, "shaped": self.shaped, "message": self.message, "lines": lines})
    }
}

fn glyph_json(g: &StringGlyph) -> Value {
    let mut out = Map::new();
    let (key, name, source) = match &g.shown {
        Shown::Glyph(name) => ("name", name.to_string(), "font"),
        Shown::Missing(c) => ("char", c.to_string(), "fallback"),
    };
    out.insert(key.into(), json!(name));
    out.insert("source".into(), json!(source));
    out.insert("item".into(), json!(g.item));
    out.insert("x".into(), json!(g.x));
    out.insert("y".into(), json!(g.y));
    out.insert("advance".into(), json!(g.advance));
    if let Some(on) = &g.on {
        out.insert("on".into(), held_json(on));
    }
    Value::Object(out)
}

/// `on` of a reply: the glyph that holds a mark.
pub(super) fn held_json(on: &Held) -> Value {
    json!({
        "glyph": on.glyph,
        "anchor": on.anchor,
        "anchorAt": [on.anchor_at.0, on.anchor_at.1],
        "mark": on.mark,
        "markAt": [on.mark_at.0, on.mark_at.1],
        "offset": [on.offset.0, on.offset.1],
    })
}
