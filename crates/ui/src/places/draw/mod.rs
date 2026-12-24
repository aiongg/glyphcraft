//! Draw: the outline of a letter, inside a word. The drawing is today's canvas with its tools, snapping and overlays, in
//! the look of the window (`docs/ui-places.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`bar`] | the options row: the tools, changing every weight together, the word, the size |
//! | [`word`] | the word the letter stands in |
//! | [`sight`] | where the letter stands on the paper, and a click on its neighbour |
//! | [`look`] | the canvas in the colours of the window |
//!
//! The canvas, the tools and the panels read the app's one [`crate::app::ViewState`], so only one Draw can be live: a
//! second one shows the same letter.

mod bar;
mod look;
mod sight;
mod word;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Align2, Id, Key, Layout, Modifiers, Response, Ui, vec2};
use glyphcraft_tools::Selection;
use serde_json::{Value, json};

use self::word::{Around, Word};
use super::kit::{self, Hint};
use super::shared::letters::Letters;
use super::shared::store::View;
use super::shared::weights::Weight;
use super::tokens::{Look, font, gap, size};
use super::{Place, PlaceCx, PlaceDef, Press, inset};
use crate::app::{GlyphCraftApp, Msg, ViewMsg};
use crate::canvas;
use crate::shell::masters;

