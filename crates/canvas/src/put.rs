//! 4.2.1 Glyphs typed with the Text tool and dragged from the list of glyphs into the open background.

use egui::{DragAndDrop, Event, Id, Key, Stroke, Ui};
use glyphcraft_kit::engine::model::{Font, Shape};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Dragged, Front, Tool, Value, clip, json, plain};
use glyphcraft_widgets::name_field::{Behind, add_behind};

use crate::open::Open;
use crate::{Page, behind, typing};

/// How near the baseline, in points, a dragged glyph goes onto it.
const SNAP: f64 = 16.0;

/// What was typed into one background: Backspace takes it out again, the last first.
#[derive(Clone, Default)]
struct Typed {
    glyph: String,
    layer: String,
    letters: Vec<One>,
}

#[derive(Clone)]
struct One {
    /// How many shapes the background holds with it, and how many of them are its own.
    shapes: usize,
    own: usize,
    /// Where the cursor stands behind it.
    end: f64,
    name: String,
}

fn kept() -> Id {
    Id::unique("typed into a background")
}

impl Typed {
    /// What was typed and is still there, in a background of `count` shapes.
    fn of(ctx: &egui::Context, into: &Behind, count: usize) -> Typed {
        let mut typed = ctx.data(|data| data.get_temp::<Typed>(kept())).unwrap_or_default();
        if typed.glyph != into.glyph || typed.layer != into.layer {
            typed = Typed { glyph: into.glyph.clone(), layer: into.layer.clone(), letters: Vec::new() };
        }
        let there = typed.letters.iter().rposition(|one| one.shapes == count).map_or(0, |at| at.saturating_add(1));
        typed.letters.truncate(there);
        typed
    }

    fn keep(self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.insert_temp(kept(), self));
    }
}

fn shapes<'f>(font: &'f Font, into: &Behind) -> &'f [Shape] {
    let layer = font.glyph(&into.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == into.layer));
    let drawn = layer.and_then(|layer| if into.held { layer.info.background.as_ref().map(|behind| &behind.shapes) } else { Some(&layer.shapes) });
    drawn.map_or(&[], Vec::as_slice)
}

/// The keys of the Text tool while a background is open.
pub(crate) fn typed(ui: &Ui, page: &Page<'_>) {
    let events = ui.input(|input| input.events.clone());
    for event in events {
        match event {
            Event::Text(text) => write(ui, page, &text, false),
            Event::Paste(text) => {
                let glyphs = page.cx.font().and_then(|font| typing::glyphs_as_text(font, &text));
                let text = glyphs.map_or(text, |(slashed, _)| slashed);
                match clip::no_words(&text) {
                    Some(why) => page.cx.say(why),
                    None => write(ui, page, &text, true),
                }
            }
            Event::Key { key: Key::Backspace, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.ctrl => back(ui, page),
            _ => {}
        }
    }
}

fn write(ui: &Ui, page: &Page<'_>, text: &str, pasted: bool) {
    let (Some(font), Some(into)) = (page.cx.font(), Behind::open(page.cx)) else { return };
    let mut missing = String::new();
    let mut names = typing::names(font, text, pasted, &mut missing);
    // What the font lacks has no drawing to show.
    names.retain(|name| font.glyph(name).is_some());
    if !missing.is_empty() {
        page.cx.say(format!("Not in the font yet: {missing}"));
    }
    if names.is_empty() {
        return;
    }
    let ctx = ui.ctx().clone();
    page.cx.work(move |session, desk, stand| {
        let count = shapes(session.font().ok()?, &into).len();
        let mut typed = Typed::of(&ctx, &into, count);
        let (at, after) = typed.letters.last().map_or((0.0, None), |one| (one.end, Some(one.name.clone())));
        let reply = match add_behind(session, desk, stand, &into, &names, [at, 0.0], after.as_deref()) {
            Ok(reply) => reply,
            Err(e) => return Some(e),
        };
        let mut holds = count;
        for (name, placed) in names.into_iter().zip(reply.get("placed").and_then(Value::as_array).into_iter().flatten()) {
            let own = placed.get(0).and_then(Value::as_u64).and_then(|own| usize::try_from(own).ok()).unwrap_or_default();
            holds = holds.saturating_add(own);
            let end = placed.get(1).and_then(Value::as_f64).unwrap_or(at);
            typed.letters.push(One { shapes: holds, own, end, name });
        }
        typed.keep(&ctx);
        ctx.request_repaint();
        None
    });
}

fn back(ui: &Ui, page: &Page<'_>) {
    let Some(into) = Behind::open(page.cx) else { return };
    let ctx = ui.ctx().clone();
    page.cx.work(move |session, desk, stand| {
        let list = shapes(session.font().ok()?, &into);
        let count = list.len();
        let mut typed = Typed::of(&ctx, &into, count);
        // With nothing typed here before, the glyph that was put in last goes.
        let own = typed.letters.pop().map_or_else(|| usize::from(matches!(list.last(), Some(Shape::Component(_)))), |one| one.own);
        if own == 0 {
            return None;
        }
        let mut params = json!({ "glyph": into.glyph, "layer": into.layer, "shapes": (count.saturating_sub(own)..count).collect::<Vec<_>>() });
        into.side(&mut params);
        if let Err(e) = session.execute("edit.delete", &params) {
            return Some(plain(&e));
        }
        if let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            tab.selection.clear();
        }
        typed.keep(&ctx);
        ctx.request_repaint();
        None
    });
}

