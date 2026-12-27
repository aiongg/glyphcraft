//! 23.5.8 Browse Versions: the earlier states of the file that each save keeps, newest first, and how the letters looked in
//! the one that is chosen. A version is read on a thread of its own, as a large font takes a moment.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use craft::i18n::{DateTime, TimeZone};
use egui::{Align2, FontId, Rect, ScrollArea, Sense, pos2, vec2};
use glyphcraft_kit::controls::{list_row, words, words_in};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, gap, json, plain, size};

/// The column of the dates.
const DATES: f32 = 168.0;
/// A letter with its name below it.
const CELL: f32 = 64.0;
const PICTURE: f32 = 44.0;
const NAME: f32 = 16.0;
/// The most letters shown of a version, and the most bytes read of one.
const MOST: usize = 2_000;
/// The room of both columns.
const TALL: f32 = 340.0;

/// A letter that differs from the one in the open font.
struct Letter {
    name: String,
    path: BezPath,
    width: f64,
}

/// What a version holds beside the font as it is now.
struct Seen {
    letters: Vec<Letter>,
    em: f64,
    /// Glyphs the font has now and hadn't then.
    newer: usize,
    /// Letters that differ too and aren't shown.
    more: usize,
}

struct Kept {
    id: String,
    file: PathBuf,
    saved: String,
}

#[derive(Default)]
pub struct Versions {
    kept: Rc<RefCell<Option<Vec<Kept>>>>,
    asked: bool,
    chosen: usize,
    reading: Option<Receiver<Result<Seen, String>>>,
    seen: Option<Result<Seen, String>>,
    /// The version `reading` and `seen` are about.
    of: Option<usize>,
}

/// The local date and time, as `2026-12-27 14:05`.
fn date(seconds: u64) -> String {
    let at = DateTime::from_unix(i64::try_from(seconds).unwrap_or(i64::MAX), TimeZone::Local);
    format!("{:04}-{:02}-{:02}  {:02}:{:02}", at.date.year, at.date.month, at.date.day, at.hour, at.minute)
}

/// Reads a version and takes out the letters that look different now, in the master with the id `master` or the first one.
fn read(file: &Path, now: &Font, master: Option<&str>) -> Result<Seen, String> {
    let unread = |e: &dyn std::fmt::Display| format!("This version can’t be read: {e}");
    let bytes = std::fs::read(file).map_err(|e| unread(&e))?;
    let (then, _) = glyphcraft_format::load_reporting(&bytes).map_err(|e| unread(&e))?;
    let own = now.masters.iter().find(|own| Some(own.id.as_str()) == master).or_else(|| now.masters.first());
    let Some(own) = own else { return Err("The font has no master.".to_owned()) };
    let Some(past) = then.masters.iter().find(|past| past.name == own.name).or_else(|| then.masters.first()) else {
        return Err("This version has no master.".to_owned());
    };
    let newer = now.glyphs.iter().filter(|glyph| then.glyph(&glyph.name).is_none()).count();
    let mut seen = Seen { letters: Vec::new(), em: f64::from(then.units_per_em.max(1)), newer, more: 0 };
    for glyph in then.glyphs.iter() {
        let (Ok(path), Some(layer)) = (then.outline_of(glyph, &past.id), glyph.layer(&past.id)) else { continue };
        let alike = now.glyph(&glyph.name).is_some_and(|today| {
            today.layer(&own.id).is_some_and(|other| other.width == layer.width) && now.outline_of(today, &own.id).is_ok_and(|other| other == path)
        });
        if alike {
            continue;
        }
        if seen.letters.len() < MOST {
            seen.letters.push(Letter { name: glyph.name.to_string(), path, width: layer.width });
        } else {
            seen.more = seen.more.saturating_add(1);
        }
    }
    Ok(seen)
}

impl Seen {
    fn summary(&self) -> String {
        let count = self.letters.len().saturating_add(self.more);
        let many = |count: usize, one: &str, more: &str| if count == 1 { format!("1 {one}") } else { format!("{count} {more}") };
        let mut words = match count {
            0 => "All glyphs looked as they do now".to_owned(),
            _ => format!("{} looked different", many(count, "glyph", "glyphs")),
        };
        if self.newer > 0 {
            words.push_str(&format!("; {} since then", many(self.newer, "glyph was added", "glyphs were added")));
        }
        words
    }

