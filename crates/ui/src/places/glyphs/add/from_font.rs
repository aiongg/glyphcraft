//! From Font in Add Glyphs: the glyphs of another font, open or a file, that this one lacks. They come with their drawings,
//! sidebearings, anchors and characters, and with the components they are made of where the font lacks those too. The
//! engine does it (`document.takeFrom`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::doc_ref;
use glyphcraft_engine::file_access::{self, Scope};
use glyphcraft_engine::other_font::{Matched, OtherFont, Parts};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, PropsCache, Shape};
use serde_json::{Map, Value, json};

use super::super::{Glyphs, GlyphsWords, dialog, fill};
use super::{AddWords, Adding, CELL, ROWS, SIGN, Source, WIDE, cells, counts, name_in, tabs};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::compare::DISK;
use crate::places::kit::panel::{self, Button, Choice, DialogPress, List, Row, RowTurn};
use crate::places::kit::{self, press_on};
use crate::places::release::work::{Desk, Running};
use crate::places::shared::ink::Ink;
use crate::places::shared::letters::LetterWords;
use crate::places::shared::order::{Kind, Order};
use crate::places::shared::store::Drawn;
use crate::places::tokens::{Look, font, part, size};

craft::ui::words! {
    /// The words of From Font.
    pub struct FromFontWords {
        font: "glyphcraftFromFont.font" = "Font";
        open_font: "glyphcraftFromFont.openFont" = "Open Font…";
        choose_title: "glyphcraftFromFont.chooseTitle" = "Open Font";
        fonts: "glyphcraftFromFont.fonts" = "Fonts";
        no_window: "glyphcraftFromFont.noWindow" = "No file window available";
        no_font: "glyphcraftFromFont.noFont" = "No other open font";
        reading: "glyphcraftFromFont.reading" = "Reading font…";
        failed: "glyphcraftFromFont.failed" = "Font not readable";
        scaled: template "glyphcraftFromFont.scaled" = "Scaled from {n} units per em";
        /// The masters of the open font the other one has none for, and the master of the other font they get.
        drawn_as: template "glyphcraftFromFont.drawnAs" = "Drawn as {from}: {masters}";
        /// At a glyph that was left out and comes all the same: `glyph` is made of it.
        needed: template "glyphcraftFromFont.needed" = "{name}: needed by {glyph}";
    }
}

/// Longest path one can send.
const MAX_PATH: usize = 4_096;
/// The height of the baseline under the middle of a cell, in parts of the size of the sign.
const BASELINE: f32 = 0.3;

/// The font the glyphs come from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Giver {
    /// An open document.
    Open(u64),
    File(PathBuf),
}

/// A row of the list of fonts.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pick {
    Font(Giver),
    /// Choose a file.
    Browse,
}

/// What an offer is made for.
#[derive(Clone)]
struct Asked {
    into: Arc<Font>,
    from: Giver,
    /// The font of an open document.
    there: Option<Arc<Font>>,
    /// Another number, and a file is read again.
    turn: u32,
}

impl Asked {
    /// Whether it is about the font that is chosen now, whatever changed in it or in the open one since.
    fn is_about(&self, from: Option<&Giver>, turn: u32) -> bool {
        Some(&self.from) == from && self.turn == turn
    }
}

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        let there = match (&self.there, &other.there) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        Arc::ptr_eq(&self.into, &other.into) && self.from == other.from && there && self.turn == other.turn
    }
}

/// A glyph the font lacks.
struct Offered {
    name: Arc<str>,
    /// It is made of components alone.
    built: bool,
    /// Nothing is drawn in it.
    empty: bool,
}

/// What the other font has that this one lacks.
struct Offer {
    font: Arc<Font>,
    /// The file it was read from.
    file: Option<OtherFont>,
    data: Arc<GlyphData>,
    /// The units per em it has, when the open font has others.
    scaled: Option<u16>,
    /// The master there whose drawings a master gets, for those that go with one: the id here, the id there.
    masters: Vec<(String, String)>,
    /// The master it starts from.
    start: String,
    /// The masters here that go with none there get the drawings of `start`: what it is called, and the names of those.
    drawn_as: Option<(String, String)>,
    /// The glyphs by kind, as lists show them.
    glyphs: Vec<Offered>,
    kinds: Vec<(Kind, std::ops::Range<usize>)>,
}

