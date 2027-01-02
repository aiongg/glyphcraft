//! 23.2.11 Paste Special: what to take from the copied glyphs, and onto which glyphs.
//!
//! The dialog asks for the text of the clipboard when it opens, and takes another one with ⌘V. The list is what the command itself
//! answers on a copy of the font.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::{Align, Event, Layout, ViewportId};
use glyphcraft_kit::clip;
use glyphcraft_kit::controls::{ask_paste, check, fresh};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::letters::Letters;
use glyphcraft_kit::part::Room;
use glyphcraft_kit::tongue::{self, Tongue};
use glyphcraft_kit::{Cx, Front, Label, Part, Ui, Value, gap, json, own, plain, t, told, told_as, way};
use glyphcraft_widgets::acting::{sentence, targets};
use glyphcraft_widgets::blocks::{Drawn, GlyphStrip, Sign, Tabs, warning};
use glyphcraft_widgets::choose::{radios_gray, radios_signed, symbol};
use glyphcraft_widgets::{copied_glyphs, form};

use super::{names, sign};

const COMMAND: &str = "edit.pasteSpecial";
/// A copied color drawing is pasted by its own command.
const DRAWING: &str = "edit.pasteColorDrawing";
/// The clipboard has answered after so many frames, or it is empty.
const FRAMES: u32 = 10;
/// Where dialogs are no windows of their own, they stay in the font's window after so many frames.
const MEASURED: u32 = 3;

/// The engine's words for what can be taken. The first is all of them, and stands alone.
const PARTS: [&str; 9] = ["all", "activeLayer", "background", "lsb", "rsb", "width", "metricsKeys", "properties", "kerningGroups"];
/// Those that are ticked one by one, in two columns: the place in [`PARTS`], the words and the picture.
const TICKS: [[(usize, &str, &str); 4]; 2] = [
    [(1, "This master", ""), (2, "Background", ""), (7, "Properties", ""), (8, "Groups", "")],
    [(3, "Left", "side-left"), (4, "Right", "side-right"), (5, "Width", "arrows-across"), (6, "Links", "")],
];
/// The most warnings that are shown.
const WARNINGS: usize = 3;

/// What is chosen.
#[derive(Clone, Copy, PartialEq)]
struct Wish {
    /// Onto the selected glyphs, not those of the same name.
    selected: bool,
    /// Which of [`PARTS`].
    parts: [bool; PARTS.len()],
    components: bool,
    /// Of a color drawing: Colors Only.
    colors: bool,
}

/// What a preview is of: the font, its state, what is chosen, the selected glyphs, and the language of the notes.
type Key = (u64, u64, Wish, Vec<String>, Option<u64>);

#[derive(Default)]
struct Preview {
    /// The copy of the font with the glyphs pasted, for their pictures.
    copy: Option<Session>,
    letters: Letters,
    /// Those that are left out first, then the changed and the new ones.
    signs: Vec<Sign>,
    changed: usize,
    new: usize,
    /// What else the engine says, such as which masters have no partner.
    warnings: Vec<String>,
    problem: Option<String>,
}

pub struct Paste {
    wish: Wish,
    /// The clipboard holds a color drawing, not glyphs.
    drawing: bool,
    /// Why that drawing has no Colors Only; unset until it is asked.
    several: Rc<RefCell<Option<String>>>,
    /// The copied glyphs, as the clipboard has them.
    copied: Option<Rc<str>>,
    /// The clipboard was asked, and the frames since the dialog opened.
    asked: bool,
    waited: u32,
    of: Option<Key>,
    preview: Rc<RefCell<Preview>>,
}

impl Default for Paste {
    fn default() -> Paste {
        let mut parts = [false; PARTS.len()];
        parts[0] = true;
        let wish = Wish { selected: false, parts, components: false, colors: false };
        Paste { wish, drawing: false, several: Rc::default(), copied: None, asked: false, waited: 0, of: None, preview: Rc::default() }
    }
}

impl Preview {
    fn of(session: &Session, command: &str, params: &Value) -> Preview {
        let worked = session.detached().and_then(|copy| {
            let mut copy = Session::from(copy.session());
            let answer = copy.execute(command, params)?;
            Ok((copy, answer))
        });
        let (copy, answer) = match worked {
            Ok(worked) => worked,
            Err(e) => return Preview { problem: Some(plain(&e)), ..Preview::default() },
        };
        let Some(font) = copy.active().map(|doc| &doc.font) else { return Preview::default() };
        let (changed, mut new) = (names(&answer, "glyphs"), names(&answer, "added"));
        // Those the pasted ones are built with come along.
        new.extend(names(&answer, "baseGlyphs"));
        // A new one is gray: the font doesn't have it yet.
        let mut signs: Vec<Sign> = changed.iter().map(|name| sign(font, name, String::new())).collect();
        signs.extend(new.iter().map(|name| Sign { there: false, ..sign(font, name, t("New").to_owned()) }));
        let places: HashMap<String, usize> = signs.iter().enumerate().map(|(at, sign)| (sign.name.clone(), at)).collect();
        for skipped in answer.get("skipped").and_then(Value::as_array).into_iter().flatten() {
            let said = |key: &str| skipped.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
            let (name, note) = (said("glyph"), told(&said("reason")));
            // One that is pasted can lack a part of it.
            if let Some(one) = places.get(&name).and_then(|at| signs.get_mut(*at)) {
                (one.note, one.bad) = (note, true);
            } else {
                signs.push(Sign { bad: true, there: false, ..sign(font, &name, note) });
            }
        }
        signs.sort_by_key(|sign| !sign.bad);
        let mut warnings: Vec<String> = copied_glyphs::scaled(&answer).into_iter().collect();
        warnings.extend(names(&answer, "warnings").iter().take(WARNINGS).map(|said| sentence(said)));
        Preview { signs, warnings, changed: changed.len(), new: new.len(), copy: Some(copy), ..Preview::default() }
    }
}

