//! 23.5.8 Browse Versions: the earlier states of the file that each save keeps, newest first, by their day, each with how many
//! glyphs differ from now. Beside them those glyphs of the one in hand. Versions are read on threads of their own, as a large
//! font takes a moment.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use craft::i18n::{DateTime, TimeZone};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, json, plain};
use glyphcraft_widgets::blocks::{Count, Entry, Fill, OneSize, PickList, ThenNow, headline_quiet, then_now};

/// The most letters shown of a version, and the most versions counted.
const MOST: usize = 2_000;
const COUNTED: usize = 200;

/// What a version holds that differs from the font as it is now.
struct Seen {
    letters: Vec<ThenNow>,
    size: OneSize,
    /// All that differ, also those that aren't shown.
    differ: usize,
}

struct Kept {
    id: String,
    file: PathBuf,
    saved: u64,
}

#[derive(Default)]
pub struct Versions {
    kept: Rc<RefCell<Option<Vec<Kept>>>>,
    asked: bool,
    list: Option<PickList>,
    /// The counts of the versions, as they come.
    counts: Option<Receiver<(usize, usize)>>,
    reading: Option<Receiver<Result<Seen, String>>>,
    seen: Option<Result<Seen, String>>,
    /// The version `reading` and `seen` are about.
    of: Option<usize>,
}

fn local(seconds: u64) -> DateTime {
    DateTime::from_unix(i64::try_from(seconds).unwrap_or(i64::MAX), TimeZone::Local)
}

/// The day as it is read at `now`, and the time.
fn day_and_time(saved: u64, now: u64) -> (String, String) {
    let at = local(saved);
    let day = |of: &DateTime| (of.date.year, of.date.month, of.date.day);
    let words = if day(&at) == day(&local(now)) {
        "Today".to_owned()
    } else if day(&at) == day(&local(now.saturating_sub(86_400))) {
        "Yesterday".to_owned()
    } else {
        format!("{:04}-{:02}-{:02}", at.date.year, at.date.month, at.date.day)
    };
    (words, format!("{:02}:{:02}", at.hour, at.minute))
}

/// Reads a version and takes out the letters that differ now, in the master with the id `master` or the first one: those
/// drawn otherwise, those the font lacked then and those it lacks now.
fn read(file: &Path, now: &Font, master: Option<&str>) -> Result<Seen, String> {
    let unread = |e: &dyn std::fmt::Display| format!("This version can’t be read: {e}");
    let bytes = std::fs::read(file).map_err(|e| unread(&e))?;
    let (then, _) = glyphcraft_format::load_reporting(&bytes).map_err(|e| unread(&e))?;
    let own = now.masters.iter().find(|own| Some(own.id.as_str()) == master).or_else(|| now.masters.first());
    let Some(own) = own else { return Err("The font has no master.".to_owned()) };
    let Some(past) = then.masters.iter().find(|past| past.name == own.name).or_else(|| then.masters.first()) else {
        return Err("This version has no master.".to_owned());
    };
    let (mut letters, mut differ) = (Vec::new(), 0usize);
    let mut keep = |letter: ThenNow| {
        differ = differ.saturating_add(1);
        if letters.len() < MOST {
            letters.push(letter);
        }
    };
    let drawing = |font: &Font, glyph: &str, master: &str| {
        let glyph = font.glyph(glyph)?;
        let width = glyph.layer(master)?.width;
        Some((Arc::new(font.outline_of(glyph, master).ok()?), width))
    };
    for glyph in then.glyphs.iter() {
        let was = drawing(&then, &glyph.name, &past.id);
        let is = drawing(now, &glyph.name, &own.id);
        if was.as_ref().map(|(path, width)| (path.as_ref(), *width)) != is.as_ref().map(|(path, width)| (path.as_ref(), *width)) {
            keep(ThenNow { name: glyph.name.to_string(), then: was, now: is });
        }
    }
    for glyph in now.glyphs.iter().filter(|glyph| then.glyph(&glyph.name).is_none()) {
        keep(ThenNow { name: glyph.name.to_string(), then: None, now: drawing(now, &glyph.name, &own.id) });
    }
    let size = ThenNow::size_of(&letters, f64::from(then.units_per_em.max(1)));
    Ok(Seen { letters, size, differ })
}