impl Offer {
    fn of(into: &Font, font: &Arc<Font>, file: Option<OtherFont>, data: Arc<GlyphData>) -> Offer {
        let matched = Matched::of(into, font);
        let lacks: HashSet<&str> = matched.gone.iter().map(|glyph| glyph.name.as_str()).collect();
        let (start, called) = font.default_master().map(|m| (m.id.clone(), font.master_name(m).to_string())).unwrap_or_default();
        let mut props = PropsCache::default();
        props.update(font, &data);
        let order = Order::of(font, &props, Some(&data));
        let (mut glyphs, mut kinds) = (Vec::with_capacity(lacks.len()), Vec::new());
        for (kind, places) in &order.sections {
            let first = glyphs.len();
            let entries = order.entries.get(places.clone()).unwrap_or_default();
            glyphs.extend(entries.iter().filter(|entry| lacks.contains(&*entry.name)).map(|entry| {
                let shapes = font
                    .glyph(&entry.name)
                    .and_then(|glyph| glyph.layer(&start).or_else(|| glyph.layers.first()))
                    .map(|layer| layer.shapes.as_slice())
                    .unwrap_or_default();
                let built = !shapes.is_empty() && shapes.iter().all(|shape| matches!(shape, Shape::Component(_)));
                Offered { name: Arc::clone(&entry.name), built, empty: shapes.is_empty() }
            }));
            if glyphs.len() > first {
                kinds.push((*kind, first..glyphs.len()));
            }
        }
        let mut masters: Vec<(String, String)> =
            into.masters.iter().filter_map(|master| Some((master.id.clone(), matched.goes_with(&master.id)?.to_string()))).collect();
        // Of a font with one master there is nothing to choose for the first master here.
        if masters.is_empty() && font.masters.len() == 1 {
            masters.clone_from(&matched.masters);
        }
        let alone = into.masters.iter().filter(|master| !masters.iter().any(|(here, _)| *here == master.id));
        let alone: Vec<&str> = alone.map(|master| into.master_name(master)).collect();
        let drawn_as = (!alone.is_empty()).then(|| (called, alone.join(", ")));
        let had = file.as_ref().map_or(font.units_per_em, |file| file.scaled.unwrap_or(font.units_per_em));
        let scaled = (had != into.units_per_em).then_some(had);
        Offer { font: Arc::clone(font), file, data, scaled, masters, start, drawn_as, glyphs, kinds }
    }

    /// What comes into the font when `chosen` are added.
    fn coming<'n>(&self, into: &Font, chosen: impl Iterator<Item = &'n str>) -> Coming {
        let plan = Matched::of(into, &self.font).plan(&self.data, chosen, Parts::Missing, None, false);
        Coming { names: plan.letters.into_iter().chain(plan.along).collect(), needed_by: plan.needed_by }
    }
}

/// What comes into the font.
#[derive(Default)]
struct Coming {
    /// The glyphs that were chosen, and the parts of them that the font lacks.
    names: HashSet<String>,
    /// For each of those parts a glyph that is made of it.
    needed_by: HashMap<String, String>,
}

type Job = Running<Result<Offer, String>>;

/// The state of From Font.
#[derive(Default)]
pub(super) struct Giving {
    from: Option<Giver>,
    /// The file that was chosen last, which stays in the list.
    file: Option<PathBuf>,
    turn: u32,
    /// The scope of whoever chose the file.
    scope: Scope,
    job: Option<(Asked, Job)>,
    offer: Option<(Asked, Result<Offer, String>)>,
    /// The glyphs one left out.
    without: HashSet<Arc<str>>,
    /// What comes ([`Offer::coming`]); `None` when what is left out changed.
    coming: Option<Rc<Coming>>,
    /// The glyphs as they were drawn for the preview, at the master `drawn_at`.
    drawn: HashMap<Arc<str>, Rc<Drawn>>,
    drawn_at: String,
    /// The engine was asked and has not answered.
    waits: bool,
    /// Why the engine did not add them.
    refused: Option<String>,
}

impl Giving {
    pub(super) fn waits(&self) -> bool {
        self.waits
    }