/// The text cursor in the frame of the letter.
pub(crate) fn cursor(ui: &Ui, page: &Page<'_>) {
    if page.cx.tool() != Tool::Text || page.cx.types_line() {
        return;
    }
    let (Some(font), Some(into), Some(open)) = (page.cx.font(), Behind::open(page.cx), Open::of(page)) else { return };
    let end = Typed::of(ui.ctx(), &into, shapes(font, &into).len()).letters.last().map_or(0.0, |one| one.end);
    let (heights, _) = behind::heights(&open);
    let top = heights.iter().copied().fold(0.0, f64::max);
    let bottom = heights.iter().copied().fold(0.0, f64::min);
    ui.painter().line_segment([open.at(end, top), open.at(end, bottom)], Stroke::new(2.0, page.look.hand));
}

/// Glyphs that are dragged over the page while a background is open: pale under the pointer, and put in where they are let go.
pub(crate) fn dragged(ui: &Ui, page: &Page<'_>) {
    let Some(dragged) = DragAndDrop::payload::<Dragged>(ui.ctx()) else { return };
    let Some(into) = Behind::open(page.cx) else { return };
    let Some(at) = ui.input(|input| input.pointer.latest_pos()).filter(|at| page.room.contains(*at)) else { return };
    let (Some(doc), Some(master), Some(open)) = (page.cx.doc(), page.cx.master(), Open::of(page)) else { return };
    let names: Vec<String> = dragged.0.iter().filter(|name| doc.font.glyph(name).is_some()).cloned().collect();
    let width = |name: &str| doc.font.glyph(name).and_then(|glyph| glyph.layer(master)).map_or(0.0, |layer| layer.width);
    let Some(first) = names.first() else { return };
    // The pointer holds the glyph near its middle: half across, and about half the height of a small letter above the baseline.
    let x = f64::from(at.x - open.origin.x) / open.scale - width(first) / 2.0;
    let mut y = f64::from(open.origin.y - at.y) / open.scale - f64::from(doc.font.units_per_em) / 4.0;
    if y.abs() * open.scale < SNAP {
        y = 0.0;
    }
    let (x, y) = (x.round(), y.round());
    if ui.input(|input| input.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        page.cx.work(move |session, desk, stand| add_behind(session, desk, stand, &into, &names, [x, y], None).err());
        return;
    }
    let mut x = x;
    for name in &names {
        if let Some(path) = page.cx.letters.outline(doc, name, master) {
            fill(ui.painter(), &path, open.at(x, y), open.scale as f32, page.look.ink.gamma_multiply(0.25));
        }
        x += width(name);
    }
    ui.ctx().request_repaint();
}
