//! The fonts of the list as their rows show them. A font is read and made ready on a thread of its own, one after the
//! other, and let go when Start no longer shows. [`Faces::shown`] sets a line of words in one of them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_engine::guard;
use glyphcraft_model::{Font, axes};
use glyphcraft_spacing::kerning::KernIndex;
use glyphcraft_textlayout::bidi::is_strong_rtl;
use glyphcraft_textlayout::{Charmap, Direction, Item, LENGTH_RANGE, Options, Text};

use crate::app::GlyphCraftApp;
use crate::places::shared::store::Drawn;

/// The largest file that is read to show its font. One that is larger has its name in the window's own face.
const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Most characters of a line that are set: more than fit in a window.
const MAX_SET: usize = 400;

/// Which font a row stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    /// An open one, by its document.
    Open(u64),
    File(PathBuf),
}

/// A font that can set words.
struct Face {
    font: Arc<Font>,
    master: String,
    letters: Charmap,
    kerning: KernIndex,
}

/// Words set in a font, from left to right.
pub struct Line {
    /// The letters with their places, in font units.
    pub letters: Vec<(Rc<Drawn>, f64)>,
    pub em: f64,
}

impl Face {
    fn of(font: Arc<Font>) -> Option<Face> {
        let master = axes::origin(&font).or(font.masters.first())?.id.clone();
        Some(Face { master, letters: Charmap::new(&font), kerning: KernIndex::new(&font), font })
    }

    fn read(path: &Path) -> Option<Face> {
        if std::fs::metadata(path).ok()?.len() > MAX_FILE {
            return None;
        }
        let (font, _) = glyphcraft_engine::io::open(path, None).ok()?;
        Face::of(Arc::new(font))
    }

    /// `words` with the kerning of the font. A letter it lacks leaves its room empty. `None` when it has none of them, and
    /// for `whole` words when it lacks one.
    fn line(&self, words: &str, whole: bool) -> Option<Line> {
        let words: Vec<char> = words.chars().take(MAX_SET).collect();
        let items: Vec<Item> = words.iter().map(|c| self.letters.item(*c)).collect();
        let mut text = Text::new();
        text.insert(0, items).ok()?;
        let to_left = words.iter().find(|c| c.is_alphabetic()).is_some_and(|c| is_strong_rtl(*c));
        let options = Options {
            direction: if to_left { Direction::Rtl } else { Direction::Ltr },
            line_width: *LENGTH_RANGE.end(),
            single_line: true,
            index: Some(&self.kerning),
            bidi: true,
            ..Options::default()
        };
        let layout = glyphcraft_textlayout::layout(&self.font, &self.master, &text, &options).ok()?;
        // A line that runs to the left ends at 0.
        let shift = if to_left { layout.lines.first().map_or(0.0, |line| line.length) } else { 0.0 };
        let mut made: HashMap<Arc<str>, Rc<Drawn>> = HashMap::new();
        let mut letters = Vec::new();
        for (c, placed) in words.iter().zip(&layout.placed) {
            let drawn = placed.glyph.as_ref().and_then(|name| {
                if let Some(drawn) = made.get(name) {
                    return Some(Rc::clone(drawn));
                }
                let drawn = Rc::new(Drawn::of(&self.font, self.font.glyph(name)?, &self.master));
                made.insert(Arc::clone(name), Rc::clone(&drawn));
                Some(drawn)
            });
            match drawn.filter(|drawn| drawn.bounds.is_some()) {
                Some(drawn) => letters.push((drawn, placed.x + shift)),
                None if whole && !c.is_whitespace() => return None,
                None => {}
            }
        }
        (!letters.is_empty()).then(|| Line { letters, em: f64::from(self.font.units_per_em.max(1)) })
    }
}

/// A font that was made ready.
struct Known {
    which: Which,
    /// The open font it was made of; `None` for one from a file.
    of: Option<Arc<Font>>,
    /// `None` when it cannot be read.
    face: Option<Face>,
    /// The words set last, whether as a whole, and how they came out.
    set: Option<(String, bool, Option<Line>)>,
}

/// A font that is being made ready.
struct Job {
    which: Which,
    of: Option<Arc<Font>>,
    landing: Arc<Mutex<Option<Option<Face>>>>,
}

#[derive(Default)]
pub struct Faces {
    known: Vec<Known>,
    job: Option<Job>,
}

/// Whether both are the same state of an open font, or both none.
fn same(one: Option<&Arc<Font>>, other: Option<&Arc<Font>>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => Arc::ptr_eq(one, other),
        (None, None) => true,
        _ => false,
    }
}

impl Faces {
    /// Takes what a thread made and begins with the next of `fonts` that is not ready; an open one is given with its
    /// letters as they are now. Call it in every pass that shows them.
    pub fn keep(&mut self, app: &GlyphCraftApp, ctx: &egui::Context, fonts: &[(Which, Option<Arc<Font>>)]) {
        if let Some(Job { which, of, landing }) = self.job.take() {
            let landed = landing.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(face) = landed {
                self.known.retain(|known| known.which != which);
                self.known.push(Known { which, of, face, set: None });
            } else {
                self.job = Some(Job { which, of, landing });
            }
        }
        self.known.retain(|known| fonts.iter().any(|(which, _)| *which == known.which));
        if self.job.is_some() {
            return;
        }
        let ready = |which: &Which, font: Option<&Arc<Font>>| self.known.iter().any(|k| k.which == *which && same(k.of.as_ref(), font));
        let Some((which, of)) = fonts.iter().find(|(which, font)| !ready(which, font.as_ref())).cloned() else { return };
        let landing = Arc::new(Mutex::new(None));
        let (there, ctx) = (Arc::clone(&landing), ctx.clone());
        let (font, path) = match &which {
            Which::Open(_) => (of.clone(), None),
            Which::File(path) => (None, Some(path.clone())),
        };
        let run = move || {
            let make = || match (font, path) {
                (Some(font), _) => Face::of(font),
                (None, Some(path)) => Face::read(&path),
                (None, None) => None,
            };
            let face = guard::catch_panic(make).ok().flatten();
            *there.lock().unwrap_or_else(PoisonError::into_inner) = Some(face);
            ctx.request_repaint();
        };
        app.control.own_scope().run(|| crate::jobs::spawn(&app.host, "start.font", run));
        self.job = Some(Job { which, of, landing });
    }

    /// The family name of a font, and `sample` set in it; without a sample its name, which shows whole or not at all.
    /// `None` until the font is ready, and when it cannot be read.
    pub fn shown(&mut self, which: &Which, sample: &str) -> Option<(&str, Option<&Line>)> {
        let known = self.known.iter_mut().find(|known| known.which == *which)?;
        let face = known.face.as_ref()?;
        let whole = sample.is_empty();
        let words = if whole { face.font.family_name.as_str() } else { sample };
        if known.set.as_ref().is_none_or(|(set, as_whole, _)| set != words || *as_whole != whole) {
            known.set = Some((words.to_string(), whole, face.line(words, whole)));
        }
        Some((face.font.family_name.as_str(), known.set.as_ref().and_then(|(_, _, line)| line.as_ref())))
    }

    /// Lets go of every font.
    pub fn clear(&mut self) {
        self.known.clear();
    }
}