    pub(super) fn refused(&mut self, why: &str) {
        (self.refused, self.waits) = (Some(why.to_string()), false);
        // A file may have other glyphs by now.
        self.turn = self.turn.wrapping_add(1);
        self.coming = None;
    }

    fn choose(&mut self, from: Giver) {
        if let Giver::File(path) = &from {
            self.file = Some(path.clone());
            self.turn = self.turn.wrapping_add(1);
            self.scope = file_access::scope();
        }
        self.from = Some(from);
        self.without.clear();
        (self.coming, self.refused) = (None, None);
    }

    /// Takes the offer that came, and asks for another one when a font or the choice changed.
    fn tend(&mut self, cx: &mut PlaceCx<'_>) {
        let here = cx.view.doc.id;
        let open = |id: u64| cx.app.session.documents().iter().find(|doc| doc.id == id && id != here);
        // An open font may have been closed since.
        if matches!(&self.from, Some(Giver::Open(id)) if open(*id).is_none()) {
            self.from = None;
            self.without.clear();
            self.coming = None;
        }
        if self.from.is_none() {
            let first = cx.app.session.documents().iter().find(|doc| doc.id != here).map(|doc| Giver::Open(doc.id));
            self.from = first.or_else(|| self.file.clone().map(Giver::File));
        }
        let Some(from) = self.from.clone() else {
            (self.job, self.offer) = (None, None);
            return;
        };
        let there = if let Giver::Open(id) = &from { open(*id).map(|doc| Arc::clone(&doc.font)) } else { None };
        let now = Asked { into: Arc::clone(&cx.view.doc.font), from, there, turn: self.turn };
        if let Some((of, running)) = self.job.take()
            && of == now
        {
            match running.take() {
                Some(out) => {
                    self.coming = None;
                    self.drawn.clear();
                    self.offer = Some((of, out.and_then(|offer| offer)));
                }
                None => self.job = Some((of, running)),
            }
        }
        if self.job.is_some() || self.offer.as_ref().is_some_and(|(of, _)| *of == now) {
            return;
        }
        // A file is read once, also when the open font changes.
        let read = match &self.offer {
            Some((of, Ok(offer))) if of.is_about(Some(&now.from), now.turn) => offer.file.clone(),
            _ => None,
        };
        let of = now.clone();
        let job = move |session: &mut Session, _: &Desk| {
            let data = session.glyph_data().map_err(|e| e.to_string())?;
            let (font, file) = match (&now.from, now.there) {
                (Giver::File(path), _) => {
                    let em = now.into.units_per_em;
                    let read = read.filter(|file| file.font.units_per_em == em).map_or_else(|| OtherFont::read(path, em), Ok);
                    let file = read.map_err(|e| e.to_string())?;
                    (Arc::clone(&file.font), Some(file))
                }
                (Giver::Open(_), Some(font)) => (font, None),
                (Giver::Open(_), None) => return Err(String::new()),
            };
            Ok(Offer::of(&now.into, &font, file, data))
        };
        let scope = if matches!(of.from, Giver::File(_)) { self.scope.clone() } else { file_access::scope() };
        self.job = scope.run(|| Running::start(cx, "read another font", job)).map(|running| (of, running));
    }

    /// Works out what comes, once per change of what is left out or of a font.
    fn count(&mut self) -> Rc<Coming> {
        if let Some(coming) = &self.coming {
            return Rc::clone(coming);
        }
        let coming = match self.offer.as_ref().filter(|(of, _)| of.is_about(self.from.as_ref(), self.turn)) {
            Some((of, Ok(offer))) => {
                let chosen = offer.glyphs.iter().filter(|glyph| !self.without.contains(&glyph.name));
                offer.coming(&of.into, chosen.map(|glyph| &*glyph.name))
            }
            _ => return Rc::default(),
        };
        let coming = Rc::new(coming);
        self.coming = Some(Rc::clone(&coming));
        coming
    }

    /// Leaves glyphs out, or takes them in again.
    fn leave(&mut self, names: Vec<Arc<str>>, out: bool) {
        for name in names {
            if out {
                self.without.insert(name);
            } else {
                self.without.remove(&name);
            }
        }
        (self.coming, self.refused) = (None, None);
    }
}

