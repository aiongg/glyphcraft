//! The second of two quick clicks, whatever was clicked before them.
//!
//! egui counts three clicks in a row by the time between them, and looks only at the last two for the place. So after a click
//! on one thing and, right after it, two on another, egui calls the last one a third click: nothing there hears of a double
//! click. [`twice`] knows that the click before it was the first at its place.
//!
//! Meant for egui, `src/input_state/mod.rs`: there `PointerState::click_count` would go on from the count of the last click.

use egui::{Context, Id, NUM_POINTER_BUTTONS, Plugin, PointerButton, Response, Ui};

const BUTTONS: [PointerButton; NUM_POINTER_BUTTONS] =
    [PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle, PointerButton::Extra1, PointerButton::Extra2];

/// The clicks of a window.
#[derive(Clone, Copy, Default, PartialEq)]
struct Clicks {
    /// The number of the last click among those at its place: 1, 2, or 3 for every later one.
    last: u8,
    /// A second click with the primary button came in this pass.
    second: bool,
}

/// Counts in the pass of every window.
struct ClickCount;

impl Plugin for ClickCount {
    fn debug_name(&self) -> &'static str {
        "craft_ext click count"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let key = key(ctx);
        let was = ctx.data(|d| d.get_temp::<Clicks>(key)).unwrap_or_default();
        let now = ctx.input(|i| {
            let pointer = &i.pointer;
            let double = BUTTONS.iter().any(|button| pointer.button_double_clicked(*button));
            let triple = BUTTONS.iter().any(|button| pointer.button_triple_clicked(*button));
            // The click before egui's third one was the first at its place.
            let after_first = was.last == 1;
            let last = match (pointer.any_click(), double, triple) {
                (false, ..) => was.last,
                (_, _, true) if !after_first => 3,
                (_, false, false) => 1,
                _ => 2,
            };
            let second =
                pointer.button_double_clicked(PointerButton::Primary) || (after_first && pointer.button_triple_clicked(PointerButton::Primary));
            Clicks { last, second }
        });
        if now != was {
            ctx.data_mut(|d| d.insert_temp(key, now));
        }
    }
}

/// Where the clicks of the window are kept whose pass runs.
fn key(ctx: &Context) -> Id {
    Id::unique("craft_ext.clicks").with(ctx.viewport_id())
}

/// Counts the clicks in every window of `ctx`, from the next pass on. Call it as often as is handy.
pub fn install(ctx: &Context) {
    if ctx.plugin_opt::<ClickCount>().is_none() {
        ctx.add_plugin(ClickCount);
    }
}

/// Whether the second of two quick clicks at one place came in this pass. Without [`install`] it is what egui says. Do not ask
/// inside of `Context::input`.
pub fn second(ctx: &Context) -> bool {
    let key = key(ctx);
    ctx.input(|i| i.pointer.button_double_clicked(PointerButton::Primary))
        || ctx.data(|d| d.get_temp::<Clicks>(key)).is_some_and(|clicks| clicks.second)
}

/// As `Response::double_clicked`, also right after a click on something else.
pub fn twice(response: &Response) -> bool {
    response.clicked_by(PointerButton::Primary) && second(&response.ctx)
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, RawInput, pos2};

    use super::*;

    /// Which passes have a second click, for passes that come so many seconds after the one before and have clicks at these places.
    fn seconds(passes: &[(f64, &[f32])]) -> Vec<bool> {
        let ctx = Context::default();
        install(&ctx);
        let mut time = 1.0;
        let mut out = Vec::new();
        for (pause, places) in passes {
            time += pause;
            let button =
                |x: f32, pressed| Event::PointerButton { pos: pos2(x, 50.0), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            let events = places.iter().flat_map(|x| [button(*x, true), button(*x, false)]).collect();
            let mut came = false;
            let mut shown = ctx.run_ui(RawInput { time: Some(time), events, ..RawInput::default() }, |ui| came |= second(ui.ctx()));
            // Nobody draws this; egui wants to be told that its textures are not needed.
            shown.textures_delta.clear();
            out.push(came);
        }
        out
    }

    #[test]
    fn a_click_elsewhere_right_before_does_not_take_a_double_click_away() {
        const HERE: &[f32] = &[20.0];
        const THERE: &[f32] = &[200.0];
        assert_eq!(seconds(&[(0.0, HERE), (0.1, HERE), (0.1, &[])]), [false, true, false], "two clicks");
        assert_eq!(seconds(&[(0.0, HERE), (0.1, HERE), (0.1, HERE), (0.1, HERE)]), [false, true, false, false], "the third is no second");
        assert_eq!(seconds(&[(0.0, THERE), (0.1, HERE), (0.1, HERE), (0.1, HERE)]), [false, false, true, false], "one elsewhere before");
        assert_eq!(seconds(&[(0.0, THERE), (0.1, &[20.0, 20.0])]), [false, true], "both in one slow pass");
        assert_eq!(seconds(&[(0.0, THERE), (0.1, HERE), (1.0, HERE)]), [false, false, false], "too late");
        assert_eq!(seconds(&[(0.0, HERE), (0.1, THERE), (0.1, HERE)]), [false, false, false], "each elsewhere");
    }
}