    fn show(&self, ui: &mut Ui) {
        let look = Look::of(ui);
        let small = FontId::proportional(size::SMALL);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
        words(ui, line, &self.summary(), look.quiet);
        let columns = ((ui.available_width() / CELL).floor() as usize).max(1);
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = PICTURE + NAME + gap::S;
        let rows = self.letters.len().div_ceil(columns);
        ScrollArea::vertical().id_salt("letters").auto_shrink(false).show_rows(ui, height, rows, |ui, shown| {
            for row in shown {
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let wide = line.width() / columns as f32;
                for (column, letter) in self.letters.iter().skip(row.saturating_mul(columns)).take(columns).enumerate() {
                    let cell = Rect::from_min_size(pos2(line.left() + column as f32 * wide, line.top()), vec2(wide, height));
                    let (picture, name) = cell.split_top_bottom_at_y(cell.top() + PICTURE);
                    // The em with a little room above and below; a wide letter is made smaller.
                    let scale = (f64::from(PICTURE) / (self.em * 1.3)).min(f64::from(wide - gap::S) / letter.width.max(1.0)) as f32;
                    let left = picture.center().x - letter.width as f32 * scale / 2.0;
                    fill(ui.painter(), &letter.path, pos2(left, picture.top() + PICTURE * 0.76), scale, look.ink);
                    words_in(ui, name.with_max_y(name.top() + NAME), &letter.name, small.clone(), look.quiet, Align2::CENTER_CENTER);
                }
            }
        });
    }
}

impl Versions {
    /// Asks for the versions once, then reads the one that is chosen.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if !std::mem::replace(&mut self.asked, true) {
            let kept = Rc::clone(&self.kept);
            cx.work(move |session, _, _| {
                let list = session.kept_versions().into_iter();
                *kept.borrow_mut() = Some(list.map(|(version, file)| Kept { id: version.id, file, saved: date(version.saved) }).collect());
                None
            });
            ui.ctx().request_repaint();
        }
        if let Some(reading) = &self.reading {
            match reading.try_recv() {
                Ok(seen) => (self.seen, self.reading) = (Some(seen), None),
                Err(TryRecvError::Disconnected) => (self.seen, self.reading) = (Some(Err("This version can’t be read.".to_owned())), None),
                Err(TryRecvError::Empty) => return,
            }
        }
        if self.of == Some(self.chosen) {
            return;
        }
        let kept = self.kept.borrow();
        let (Some(version), Some(doc)) = (kept.as_ref().and_then(|kept| kept.get(self.chosen)), cx.doc()) else { return };
        let (file, font, master) = (version.file.clone(), Arc::clone(&doc.font), cx.master().map(str::to_owned));
        let (give, take) = channel();
        let ctx = ui.ctx().clone();
        let started = std::thread::Builder::new().name("version".to_owned()).spawn(move || {
            let _ = give.send(read(&file, &font, master.as_deref()));
            ctx.request_repaint();
        });
        (self.of, self.seen, self.reading) = (Some(self.chosen), None, started.ok().map(|_| take));
        if self.reading.is_none() {
            self.seen = Some(Err("This version can’t be read now.".to_owned()));
        }
    }
}

impl Part for Versions {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.look(ui, cx);
        let look = Look::of(ui);
        let kept = self.kept.borrow();
        let Some(kept) = kept.as_ref() else { return };
        if kept.is_empty() {
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
            words(ui, line, "No earlier versions yet. Each save keeps the state before it.", look.quiet);
            return;
        }
        let room = vec2(ui.available_width(), ui.available_height().max(120.0));
        let (all, _) = ui.allocate_exact_size(room, Sense::hover());
        let (dates, letters) = all.split_left_right_at_x(all.left() + DATES);
        ui.painter().vline(letters.left(), all.y_range(), look.rule());
        let mut left = ui.new_child(egui::UiBuilder::new().max_rect(dates.with_max_x(dates.right() - gap::S)).id_salt("dates"));
        ScrollArea::vertical().id_salt("versions").auto_shrink(false).show_rows(&mut left, size::CONTROL, kept.len(), |ui, shown| {
            for (at, version) in kept.iter().enumerate().skip(shown.start).take(shown.len()) {
                let (rect, response) = list_row(ui, at, at == self.chosen, size::CONTROL);
                words(ui, rect, &version.saved, look.text);
                if response.clicked() {
                    self.chosen = at;
                    ui.ctx().request_repaint();
                }
            }
        });
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(letters.with_min_x(letters.left() + gap::M)).id_salt(("seen", self.chosen)));
        match self.seen.as_ref().filter(|_| self.of == Some(self.chosen)) {
            Some(Ok(seen)) => seen.show(&mut right),
            Some(Err(problem)) => glyphcraft_kit::message::under(&mut right, 0.0, problem, look.bad),
            None => {
                let (line, _) = right.allocate_exact_size(vec2(right.available_width(), size::CONTROL), Sense::hover());
                words(&right, line, "Reading…", look.quiet);
            }
        }
    }

    fn room(&self) -> Room {
        Room::Size([620.0, TALL])
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button == "Cancel" || self.kept.borrow().as_ref().is_some_and(|kept| kept.get(self.chosen).is_some())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let kept = self.kept.borrow();
        let version = kept.as_ref().and_then(|kept| kept.get(self.chosen)).filter(|_| button != "Cancel");
        if let Some(version) = version {
            let (id, saved) = (version.id.clone(), version.saved.clone());
            cx.work_then(
                move |session, _, _| session.execute("file.revertTo", &json!({ "version": id })).map_err(|e| plain(&e)),
                move |cx, went| match went {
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