/// What the hand did in a pass.
#[derive(Default)]
struct Done {
    from: Option<Source>,
    pick: Option<Pick>,
    /// The place of a kind that was pressed, and whether its glyphs are to be left out.
    kind: Option<(usize, bool)>,
    /// The same for the place of one glyph.
    glyph: Option<(usize, bool)>,
    press: Option<DialogPress>,
}

impl Glyphs {
    /// Opens Add Glyphs at From Font, or goes there in the open dialog. `path` is a file to take glyphs from.
    pub(in crate::places::glyphs) fn open_from_font(&mut self, path: Option<&str>) {
        let mut adding = match self.open.take() {
            Some(dialog::Open::Add(adding)) => adding,
            _ => Box::default(),
        };
        adding.from = Source::Font;
        if let Some(path) = path.filter(|p| DISK && p.len() <= MAX_PATH).map(PathBuf::from).filter(|p| p.is_absolute()) {
            adding.giving.choose(Giver::File(path));
        }
        self.open = Some(dialog::Open::Add(adding));
    }

    pub(super) fn font_dialog(ui: &mut Ui, mut adding: Box<Adding>, cx: &mut PlaceCx<'_>, glyphs: &GlyphsWords) -> Option<Box<Adding>> {
        let words = Env::of(ui).words::<AddWords>();
        let own = Env::of(ui).words::<FromFontWords>();
        let kind_words = Env::of(ui).words::<LetterWords>();
        let t = Tongue::of(ui);
        let giving = &mut adding.giving;
        giving.tend(cx);
        let coming = giving.count();

        let here = cx.view.doc.id;
        let open = doc_ref::choices(&cx.app.session, |doc| doc.id != here).into_iter();
        let mut choices: Vec<Choice<Pick>> =
            open.filter_map(|(doc, label)| Some(Choice::new(Pick::Font(Giver::Open(doc_ref::id_in(&doc)?)), label))).collect();
        if let Some(path) = &giving.file {
            let name = path.file_name().map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy()).into_owned();
            choices.push(Choice::new(Pick::Font(Giver::File(path.clone())), name));
        }
        if DISK {
            choices.push(Choice::new(Pick::Browse, own.open_font.as_str()));
        }
        let now = giving.from.clone().map(Pick::Font);
        let held = cx.view.weight().and_then(|weight| weight.nearest());

        // After a change of a font the offer before stays until the next one comes.
        let shown = giving.offer.as_ref().filter(|(of, _)| of.is_about(giving.from.as_ref(), giving.turn));
        let offer = shown.and_then(|(_, offer)| offer.as_ref().ok());
        let fresh = giving.job.is_none();
        let nothing = match shown {
            _ if giving.from.is_none() => own.no_font.as_str(),
            Some((_, Ok(_))) => glyphs.nothing_missing.as_str(),
            Some((_, Err(_))) if fresh => own.failed.as_str(),
            _ => own.reading.as_str(),
        };
        let at = |offer: &Offer| {
            let there = held.and_then(|held| offer.masters.iter().find(|(here, _)| here == held));
            there.map_or_else(|| offer.start.clone(), |(_, there)| there.clone())
        };
        let master = offer.map(at).unwrap_or_default();
        if giving.drawn_at != master {
            giving.drawn.clear();
            giving.drawn_at.clone_from(&master);
        }
        let comes = |glyph: &&Offered| coming.names.contains(&*glyph.name);
        let those = || offer.into_iter().flat_map(|offer| &offer.glyphs).filter(comes);
        let built = fill(words.from_components.as_str(), "count", &t.count(those().filter(|glyph| glyph.built).count()));
        let empty = fill(words.empty.as_str(), "count", &t.count(those().filter(|glyph| glyph.empty).count()));
        let main = counted(&t, &words.add, coming.names.len());
        let off = coming.names.is_empty() || !fresh || giving.waits;
        // Why the engine refused, or why the file cannot be read.
        let unread = || shown.and_then(|(_, offer)| offer.as_ref().err()).filter(|why| fresh && !why.is_empty());
        let why = giving.refused.as_ref().or_else(unread).cloned();
        let mut notes: Vec<String> = Vec::new();
        if let Some(offer) = offer.filter(|offer| !offer.glyphs.is_empty()) {
            notes.extend(offer.scaled.map(|n| own.scaled.fill(&[("n", t.count(usize::from(n)).as_str())])));
            notes.extend(offer.drawn_as.as_ref().map(|(from, masters)| own.drawn_as.fill(&[("from", from.as_str()), ("masters", masters.as_str())])));
        }
        let notes = notes.join("  ");