impl Paste {
    /// Takes the text of the clipboard.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if !fresh(ui) {
            return;
        }
        // The first frame of a dialog is drawn in the font's window, to measure it. The text would go there.
        if !self.asked && (ui.ctx().viewport_id() != ViewportId::ROOT || self.waited >= MEASURED) {
            self.asked = true;
            ask_paste(ui.ctx());
        }
        if self.waited <= FRAMES {
            self.waited = self.waited.saturating_add(1);
            ui.ctx().request_repaint();
        }
        let text = ui.input(|input| {
            input.events.iter().rev().find_map(|event| if let Event::Paste(text) = event { Some(clip::own(text).to_owned()) } else { None })
        });
        let Some(text) = text.filter(|text| self.copied.as_deref() != Some(text)) else { return };
        let names = copied_glyphs::names(&text);
        let targets = targets(cx);
        // Copied glyphs that are not among the selected ones are meant for these.
        self.wish.selected = self.wish.components || (!targets.is_empty() && !targets.iter().any(|target| names.contains(target)));
        self.drawing = names.is_empty() && text.contains("\"colorDrawing\"");
        self.copied = (!names.is_empty() || self.drawing).then(|| text.as_str().into());
        self.of = None;
        *self.several.borrow_mut() = None;
        if self.drawing
            && let Some(first) = targets.first()
        {
            let params = json!({"json": text, "glyphs": [first], "colorsOnly": true});
            let several = Rc::clone(&self.several);
            cx.work(move |session, _, _| {
                let tried = session.detached().and_then(|copy| Session::from(copy.session()).execute(DRAWING, &params));
                *several.borrow_mut() = tried.err().map(|e| plain(&e));
                None
            });
        }
    }

    /// What the command gets, or why there is nothing to do.
    fn params(&self, cx: &Cx<'_>, targets: &[String]) -> Result<Value, &'static str> {
        let Some(copied) = &self.copied else { return Err("") };
        let Wish { selected, parts, components, colors } = self.wish;
        if self.drawing {
            if targets.is_empty() {
                return Err("No glyph selected");
            }
            return Ok(json!({"json": &**copied, "glyphs": targets, "colorsOnly": colors}));
        }
        if selected && targets.is_empty() {
            return Err("No glyph selected");
        }
        let mode = match (components, selected) {
            (true, _) => "asComponents",
            (false, true) => "selected",
            (false, false) => "sameName",
        };
        let mut params = json!({ "json": &**copied, "mode": mode });
        let Some(map) = params.as_object_mut() else { return Err("") };
        if let Some(master) = cx.master() {
            map.insert("master".to_owned(), json!(master));
        }
        if selected {
            map.insert("targets".to_owned(), json!(targets));
        }
        if components {
            map.insert("allMasters".to_owned(), json!(true));
        } else {
            let parts: Vec<&str> = PARTS.iter().zip(parts).filter(|(_, on)| *on).map(|(part, _)| *part).collect();
            if parts.is_empty() {
                return Err("");
            }
            map.insert("parts".to_owned(), json!(parts));
        }
        Ok(params)
    }

    /// Has the preview worked out again when the font, the selection or what is chosen is another.
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let targets = targets(cx);
        let key = (doc.id, doc.revision, self.wish, targets, tongue::with(Tongue::generation));
        if self.of.as_ref() == Some(&key) {
            return;
        }
        let params = self.params(cx, &key.3);
        let command = self.command();
        self.of = Some(key);
        let preview = Rc::clone(&self.preview);
        match params {
            Ok(params) => cx.work(move |session, _, _| {
                *preview.borrow_mut() = Preview::of(session, command, &params);
                None
            }),
            Err(why) => *preview.borrow_mut() = Preview { problem: Some(why.to_owned()), ..Preview::default() },
        }
        ui.ctx().request_repaint();
    }

    fn command(&self) -> &'static str {
        if self.drawing { DRAWING } else { COMMAND }
    }

    /// *Drawing* or *Colors Only*.
    fn of_drawing(&mut self, ui: &mut Ui) {
        let several = self.several.borrow().clone();
        let gray = several.as_deref().map(|why| (1, why));
        if let Some(at) = radios_gray(ui, "Paste", usize::from(self.wish.colors), &["Drawing", "Colors Only"], gray) {
            self.wish.colors = at == 1;
        }
    }

    /// *Everything*, *Components* or *Parts*.
    fn what(&mut self, ui: &mut Ui) {
        let [everything, ..] = self.wish.parts;
        let now = if self.wish.components { 1 } else { usize::from(!everything) * 2 };
        let Some(at) = radios_signed(ui, "Paste", now, &["Everything", "Components", "Parts"], &["", "from-parts", ""]) else { return };
        // A glyph can't be a component of itself.
        self.wish.components = at == 1;
        self.wish.selected |= at == 1;
        if let Some(all) = self.wish.parts.first_mut() {
            *all = match at {
                0 => true,
                2 => false,
                _ => *all,
            };
        }
        if at == 0 {
            for part in self.wish.parts.iter_mut().skip(1) {
                *part = false;
            }
        }
    }

    /// The parts, under the choice of them.
    fn ticks(&mut self, ui: &mut Ui) {
        let takes = !self.wish.components && self.wish.parts.first() == Some(&false);
        ui.add_enabled_ui(takes, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(gap::xl());
                ui.spacing_mut().item_spacing.x = gap::xl();
                for column in &TICKS {
                    ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(gap::xs(), 0.0);
                        for (at, label, icon) in column {
                            let on = self.wish.parts.get(*at).is_some_and(|on| *on);
                            ui.horizontal(|ui| {
                                if let Some(now) = check(ui, *label, on)
                                    && let Some(part) = self.wish.parts.get_mut(*at)
                                {
                                    *part = now;
                                }
                                symbol(ui, icon);
                            });
                        }
                    });
                }
            });
        });
    }
}

