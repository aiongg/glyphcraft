//! What a name in the code stands for, after a click on it with ⌥: the glyph, the glyphs of a class or a rule, or a number.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::popover::Popover;
use egui::{Align, Align2, FontId, Layout, Pos2, RichText, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::BaseSession;
use glyphcraft_kit::engine::features::edit::{HighlightKind, highlight};
use glyphcraft_kit::{Cx, Front, Look, Value, fill, gap, json, own, plain, size, t, told, way};

const CELL: [f32; 2] = [72.0, 76.0];
const COLUMNS: usize = 5;
const HEIGHT: f32 = 320.0;
/// The most glyphs that are drawn, and how deep classes in classes are followed.
const MOST: usize = 500;
const DEEPEST: usize = 16;

struct Meant {
    title: String,
    what: Result<What, String>,
}

enum What {
    Glyphs(Vec<String>),
    Number(String),
}

#[derive(Default)]
pub struct Peek {
    at: Option<Pos2>,
    meant: Rc<RefCell<Option<Meant>>>,
}

impl Peek {
    /// Asks what `text` stands for, and shows it at the pointer. Gives false for a word that stands for nothing.
    pub fn look(&mut self, ui: &Ui, cx: &Cx<'_>, kind: HighlightKind, text: &str, at: Pos2) -> bool {
        if !matches!(kind, HighlightKind::GlyphName | HighlightKind::ClassName | HighlightKind::Token) {
            return false;
        }
        self.at = Some(at);
        self.meant.take();
        let (meant, ctx, title, master) = (Rc::clone(&self.meant), ui.ctx().clone(), text.to_owned(), cx.master().map(str::to_owned));
        cx.work(move |session, _, _| {
            let what = match kind {
                HighlightKind::GlyphName if session.font().is_ok_and(|font| font.glyph(&title).is_some()) => Ok(What::Glyphs(vec![title.clone()])),
                HighlightKind::GlyphName => Err(format!("The font has no glyph {title}.")),
                HighlightKind::ClassName => class(session, &title, master.as_deref()).map(What::Glyphs),
                _ => token(session, &title, master.as_deref()),
            };
            *meant.borrow_mut() = Some(Meant { title, what });
            ctx.request_repaint();
            None
        });
        true
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(at) = self.at else { return };
        let meant = self.meant.borrow();
        let Some(meant) = &*meant else { return };
        let mut open = true;
        let mut opened = false;
        let _ = Popover::new(meant.title.clone(), Bind::bound(&mut open)).at_point(at).id_salt("peek").show(ui, |ui, _| match &meant.what {
            Ok(What::Glyphs(names)) => opened = glyphs(ui, cx, names),
            Ok(What::Number(value)) => {
                ui.label(RichText::new(format!("{} = {value}", meant.title)).size(size::WORDS));
            }
            Err(words) => {
                ui.label(RichText::new(told(words)).size(size::WORDS));
            }
        });
        if !open || opened {
            self.at = None;
        }
    }
}

/// Draws the glyphs with their names. A double click opens one; then it gives true.
fn glyphs(ui: &mut Ui, cx: &Cx<'_>, names: &[String]) -> bool {
    let (Some(doc), Some(master)) = (cx.doc(), cx.master()) else { return false };
    let look = Look::of(ui);
    let mut opened = false;
    let columns = names.len().clamp(1, COLUMNS);
    ui.set_width(columns as f32 * CELL[0] + gap::m());
    ui.with_layout(way::layout(Layout::top_down(Align::Min)), |ui| {
        if names.is_empty() {
            ui.label(RichText::new(t("No glyph")).size(size::WORDS).color(look.quiet));
        }
        ScrollArea::vertical().auto_shrink([false, true]).max_height(HEIGHT).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let shown = names.get(..MOST).unwrap_or(names);
            for row in shown.chunks(columns) {
                ui.horizontal(|ui| {
                    for name in row {
                        let (place, response) = ui.allocate_exact_size(vec2(CELL[0], size::row(CELL[1])), Sense::click());
                        if response.hovered() {
                            ui.painter().rect_filled(place, size::RADIUS, look.hover);
                        }
                        let (drawing, label) = place.split_top_bottom_at_y(place.bottom() - size::control());
                        cx.letters.paint_in(ui.painter(), doc, name, master, drawing, look.text);
                        words_in(
                            ui,
                            label.shrink2(vec2(gap::xs(), 0.0)),
                            own(name),
                            FontId::proportional(size::SMALL),
                            look.quiet,
                            Align2::CENTER_CENTER,
                        );
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                        if response.on_hover_text(name).double_clicked() {
                            let name = name.clone();
                            cx.desk(move |desk, stand| {
                                if let Some(tab) = desk.open(&[name]) {
                                    stand.front = Front::Tab(tab);
                                }
                            });
                            opened = true;
                        }
                    }
                });
            }
        });
        if names.len() > MOST {
            let more = fill!("And {n} more", n = names.len().saturating_sub(MOST));
            ui.label(RichText::new(more.shown()).size(size::SMALL).color(look.quiet));
        }
    });
    opened
}

fn token(session: &mut BaseSession, token: &str, master: Option<&str>) -> Result<What, String> {
    let mut params = json!({"token": token});
    if let (Some(master), Some(all)) = (master, params.as_object_mut()) {
        all.insert("master".to_owned(), json!(master));
    }
    let answer = session.query("font.features.evaluateToken", &params).map_err(|e| plain(&e))?;
    Ok(match answer.get("glyphs").and_then(Value::as_array) {
        Some(names) => What::Glyphs(names.iter().filter_map(|name| name.as_str().map(str::to_owned)).collect()),
        None => What::Number(answer.get("value").map(ToString::to_string).unwrap_or_default()),
    })
}

/// The glyphs of a class, in the font's order, with those of the classes and rules in it.
fn class(session: &mut BaseSession, name: &str, master: Option<&str>) -> Result<Vec<String>, String> {
    let font = Arc::clone(&session.doc().map_err(|e| plain(&e))?.font);
    let (mut names, mut seen) = (BTreeSet::new(), BTreeSet::new());
    let mut open = vec![(name.trim_start_matches('@').to_owned(), 0)];
    while let Some((name, depth)) = open.pop() {
        if depth > DEEPEST || !seen.insert(name.clone()) {
            continue;
        }
        let Some(entry) = font.features.classes.iter().find(|entry| entry.name == name) else {
            return Err(format!("@{name} is not in the list of classes."));
        };
        for part in highlight(&entry.code) {
            let Some(text) = entry.code.get(part.range) else { continue };
            match part.kind {
                HighlightKind::ClassName => open.push((text.trim_start_matches('@').to_owned(), depth + 1)),
                HighlightKind::Token => match token(session, text, master)? {
                    What::Glyphs(all) => names.extend(all),
                    What::Number(_) => {}
                },
                // Which of the bare words are names the list of glyphs says: a word such as `sub` can be both.
                _ if font.glyph(text).is_some() => {
                    names.insert(text.to_owned());
                }
                _ => {}
            }
        }
    }
    Ok(font.glyphs.iter().filter(|glyph| names.contains(&*glyph.name)).map(|glyph| glyph.name.to_string()).collect())
}