        let segments = tabs(&words);
        let (ink, without, drawn) = (cx.ink, &giving.without, &mut giving.drawn);
        let (done, closed) = dialog::show(ui, "glyphs.add", words.title.as_str(), WIDE, |ui| {
            let mut done = Done::default();
            panel::dialog(ui, "add", |ui| {
                let rect = panel::one(ui);
                done.from = panel::segments(ui, rect, Some(Source::Font), &segments);
                let rect = panel::row(ui, own.font.as_str());
                done.pick = List::new(own.font.as_str(), now.as_ref(), &choices).show(ui, rect);
                done.kind = kinds(ui, offer, (&*coming, without), &words, &kind_words);
                done.glyph = preview(ui, offer, (&*coming, without), &master, (ink, &mut *drawn), (&*own, nothing));
                counts(ui, &built, &empty);
                if !notes.is_empty() {
                    let line = ui.allocate_space(vec2(ui.available_width(), size::line(18.0))).1;
                    kit::lay_line(ui, line.left_center(), &notes, font(part::TEXT), Look::of(ui).quiet, line.width());
                }
                if let Some(why) = &why {
                    dialog::refusal(ui, why);
                }
            });
            done.press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(&main).off(off));
            done
        });
        let done = done.unwrap_or_default();
        let kind = done.kind.and_then(|(nth, out)| Some((offer?.kinds.get(nth)?.1.clone(), out)));
        let one = done.glyph.map(|(nth, out)| (nth..nth.saturating_add(1), out));
        let left = kind.or(one).and_then(|(places, out)| {
            let names = offer?.glyphs.get(places)?.iter().map(|glyph| Arc::clone(&glyph.name)).collect();
            Some((names, out))
        });
        if let Some((names, out)) = left {
            giving.leave(names, out);
        }
        if closed || done.press == Some(DialogPress::Cancel) {
            return None;
        }
        if done.press == Some(DialogPress::Main) && !off {
            giving.take(cx);
        }
        match done.pick {
            Some(Pick::Font(from)) => giving.choose(from),
            Some(Pick::Browse) => {
                let request =
                    PickRequest::open("document").title(own.choose_title.as_str()).filter(own.fonts.as_str(), crate::app::open::OPEN_EXTENSIONS);
                cx.pick_for(request, FromFontWords::english().no_window.as_str(), "path", json!({ "add": "font" }));
            }
            None => {}
        }
        if let Some(from) = done.from {
            adding.show(from);
        }
        Some(adding)
    }
}

impl Giving {
    /// Asks the engine for what was chosen. The dialog closes with the reply.
    fn take(&mut self, cx: &mut PlaceCx<'_>) {
        let Some((of, Ok(offer))) = &self.offer else { return };
        // In the order of the other font, so that each finds the glyph it followed there.
        let chosen: HashSet<&str> = offer.glyphs.iter().filter(|glyph| !self.without.contains(&glyph.name)).map(|glyph| &*glyph.name).collect();
        let names: Vec<&str> = offer.font.glyphs.iter().map(|glyph| glyph.name.as_str()).filter(|name| chosen.contains(name)).collect();
        let mut params = Map::new();
        match &of.from {
            Giver::Open(id) => _ = params.insert("sourceDocument".into(), json!(doc_ref::of(*id))),
            Giver::File(path) => _ = params.insert("path".into(), json!(path.to_string_lossy())),
        }
        params.insert("glyphs".into(), json!(names));
        params.insert("parts".into(), json!("missing"));
        // The file may have changed since it was read, and so may what goes together.
        params.insert("onExisting".into(), json!("keep"));
        if let Some(file) = &offer.file {
            cx.old_window().session.lend_font(file);
        }
        cx.ask("dialog", "document.takeFrom", Value::Object(params));
        (self.waits, self.refused) = (true, None);
    }
}

