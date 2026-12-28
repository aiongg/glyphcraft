//! 23.5.4 Which Font to Open: the fonts of a collection, each with a word in its own drawing, to tick. The shell asks and
//! shows this in its dialog. The fonts are read one after another on a thread of their own.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{FontsInFile, Ui, Value, json};
use glyphcraft_widgets::blocks::{Count, Entry, Fill, PickList, Rows, Sample, sample};
use glyphcraft_widgets::sample_word;

/// The most fonts of a file that are read for their word; a file can hold thousands.
const DRAWN: usize = 24;

struct Fonts {
    list: PickList,
    /// The file and the number in it of each font, until the thread has them.
    wanted: Vec<(PathBuf, u64)>,
    reading: Option<Receiver<(usize, Sample)>>,
    words: Vec<Option<Sample>>,
}

/// The dialog's content for the question `file.questions` asks about a collection.
pub fn in_file(question: &Value) -> Box<dyn FontsInFile> {
    let answers = question.get("answers").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let mut entries = Vec::new();
    let mut wanted = Vec::new();
    for answer in answers {
        let Some(params) = answer.get("params") else { continue };
        let (Some(path), Some(face)) = (params.get("path").and_then(Value::as_str), params.get("face").and_then(Value::as_u64)) else { continue };
        let name = answer.get("label").and_then(Value::as_str).unwrap_or_default().to_owned();
        entries.push(Entry { id: wanted.len().to_string(), count: Count::Words(name.clone()), name, ..Entry::default() });
        wanted.push((PathBuf::from(path), face));
    }
    let words = vec![None; wanted.len()];
    let list = PickList::new(entries).rows(Rows::Sample).row_ticks().marked_by_keys().plain_end().leaving(0.0).ticking(["0".to_owned()]);
    Box::new(Fonts { list, wanted, reading: None, words })
}

/// The word of one font of a file; `None` when it can't be read.
fn word(path: &std::path::Path, face: u64) -> Option<Sample> {
    let mut session = Session::new();
    session.execute("file.open", &json!({ "path": path.to_string_lossy(), "face": face })).ok()?;
    let font = std::sync::Arc::clone(&session.doc().ok()?.font);
    let names = sample_word::names(&font);
    let answer = session.query("font.glyphOutlines", &json!({ "glyphs": names })).ok()?;
    Some(sample_word::read(&names, font.units_per_em, &answer))
}

impl FontsInFile for Fonts {
    fn show(&mut self, ui: &mut Ui) {
        if !self.wanted.is_empty() {
            let wanted: Vec<_> = std::mem::take(&mut self.wanted).into_iter().take(DRAWN).collect();
            let (give, take) = channel();
            let (ctx, asking) = (ui.ctx().clone(), ui.ctx().viewport_id());
            let started = std::thread::Builder::new().name("fonts of a file".to_owned()).spawn(move || {
                for (at, (path, face)) in wanted.into_iter().enumerate() {
                    // The dialog is gone when nobody takes it.
                    if let Some(word) = word(&path, face)
                        && give.send((at, word)).is_err()
                    {
                        return;
                    }
                    ctx.request_repaint_of(asking);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            });
            self.reading = started.ok().map(|_| take);
        }
        for (at, word) in self.reading.iter().flat_map(|reading| reading.try_iter()) {
            if let Some(place) = self.words.get_mut(at) {
                *place = Some(word);
            }
        }
        let words = &self.words;
        let mut picture = |ui: &mut Ui, entry: &Entry| {
            sample(ui, entry.id.parse::<usize>().ok().and_then(|at| words.get(at)).and_then(Option::as_ref));
        };
        self.list.show(ui, Fill::default().picture(&mut picture));
    }

    fn taken(&self) -> Vec<usize> {
        let mut taken: Vec<usize> = self.list.ticked().iter().filter_map(|id| id.parse().ok()).collect();
        taken.sort_unstable();
        taken
    }
}
