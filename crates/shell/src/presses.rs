//! When a press is a click. With a mouse, a press that stayed in its place is a click however long it lasted: when the app
//! stands still while the button is down (a very large font, a busy computer), that time says nothing about what the person
//! did. With a finger, a long press in one place opens the context menu, as a right click does, so there egui keeps its limit.

use egui::{Context, Event, InputOptions, Plugin, RawInput, TouchPhase};

/// Sets egui's longest click for each pass of each window.
struct Presses;

pub fn install(ctx: &Context) {
    ctx.add_plugin(Presses);
}

impl Plugin for Presses {
    fn debug_name(&self) -> &'static str {
        "glyphcraft presses"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let long = InputOptions::default().max_click_duration;
        // What the window saw until now: a finger that it did not see down for that long only tapped, also when the lift
        // reaches it late.
        let (down, held) = ctx
            .input_for(input.viewport_id, |seen| (seen.any_touches(), seen.pointer.press_start_time().is_some_and(|start| seen.time - start > long)));
        let touches = |is: fn(&TouchPhase) -> bool| input.events.iter().any(|event| matches!(event, Event::Touch { phase, .. } if is(phase)));
        let lifts = touches(|phase| matches!(phase, TouchPhase::End | TouchPhase::Cancel));
        let finger = (down || touches(|phase| *phase == TouchPhase::Start)) && (held || !lifts);
        ctx.options_mut(|options| options.input_options.max_click_duration = if finger { long } else { f64::INFINITY });
    }
}