impl Versions {
    /// Asks for the versions once, counts what differs in each, then reads the one in hand.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if !std::mem::replace(&mut self.asked, true) {
            let kept = Rc::clone(&self.kept);
            // A dialog has a window of its own, which is drawn anew only when it is asked for.
            let (ctx, asking) = (ui.ctx().clone(), ui.ctx().viewport_id());
            cx.work(move |session, _, _| {
                let list = session.kept_versions().into_iter();
                *kept.borrow_mut() = Some(list.map(|(version, file)| Kept { id: version.id, file, saved: version.saved }).collect());
                ctx.request_repaint_of(asking);
                None
            });
            ui.ctx().request_repaint();
        }
        let Some(doc) = cx.doc() else { return };
        let master = cx.master().map(str::to_owned);
        if self.list.is_none()
            && let Some(kept) = self.kept.borrow().as_ref()
        {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
            let entries = kept.iter().enumerate().map(|(at, version)| {
                let (group, name) = day_and_time(version.saved, now);
                Entry { id: at.to_string(), name, group, ..Entry::default() }
            });
            self.list = Some(PickList::new(entries.collect()).one().narrow().taking_keys());
            let files: Vec<PathBuf> = kept.iter().take(COUNTED).map(|version| version.file.clone()).collect();
            let (font, master) = (Arc::clone(&doc.font), master.clone());
            let (give, take) = channel();
            let (ctx, asking) = (ui.ctx().clone(), ui.ctx().viewport_id());
            let started = std::thread::Builder::new().name("versions".to_owned()).spawn(move || {
                for (at, file) in files.iter().enumerate() {
                    // The dialog is gone when nobody takes it.
                    if let Ok(seen) = read(file, &font, master.as_deref())
                        && give.send((at, seen.differ)).is_err()
                    {
                        return;
                    }
                    ctx.request_repaint_of(asking);
                }
            });
            self.counts = started.ok().map(|_| take);
        }
        let Some(list) = &mut self.list else { return };
        for (at, count) in self.counts.iter().flat_map(|counts| counts.try_iter()) {
            let words = match count {
                0 => "Same as now".to_owned(),
                1 => "1 letter differs".to_owned(),
                count => format!("{count} letters differ"),
            };
            list.set_count(&at.to_string(), Count::Words(words));
        }
        if let Some(reading) = &self.reading {
            match reading.try_recv() {
                Ok(seen) => (self.seen, self.reading) = (Some(seen), None),
                Err(TryRecvError::Disconnected) => (self.seen, self.reading) = (Some(Err("This version can’t be read.".to_owned())), None),
                Err(TryRecvError::Empty) => return,
            }
        }
        let chosen = list.now().and_then(|entry| entry.id.parse::<usize>().ok());
        if self.of == chosen {
            return;
        }
        let kept = self.kept.borrow();
        let Some(version) = chosen.and_then(|chosen| kept.as_ref()?.get(chosen)) else { return };
        let (file, font) = (version.file.clone(), Arc::clone(&doc.font));
        let (give, take) = channel();
        let (ctx, asking) = (ui.ctx().clone(), ui.ctx().viewport_id());
        let started = std::thread::Builder::new().name("version".to_owned()).spawn(move || {
            let _ = give.send(read(&file, &font, master.as_deref()));
            ctx.request_repaint_of(asking);
        });
        (self.of, self.seen, self.reading) = (chosen, None, started.ok().map(|_| take));
        if self.reading.is_none() {
            self.seen = Some(Err("This version can’t be read now.".to_owned()));
        }
    }

    fn chosen(&self) -> Option<usize> {
        self.list.as_ref()?.now()?.id.parse().ok()
    }
}

impl Part for Versions {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.look(ui, cx);
        if self.kept.borrow().as_ref().is_some_and(Vec::is_empty) {
            return headline_quiet(ui, "No earlier versions");
        }
        let Some(list) = &mut self.list else { return };
        let before = list.now().map(|entry| entry.id.clone());
        let (seen, of) = (&self.seen, self.of);
        let mut beside = |ui: &mut Ui, entry: &Entry| match seen.as_ref().filter(|_| of == entry.id.parse().ok()) {
            Some(Ok(seen)) if seen.letters.is_empty() => headline_quiet(ui, "Same as now"),
            Some(Ok(seen)) => then_now(ui, &seen.letters, seen.size),
            Some(Err(problem)) => glyphcraft_kit::message::under(ui, 0.0, problem, Look::of(ui).bad),
            None => headline_quiet(ui, "Reading…"),
        };
        list.show(ui, Fill::default().beside(&mut beside));
        if list.now().map(|entry| entry.id.clone()) != before {
            ui.ctx().request_repaint();
        }
    }

    fn room(&self) -> Room {
        Room::Size([600.0, 470.0])
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button == "Cancel" || self.chosen().is_some()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let chosen = self.chosen().filter(|_| button != "Cancel");
        let kept = self.kept.borrow();
        if let Some(version) = chosen.and_then(|chosen| kept.as_ref()?.get(chosen)) {
            let (id, saved) = (version.id.clone(), version.saved);
            let at = local(saved);
            let saved = format!("{:04}-{:02}-{:02} {:02}:{:02}", at.date.year, at.date.month, at.date.day, at.hour, at.minute);
            cx.work_then(
                move |session, _, _| session.execute("file.revertTo", &json!({ "version": id })).map_err(|e| plain(&e)),
                move |cx, went| match went {
                    Ok(reply) if reply.get("changed").and_then(Value::as_bool) == Some(false) => {
                        cx.say("This version is the same as now.".to_owned());
                    }
                    Ok(_) => {
                        let words = format!("This is the version of {saved}. The file changes when you save.");
                        cx.say_with(words, "Undo", |cx| cx.row("edit.undo"));
                    }
                    Err(why) => cx.say(why),
                },
            );
        }
        true
    }
}