/// The kinds of glyphs the font lacks, each with how many. A dash stands before one of which some do not come. Gives the
/// place of the one pressed, and whether its glyphs are to be left out: they are taken in again when one of them is `without`,
/// also where all of them come because others need them.
fn kinds(
    ui: &mut Ui,
    offer: Option<&Offer>,
    (coming, without): (&Coming, &HashSet<Arc<str>>),
    words: &AddWords,
    called: &LetterWords,
) -> Option<(usize, bool)> {
    let mut pressed = None;
    let t = Tongue::of(ui);
    let high = ROWS * part::row();
    let all = offer.map(|offer| offer.kinds.as_slice()).unwrap_or_default();
    dialog::paper(ui, 1, |ui| {
        ui.set_min_height(high);
        panel::long_list(ui, ("add", Source::Font as u8), high, all.len(), |ui, nth| {
            let Some((kind, places)) = all.get(nth) else { return };
            let glyphs = offer.and_then(|offer| offer.glyphs.get(places.clone())).unwrap_or_default();
            let out = glyphs.iter().filter(|glyph| !coming.names.contains(&*glyph.name)).count();
            let on = match out {
                0 => Some(true),
                out if out == glyphs.len() => Some(false),
                _ => None,
            };
            let quiet = fill(words.lacks.as_str(), "count", &t.count(glyphs.len()));
            let (_, turn) = Row::new(("add", called.kind(*kind)), called.kind(*kind)).plain().check(on).quiet(&quiet).show(ui);
            if matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open | RowTurn::Check(_))) {
                pressed = Some((nth, on == Some(true) && !glyphs.iter().any(|glyph| without.contains(&glyph.name))));
            }
        });
    });
    pressed
}

/// The glyphs the font lacks, as the other font draws them; those that don't come are pale. Gives the place of the one
/// pressed, and whether it is to be left out. `nothing` stands there when there are none.
fn preview(
    ui: &mut Ui,
    offer: Option<&Offer>,
    (coming, without): (&Coming, &HashSet<Arc<str>>),
    master: &str,
    (ink, drawn): (&Ink, &mut HashMap<Arc<str>, Rc<Drawn>>),
    (words, nothing): (&FromFontWords, &str),
) -> Option<(usize, bool)> {
    let look = Look::of(ui);
    let mut pressed = None;
    let glyphs = offer.map(|offer| offer.glyphs.as_slice()).unwrap_or_default();
    cells(ui, glyphs.len(), nothing, |ui, rect, nth| {
        let (Some(offer), Some(glyph)) = (offer, glyphs.get(nth)) else { return };
        let on = coming.names.contains(&*glyph.name);
        let response = press_on(ui, rect, ui.scope_id().with(("offered", &glyph.name)), &glyph.name, true, on);
        if response.hovered() {
            ui.painter().rect_filled(rect, look.radius_chip, look.hover);
        }
        let colour = if on { look.ink } else { look.ink.gamma_multiply(part::OFF) };
        let letter = drawn.entry(Arc::clone(&glyph.name)).or_insert_with(|| {
            let there = offer.font.glyph(&glyph.name);
            Rc::new(there.map_or_else(|| Drawn::new(Default::default(), 0.0), |there| Drawn::of(&offer.font, there, master)))
        });
        match letter.bounds {
            Some(bounds) => {
                // One that is wider than the cell is drawn smaller.
                let em = f32::from(offer.font.units_per_em).max(1.0);
                let wide = (bounds.x1 - bounds.x0) as f32;
                let scale = (SIGN / em).min((CELL.x - part::XS) / wide.max(1.0));
                let middle = (bounds.x0 + bounds.x1) as f32 / 2.0;
                let origin = pos2(rect.center().x - middle * scale, rect.center().y + SIGN * BASELINE);
                let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
                ink.letter(&clip, letter, origin, scale, colour);
            }
            None => name_in(ui, rect, &glyph.name, colour),
        }
        // One that was left out and is needed is taken in again by a press.
        let needed = coming.needed_by.get(&*glyph.name).filter(|_| without.contains(&glyph.name));
        let tip = needed.map_or_else(|| glyph.name.to_string(), |by| words.needed.fill(&[("name", &*glyph.name), ("glyph", by.as_str())]));
        if response.on_hover_text(tip).clicked() {
            pressed = Some((nth, on && needed.is_none()));
        }
    });
    pressed
}
