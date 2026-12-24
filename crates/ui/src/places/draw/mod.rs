//! Draw: today's Edit View canvas with its tools, in the new frame. It shows how much of the old window can be kept and
//! is not redesigned (`docs/ui-places.md`).
//!
//! The canvas, the tools and the panels read the app's one [`crate::app::ViewState`], so only one Draw can be live: a
//! second one shows the same letter.

mod look;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::{self, CommandRef};
use craft::ui::runtime::env::Env;
use egui::{Align2, Key, Layout, Rect, Response, Ui, pos2, vec2};

use super::kit::{self, Hint};
use super::shared::letters::Letters;
use super::shared::store::View;
use super::shared::weights::Weight;
use super::tokens::{Look, font, gap, size};
use super::{Place, PlaceCx, PlaceDef, Press, inset};
use crate::app::GlyphCraftApp;
use crate::app::catalog::TOOL_PREFIX;
use crate::canvas;
use crate::shell::{masters, rail};

craft::ui::words! {
    /// The words of Draw.
    pub struct DrawWords {
        /// The place's name in the bar.
        title: "glyphcraftDraw.title" = "Draw";
        calculated: "glyphcraftDraw.calculated" = "{weight} is calculated. You draw {drawn}.";
        nothing: "glyphcraftDraw.nothing" = "No weight of this row is drawn.";
        transform: "glyphcraftDraw.transform" = "Transform";
        key_tools: "glyphcraftDraw.keyTools" = "tools";
        key_tools_keys: "glyphcraftDraw.keyToolsKeys" = "V P R O T";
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

/// The width of the tool rail beside the canvas.
const RAIL: f32 = 44.0;

#[derive(Default)]
pub struct Draw {
    letters: Letters,
    /// The letter and master the old window was last told to show.
    told: Option<(Arc<str>, Option<String>)>,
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
        let want = (Arc::clone(&cx.focus.glyph), master);
        let app = cx.old_window();
        let on = app.view.layers.master.clone();
        if self.told.as_ref() == Some(&want)
            && on != want.1
            && let Some(i) = drawn(on.as_deref())
        {
            // Another master came from a menu or a shortcut: the row follows.
            self.told = None;
            cx.hold_weight(i);
            return;
        }
        let app = cx.old_window();
        let shows = app.session.font().ok().and_then(|f| masters::shown_glyph(f, &app.view)).map(|g| g.name.clone());
        let moved = !app.view.tabs.font_view_shows() && self.told.as_ref() == Some(&want) && shows.as_deref().is_some_and(|s| *s != *want.0);
        if moved && let Some(name) = shows {
            // The person went to another letter on the canvas.
            cx.hold(&name);
            self.told = None;
            return;
        }
        if app.view.tabs.font_view_shows() || self.told.as_ref() != Some(&want) {
            super::frame::point(app, &want.0, want.1.as_deref());
            self.told = Some(want);
        }
    }
}

impl Place for Draw {
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let tool = CommandRef::new(format!("{TOOL_PREFIX}{}", cx.old_window().view.tool));
        let tool = commands::resolve(ui.ctx(), tool).label.to_string();
        let galley = kit::lay(ui.painter(), &tool, font(size::TEXT), look.text);
        let rect = ui.allocate_space(galley.size()).1;
        ui.painter().galley(rect.min, galley, look.text);
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let held = Arc::clone(&cx.focus.glyph);
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, None) {
            cx.hold(&name);
        }
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        if !self.drawn_weight(ui, cx) {
            let words = Env::of(ui).words::<DrawWords>();
            kit::say(ui, ui.max_rect().center(), Align2::CENTER_CENTER, words.nothing.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        self.follow(cx);
        let whole = ui.max_rect();
        let side = Rect::from_min_max(whole.min, pos2(whole.left() + RAIL, whole.bottom()));
        let paper = Rect::from_min_max(pos2(side.right(), whole.top()), whole.max);
        ui.painter().rect_filled(side, 0.0, look.pane);
        ui.painter().vline(side.right() - 0.5, side.y_range(), look.rule());
        let app = cx.old_window();
        kit::part(ui, side.shrink2(vec2(gap::XS, gap::S)), "rail", Layout::top_down(egui::Align::Min), |ui| {
            let GlyphCraftApp { tool_slots, view, sent, .. } = app;
            rail::show(ui, rail::RailProps { slots: tool_slots, current: &view.tool, last_used: &view.tools_last_used, sent });
        });
        let GlyphCraftApp { view, models, sent, active_tool, tools, overlays, .. } = app;
        let tokens = look::tokens(&models.canvas_tokens, look);
        let hinting = canvas::hinting::HintPaint { model: &models.hint_canvas, view: &view.hinting, tokens: &models.hint_tokens };
        let display = canvas::text::display(view);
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
            bars: false,
        };
        kit::part(ui, paper, "canvas", Layout::top_down(egui::Align::Min), |ui| canvas::show(ui, &mut props, sent));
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
        vec![Hint::new(words.key_tools_keys.as_str(), words.key_tools.as_str())]
    }

    /// The canvas reads its keys itself; what reaches here unused is the window's.
    fn key(&mut self, _: &Ui, press: Press, _: &mut PlaceCx<'_>) -> bool {
        // S and K are tools of the old window here; Escape ends a tool's work.
        !matches!(
            press.key,
            Key::Backslash | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7 | Key::Num8 | Key::Num9
        ) && !press.mods.command
    }

    fn uses_old_models(&self) -> bool {
        true
    }
}