impl Part for Paste {
    fn room(&self) -> Room {
        Room::Size([440.0, 520.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.read(ui, cx);
        if self.drawing {
            form::tall_row(ui, "Paste", 2.0 * glyphcraft_kit::size::control(), |ui| self.of_drawing(ui));
        } else {
            form::row(ui, "To", |ui| {
                let now = usize::from(self.wish.selected);
                if let Some(at) = Tabs::new("To", &["Same names", "Selection"], now).fitted().show(ui) {
                    self.wish.selected = at == 1;
                    // A glyph can't be a component of itself.
                    self.wish.components &= self.wish.selected;
                }
            });
            ui.add_space(gap::s());
            form::tall_row(ui, "Paste", 3.0 * glyphcraft_kit::size::control(), |ui| self.what(ui));
            form::tall_row(ui, "", 4.0 * glyphcraft_kit::size::control(), |ui| self.ticks(ui));
        }
        ui.add_space(gap::l());
        if self.copied.is_none() {
            // Nothing is said while the clipboard may still answer.
            let said = if self.waited > FRAMES { Label::from("No glyphs copied") } else { own("") };
            GlyphStrip::new(&[]).empty(said).show_large(ui, None);
            return;
        }
        self.look(ui, cx);
        let preview = self.preview.borrow();
        if let Some(problem) = &preview.problem {
            GlyphStrip::new(&[]).empty(told_as(problem)).show_large(ui, None);
            return;
        }
        let drawn = preview.copy.as_ref().and_then(|copy| copy.active()).zip(cx.master());
        let drawn = drawn.map(|(doc, master)| Drawn { letters: &preview.letters, doc, master });
        GlyphStrip::new(&preview.signs).show_large(ui, drawn);
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        let preview = self.preview.borrow();
        if !preview.warnings.is_empty() {
            warning(ui, told_as(&preview.warnings.join("\n")));
        }
    }

    /// The button says how many glyphs, when that is more than one.
    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let preview = self.preview.borrow();
        let count = preview.changed + preview.new;
        (button == "Paste" && self.copied.is_some() && count > 1).then(|| glyphcraft_kit::fill!("Paste {count}", count))
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        let preview = self.preview.borrow();
        button != "Paste" || (self.copied.is_some() && preview.changed + preview.new > 0)
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Paste" {
            return true;
        }
        let Ok(params) = self.params(cx, &targets(cx)) else { return false };
        let command = self.command();
        cx.work(move |session, desk, stand| {
            let answer = match session.execute(command, &params) {
                Ok(answer) => answer,
                Err(e) => return Some(plain(&e)),
            };
            match stand.front {
                // What was pasted is selected.
                // The glyphs that got a color drawing stay selected.
                Front::Glyphs if command == DRAWING => {}
                Front::Glyphs => stand.picked = names(&answer, "glyphs").into_iter().chain(names(&answer, "added")).collect(),
                Front::Tab(id) => {
                    if let Some(tab) = desk.tab_mut(id) {
                        tab.selection = Default::default();
                    }
                }
            }
            None
        });
        true
    }
}
