//! The warning sign at a weight whose drawing of the held letter does not blend with the others.
//!
//! A press holds that drawing, shows on the canvas which point goes with which in every drawing, and opens a short menu:
//! the repair, where there is one that needs no question, and the place Weights, which has the rest.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Id, Rect, Ui, Vec2, pos2};
use glyphcraft_model::{Glyph, Master};
use serde_json::json;

use super::{FrameWords, Places};
use crate::app::GlyphCraftApp;
use crate::places::kit::{self, Icon, icon, press};
use crate::places::shared::stand::Stand;
use crate::places::tokens::{Look, gap, size};
use crate::places::weights::WeightsWords;
use crate::places::weights::again::{self, Again};
use crate::places::weights::faults::{self, Fault};
use crate::places::weights::pane::Telling;
use crate::places::{Place, PlaceCx, edit, weights};

/// A drawing that does not blend.
#[derive(Clone, Debug)]
pub struct Bad {
    /// The master it belongs to.
    pub master: String,
    pub fault: Fault,
    /// How the drawing begins again, where no order or first point puts it right.
    pub again: Option<Again>,
}

/// What is known of the held letter of a slot.
#[derive(Default)]
pub struct Blend {
    /// The letter and the masters it was looked at with.
    of: Option<(Arc<Glyph>, Arc<Vec<Master>>)>,
    pub bad: Rc<Vec<Bad>>,
}

impl Blend {
    /// Looks at the held letter when it changed. While something is dragged the last answer stands.
    fn follow(self, cx: &mut PlaceCx<'_>) -> Blend {
        let font = Arc::clone(&cx.view.doc.font);
        let Some(glyph) = font.glyph(&cx.glyph) else { return Blend::default() };
        if let Some((seen, masters)) = &self.of {
            let same = Arc::ptr_eq(seen, glyph) && Arc::ptr_eq(masters, &font.masters);
            if same || (cx.changing() && seen.name == glyph.name) {
                return self;
            }
        }
        let mut bad: Vec<Bad> = Vec::new();
        for fault in faults::of_one(cx, glyph) {
            // An alternate or in-between drawing is told of at the weight it belongs to.
            let Some(master) = glyph.layers.iter().find(|l| l.id == fault.layer).map(|l| l.master.clone()) else { continue };
            if bad.iter().all(|b| b.master != master) {
                let again = fault.begins_again().then(|| again::of(&cx.view.doc, glyph, &fault.layer));
                bad.push(Bad { master, fault, again });
            }
        }
        Blend { of: Some((Arc::clone(glyph), Arc::clone(&font.masters))), bad: Rc::new(bad) }
    }
}

/// The drawings of the held letter of a slot that do not blend.
pub fn of(places: &mut Places, app: &mut GlyphCraftApp, second: bool) -> Rc<Vec<Bad>> {
    let slot = if second { places.second.as_mut() } else { Some(&mut places.first) };
    let Some(kept) = slot.map(|slot| std::mem::take(&mut slot.blend)) else { return Rc::default() };
    let now = places.with(app, second, |_, cx| kept.follow(cx)).unwrap_or_default();
    let bad = Rc::clone(&now.bad);
    if let Some(slot) = if second { places.second.as_mut() } else { Some(&mut places.first) } {
        slot.blend = now;
    }
    bad
}

/// What the menu at the sign does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Repair,
    Hide,
    Weights,
}

/// The sign in the upper corner of `cell`, the room of a weight, for the drawing `bad`.
pub fn sign(ui: &mut Ui, cell: Rect, id: Id, bad: &Bad, made: &dyn Place, cx: &mut PlaceCx<'_>) {
    let look = &Look::of(ui);
    let (frame, words) = (Env::of(ui).words::<FrameWords>(), Env::of(ui).words::<WeightsWords>());
    let side = size::icon() + gap::XS;
    let at = Rect::from_min_size(pos2(cell.right() - side - gap::XS, cell.top() + gap::XS), Vec2::splat(side));
    let response = press(ui, at, id, words.fault.as_str(), true);
    if response.hovered() {
        ui.painter().rect_filled(at, look.radius, look.hover);
    }
    icon::paint(ui.painter(), at, Icon::Warning, size::icon(), look.warn);
    let response = response.on_hover_text(words.fault.as_str());

    let view = "view.showMasterCompatibility";
    let shows = cx.old_window().view.display.master_compatibility;
    if response.clicked() {
        // The points show where the letter is drawn.
        if cx.place == edit::DEF.id && made.points_itself() {
            cx.move_to_master(&bad.master);
        } else {
            let to = Stand::at_master(&cx.view.doc.font, &bad.master);
            cx.go_at(edit::DEF.id, to, json!({ "glyph": &*cx.glyph, "tool": "select" }));
        }
        if !shows {
            cx.fire(CommandRef::with_params(view, json!({ "on": true })));
        }
    }
    // The names of undo steps stay English.
    let (telling, english) = (Telling::of(ui), Telling::english());
    // A drawing that would only be a copy is asked about in Weights.
    let follows = || bad.again.as_ref().filter(|a| matches!(a, Again::Follows(_))).and_then(|a| a.command(&bad.fault.label(&english)));
    let repair = bad.fault.repair(&english).or_else(follows);
    let mut choices: Vec<Entry<Do>> = Vec::new();
    if repair.is_some() {
        choices.push(Entry::new(Do::Repair, bad.fault.label(&telling)));
    }
    choices.push(Entry::new(Do::Hide, frame.hide_points.as_str().to_string()));
    choices.push(Entry::new(Do::Weights, frame.in_masters.as_str().to_string()));
    match kit::picked(Menu::new(words.fault.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked, ui) {
        Some(Do::Repair) => {
            if let Some(command) = repair {
                cx.edit(command);
            }
        }
        Some(Do::Hide) => cx.fire(CommandRef::with_params(view, json!({ "on": false }))),
        Some(Do::Weights) => {
            let glyph = Arc::clone(&cx.glyph);
            cx.go(weights::DEF.id, json!({ "glyph": &*glyph, "view": "letter" }));
        }
        None => {}
    }
}