craft::ui::words! {
    /// The words of Draw.
    pub struct DrawWords {
        /// The place's name in the bar.
        title: "glyphcraftDraw.title" = "Draw";
        calculated: "glyphcraftDraw.calculated" = "{weight} is calculated. You draw {drawn}.";
        nothing: "glyphcraftDraw.nothing" = "No weight of this row is drawn.";
        no_letter: "glyphcraftDraw.noLetter" = "This font has no letters yet.";
        transform: "glyphcraftDraw.transform" = "Transform";
        select: "glyphcraftDraw.select" = "Select";
        pen: "glyphcraftDraw.pen" = "Pen";
        pencil: "glyphcraftDraw.pencil" = "Draw by hand";
        shapes: "glyphcraftDraw.shapes" = "Rectangle, or oval with a second press";
        ruler: "glyphcraftDraw.ruler" = "Ruler";
        text: "glyphcraftDraw.text" = "Type text";
        hand: "glyphcraftDraw.hand" = "Move the view";
        every: "glyphcraftDraw.every" = "Change every weight together";
        around: "glyphcraftDraw.around" = "What stands around the letter";
        in_word: "glyphcraftDraw.inWord" = "In a word";
        alone: "glyphcraftDraw.alone" = "Alone";
        word: "glyphcraftDraw.word" = "Word";
        type_word: "glyphcraftDraw.typeWord" = "Type a word\u{2026}";
        no_letters: "glyphcraftDraw.noLetters" = "This font has none of these letters.";
        size: "glyphcraftDraw.size" = "Size of the letters";
        key_nudge: "glyphcraftDraw.keyNudge" = "nudge";
        key_next: "glyphcraftDraw.keyNext" = "next point";
        key_more_keys: "glyphcraftDraw.keyMoreKeys" = "Right-click";
        key_more: "glyphcraftDraw.keyMore" = "more";
        key_clean: "glyphcraftDraw.keyClean" = "only letters";
        key_space: "glyphcraftDraw.keySpace" = "space";
        key_kern: "glyphcraftDraw.keyKern" = "kern";
        key_type: "glyphcraftDraw.keyType" = "Type";
        key_type_does: "glyphcraftDraw.keyTypeDoes" = "the letters around this one";
        key_draw: "glyphcraftDraw.keyDraw" = "draw this letter";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "draw",
    title: |ui| Env::of(ui).words::<DrawWords>().title.as_str().to_string(),
    key: Some(Key::D),
    group: Some("letters"),
    shows: |facts| facts.letters,
    make: || Box::new(Draw::default()),
};

/// How many passes the canvas has to draw another word before the letter stays where it is.
const WAIT: u8 = 8;

/// What the canvas was last told to show: the font, the letter and the master.
type Told = (u64, Arc<str>, Option<String>);

#[derive(Default)]
pub struct Draw {
    letters: Letters,
    told: Option<Told>,
    word: Word,
    /// The field for a word is open; `true` until it has the keyboard.
    typing: Option<bool>,
    /// The letter goes to the middle of the paper once the canvas has drawn it: the passes left to wait for that.
    centre: u8,
    /// The font whose letters were fitted to the paper; later ones keep the size the person gave them.
    fitted: Option<u64>,
    /// Space is held: only the letters show.
    clean: bool,
    /// The Text tool is on: letters type.
    types: bool,
    /// What has the keyboard while the canvas does.
    canvas: Option<Id>,
}

impl Draw {
    /// A weight between two drawings has no outline of its own to edit: Draw goes to the drawing it takes most from and
    /// says so. `false` when the row has no drawing to go to.
    fn drawn_weight(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> bool {
        let row = Rc::clone(&cx.view.doc.weights);
        let Some(held) = row.get(cx.focus.weight) else { return false };
        if held.drawn.is_some() {
            return true;
        }
        let near = |a: &&(usize, &Weight), b: &&(usize, &Weight)| (a.1.along - held.along).abs().total_cmp(&(b.1.along - held.along).abs());
        let drawings: Vec<(usize, &Weight)> = row.iter().enumerate().filter(|(_, w)| w.drawn.is_some()).collect();
        let largest = drawings.iter().find(|(_, w)| w.drawn.as_deref() == held.nearest());
        let Some((i, to)) = largest.or_else(|| drawings.iter().min_by(near)) else { return false };
        let words = Env::of(ui).words::<DrawWords>();
        cx.say(words.calculated.as_str().replace("{weight}", &held.name).replace("{drawn}", &to.name));
        cx.hold_weight(*i);
        true
    }

    /// Brings the old window's glyph and master in line with the place's, or takes over the glyph the canvas went to.
    fn follow(&mut self, cx: &mut PlaceCx<'_>) {
        let row = Rc::clone(&cx.view.doc.weights);
        let drawn = |id: Option<&str>| row.iter().position(|w| w.drawn.is_some() && w.drawn.as_deref() == id);
        let master = cx.view.weight().and_then(|w| w.drawn.clone());
        let want = (cx.view.doc.id, Arc::clone(&cx.focus.glyph), master);
        let app = cx.old_window();
        let on = app.view.layers.master.clone();
        if self.told.as_ref() == Some(&want)
            && on != want.2
            && let Some(i) = drawn(on.as_deref())
        {
            // Another master came from a menu or a shortcut: the row follows.
            self.told = None;
            cx.hold_weight(i);
            return;
        }
        let app = cx.old_window();
        let shows = app.session.font().ok().and_then(|f| masters::shown_glyph(f, &app.view)).map(|g| g.name.clone());
        let moved = !app.view.tabs.font_view_shows() && self.told.as_ref() == Some(&want) && shows.as_deref().is_some_and(|s| *s != *want.1);
        if moved && let Some(name) = shows {
            // The person went to another letter on the canvas.
            cx.hold(&name);
            self.told = None;
            return;
        }
        let arrives = app.view.tabs.font_view_shows() || self.told.as_ref() != Some(&want);
        if arrives {
            super::frame::point(app, &want.1, want.2.as_deref());
            self.told = Some(want);
        }
        let held = Arc::clone(&cx.focus.glyph);
        let doc = Rc::clone(&cx.view.doc);
        let app = cx.old_window();
        if self.word.fresh || (arrives && !self.word.has(app, &held)) {
            self.word.show(app, &doc, &held);
            self.centre = WAIT;
        }
    }
}

impl Place for Draw {
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.bar(ui, cx);
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let held = Arc::clone(&cx.focus.glyph);
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, None) {
            cx.hold(&name);
        }
    }

    fn middle(&mut self, ui: &mut Ui, paper: &Response, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<DrawWords>();
        let drawn = self.drawn_weight(ui, cx);
        if !drawn || cx.view.doc.font.glyph(&cx.focus.glyph).is_none() {
            let why = if drawn { words.no_letter.as_str() } else { words.nothing.as_str() };
            kit::say(ui, ui.max_rect().center(), Align2::CENTER_CENTER, why, font(size::TEXT), look.quiet);
            return;
        }
        self.follow(cx);
        let room = ui.max_rect();
        let (doc, held, active) = (cx.view.doc.id, Arc::clone(&cx.focus.glyph), cx.active);
        let focused = ui.ctx().memory(|m| m.focused());
        let here = focused.is_none() || focused == self.canvas || focused == Some(paper.id);
        let app = cx.old_window();
        self.types = canvas::text::text_mode(&app.view);
        self.clean = here && active && !self.types && ui.input(|i| i.key_down(Key::Space));
        if self.centre > 0 {
            if sight::is_drawn(app, &held)
                && let Some(glyph) = &app.models.canvas.glyph
            {
                sight::centre(&mut app.view.canvas, room, glyph, self.fitted != Some(doc));
                self.fitted = Some(doc);
                self.centre = 0;
            } else {
                self.centre -= 1;
                ui.ctx().request_repaint();
            }
        }
        let GlyphCraftApp { view, models, sent, active_tool, tools, overlays, .. } = app;
        let tokens = look::tokens(&models.canvas_tokens, look);
        let hinting = canvas::hinting::HintPaint { model: &models.hint_canvas, view: &view.hinting, tokens: &models.hint_tokens };
        let mut display = canvas::text::display(view);
        display.metrics_names = display.metrics;
        if self.clean {
            display = canvas::Display { nodes: false, metrics: false, metrics_names: false, anchors: false, guides: false, info: false, ..display };
        }
        let mut props = canvas::CanvasProps {
            view: &mut view.canvas,
            model: &models.canvas,
            tokens: &tokens,
            display,
            edit_background: view.edit_background,
            tools: &tools.view,
            text: &models.text,
            compatibility: &models.compatibility,
            tool: active_tool.as_mut(),
            overlays: &overlays.data,
            note: &mut overlays.note,
            anchor: &mut overlays.anchor,
            hinting,
            in_place: true,
        };
        let id = kit::part(ui, room, "canvas", Layout::top_down(egui::Align::Min), |ui| canvas::show(ui, &mut props, sent));
        self.canvas = Some(id);
        if focused == Some(paper.id) {
            // The window gives the keyboard to the paper; in Draw the canvas on it reads the keys.
            let _ = focus::request(ui.ctx(), FocusTarget::Id(id));
        }
        if let Some(item) = sight::neighbour(ui, room, cx.old_window()) {
            cx.run("editView.setCursor", json!({ "index": item }));
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        use crate::panels::{info_box, transformations};
        let words = Env::of(ui).words::<DrawWords>();
        // The panels bring their own titles, so they stand in the pane without a second one.
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::M);
            ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            info_box::body(ui, info_box::Props { model: &models.palette.info_box, clock: None, sent });
        });
        cx.section(ui, "transform", words.transform.as_str(), None, false, |ui, cx| {
            ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            transformations::body(ui, transformations::Props { model: &models.palette.transform, sent });
        });
    }

    fn weight_note(&self, view: &View, cx: &PlaceCx<'_>) -> String {
        kit::number(view.get(&cx.focus.glyph).width.round())
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<DrawWords>();
        if self.types {
            return vec![Hint::new(words.key_type.as_str(), words.key_type_does.as_str()), Hint::new("Esc", words.key_draw.as_str())];
        }
        vec![
            Hint::new("\u{2190} \u{2192} \u{2191} \u{2193}", words.key_nudge.as_str()),
            Hint::new("Shift", "\u{d7}10"),
            Hint::new("Tab", words.key_next.as_str()),
            Hint::new(words.key_more_keys.as_str(), words.key_more.as_str()),
            Hint::new("Space", words.key_clean.as_str()),
            Hint::new("S", words.key_space.as_str()),
            Hint::new("K", words.key_kern.as_str()),
        ]
    }

    /// The canvas takes its keys first: arrows, Tab, Space, Enter, Escape and the deletes. The letters come here.
    fn key(&mut self, _: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods != Modifiers::NONE {
            return false;
        }
        match press.key {
            Key::Home => cx.run("editView.previousGlyph", json!({})),
            Key::End => cx.run("editView.nextGlyph", json!({})),
            Key::Slash => self.letters.focus_find = true,
            key => return !press.repeat && self.bar_key(key, cx),
        }
        true
    }

    fn clean(&self) -> bool {
        self.clean
    }

    fn save(&self) -> Value {
        json!({ "alone": self.word.around == Around::Nothing, "word": self.word.typed })
    }

    fn restore(&mut self, state: &Value) {
        if state.get("alone").and_then(Value::as_bool) == Some(true) {
            self.word.around = Around::Nothing;
        }
        if let Some(word) = state.get("word").and_then(Value::as_str) {
            self.word.typed = Some(word.chars().take(super::shared::doc::MAX_TEXT).collect());
        }
    }

    fn uses_old_models(&self) -> bool {
        true
    }
}

/// Escape on the canvas that no tool took: it closes the panel in front, puts the tool down, lets go of what is selected,
/// and then goes to all letters.
pub fn escape(app: &mut GlyphCraftApp) -> Result<(), String> {
    let mut second = false;
    if let Some(mut places) = app.places.take() {
        let press = Press { key: Key::Escape, mods: Modifiers::NONE, repeat: false };
        let closed = super::frame::panels::key(&mut places, app, press);
        second = places.on_second && places.second.is_some();
        app.places = Some(places);
        if closed {
            return Ok(());
        }
    }
    if !bar::selects(app.view.tool) {
        let tool = bar::select_tool(app.view.display.match_when_editing);
        return app.apply_msg(Msg::View(ViewMsg::SelectTool(tool)));
    }
    if !app.tools.selection.is_empty() {
        app.tools.selection = Selection::new();
        return Ok(());
    }
    app.apply_msg(Msg::Shell(CommandRef::with_params("places.go", json!({ "place": super::glyphs::DEF.id, "second": second }))))
}

#[cfg(test)]
mod tests;
