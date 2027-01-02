//! 23.3.3 Auto Space: a first proposal for the sides of all letters, taken from those of n, o, v, H, O and V.

use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, fill, gap, json, own, size, t, told_as};
use glyphcraft_widgets::blocks::{Drawn, MetricRows, Tabs, grouped, ringed, warning};
use glyphcraft_widgets::fields::{Cursor, Num};
use glyphcraft_widgets::{acting, form};

use super::preview::{Preview, Said, Wish, sentence};
use super::{masters, masters_row};

/// The letters whose spacing the others take: for capitals and figures the last three.
const FOLLOWED: [&str; 6] = ["n", "o", "v", "H", "O", "V"];
const SHOWN: [&str; 7] = ["n", "o", "v", "", "H", "O", "V"];

/// The most the percentage of the em can be.
const MOST: f64 = 100.0;

const COLUMNS: [(&str, &str); 3] = [("side-left", "Left"), ("side-right", "Right"), ("arrows-across", "Width")];
/// How many rows are kept free while the whole font is looked through.
const ROWS: usize = 5;
/// How many names stand under the pointer.
const NAMED: usize = 100;

pub struct AutoSpace {
    every_master: bool,
    /// The same percentage of the em on both sides, in place of the letters to follow.
    same: bool,
    percent: f64,
    cursor: Cursor,
    preview: Preview,
}

impl Default for AutoSpace {
    fn default() -> AutoSpace {
        AutoSpace { every_master: false, same: false, percent: 5.0, cursor: Cursor::default(), preview: Preview::default() }
    }
}

fn is_drawn(cx: &Cx<'_>, doc: &DocState, letter: &str, master: &str) -> bool {
    cx.letters.outline(doc, letter, master).is_some_and(|path| !path.elements().is_empty())
}

impl AutoSpace {
    fn wish(&self, cx: &Cx<'_>) -> Result<Wish, String> {
        let masters = masters(cx, self.every_master);
        let mut params =
            json!({ "masters": masters, "method": if self.same { "custom" } else { "optical" }, "keepComposites": true, "keepBuilt": true });
        if self.same {
            if !(-MOST..=MOST).contains(&self.percent) {
                return Err(format!("At most {MOST} %"));
            }
            if let Some(params) = params.as_object_mut() {
                params.insert("percentOfUpm".into(), json!(self.percent));
            }
        } else if let Some(doc) = cx.doc() {
            let without = masters.iter().find(|master| !FOLLOWED.iter().any(|letter| is_drawn(cx, doc, letter, master)));
            if let Some(master) = without.and_then(|id| doc.font.masters.iter().find(|master| master.id == *id)) {
                let place = if doc.font.masters.len() > 1 { format!(" in {}", master.name) } else { String::new() };
                return Err(format!("Draw and space n, o and v first{place}"));
            }
        }
        let chosen = acting::targets(cx);
        if let Some(params) = params.as_object_mut().filter(|_| !chosen.is_empty()) {
            params.insert("glyphs".into(), json!(chosen));
        }
        Ok(Wish { name: "Auto Space", steps: vec![("spacing.autoSpace", params)], masters, columns: false })
    }
}

impl Part for AutoSpace {
    fn room(&self) -> Room {
        Room::Size([560.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let drawn = Drawn::of(cx);
        let problem = self.wish(cx).err();
        let top = ui.cursor().top();
        form::row(ui, "From", |ui| {
            let now = usize::from(self.same);
            if let Some(at) = Tabs::new("From", &[own("n o v H O V"), own("%")], now).letters(drawn, &[&SHOWN, &[]]).show(ui) {
                self.same = at == 1;
                self.cursor = Cursor::default();
            }
            if self.same {
                let field = Num::new("Percentage", self.percent).unit("%").cursor(Some(self.cursor.clone()));
                if let Some(percent) = ringed(ui, problem.is_some(), |ui| field.live(ui, size::FIELD)) {
                    self.percent = percent;
                }
            }
            if let Some(problem) = &problem {
                warning(ui, told_as(problem));
            }
        });
        let seen = self.wish(cx).ok().and_then(|wish| self.preview.work(ui, cx, &wish));
        let chosen = acting::targets(cx);
        let taken = seen.as_deref().and_then(|seen| seen.as_ref().ok()).map(|changes| changes.taken.as_slice());
        form::row(ui, "Letters", |ui| {
            let names = if chosen.is_empty() { taken.unwrap_or_default() } else { chosen.as_slice() };
            let shown = match (chosen.as_slice(), names.len()) {
                ([one], _) => one.clone(),
                ([], 0) => t("All").to_owned(),
                ([], count) => fill!("All {count}", count = grouped(count as u64)).shown().to_owned(),
                (_, count) => grouped(count as u64),
            };
            let label = ui.label(shown);
            if names.len() > 1 {
                let more = if names.len() > NAMED { " …" } else { "" };
                label.on_hover_text(format!("{}{more}", names.iter().take(NAMED).cloned().collect::<Vec<_>>().join(" ")));
            }
        });
        let (rows, said) = match seen.as_deref() {
            Some(Ok(changes)) => (changes.rows.as_slice(), changes.said.clone()),
            Some(Err(problem)) => (&[][..], vec![Said::Message(sentence(problem))]),
            None => (&[][..], Vec::new()),
        };
        masters_row(ui, cx, top, &mut self.every_master, &said);
        ui.add_space(gap::s());
        let empty = if seen.is_some() { "Nothing changes" } else { "" };
        let waiting = if seen.is_some() { 1 } else { Some(chosen.len()).filter(|count| *count > 0).unwrap_or(ROWS) };
        MetricRows::new(rows, &COLUMNS).empty(empty).waiting(waiting).show(ui, drawn);
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        let wish = self.wish(cx).ok().filter(|_| button == "Space")?;
        let changes = self.preview.now(cx, &wish).filter(|changes| changes.letters > 0)?;
        Some(fill!("Space {letters}", letters = grouped(changes.letters as u64)))
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Space" || self.wish(cx).is_ok_and(|wish| self.preview.ready(cx, &wish))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Space" || self.wish(cx).is_ok_and(|wish| self.preview.make(cx, wish))
    }
}
