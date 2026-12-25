//! The steps of a recipe as an export can run them: their commands without what they work on, for `filter.addToExport`.

use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::steps::{Kind, Stems, Step, Way, commands};

/// The parameters of a command that say what it works on.
const TARGETS: [&str; 4] = ["glyph", "glyphs", "layer", "layers"];

/// Whether an export can do what `step` does: a filter is given no glyph and keeps no stems.
fn runs(step: &Step) -> bool {
    match step.kind {
        Kind::Shape | Kind::Accent | Kind::Replace | Kind::Redraw | Kind::Space | Kind::Thickness | Kind::Extrude | Kind::OneWidth => false,
        Kind::Width | Kind::Size => step.way == Way::Along,
        Kind::Corners | Kind::Slant | Kind::Sides | Kind::Extremes | Kind::Overlap | Kind::Roughen | Kind::Move | Kind::Outline | Kind::Hatch => true,
    }
}

/// The first of `steps` that does something no export can do.
pub fn cannot_run(steps: &[Step]) -> Option<&Step> {
    steps.iter().find(|step| !step.idle() && !runs(step))
}

/// The commands of `steps` as `filter.addToExport` takes them: one for what a step does to every drawing. None for steps
/// that change nothing.
pub fn export_steps(steps: &[Step], font: &Font) -> Vec<Value> {
    // A drawing for each master, of whose stems nothing is known. The name stands for the glyphs, which are left out.
    let mut stems: Stems = font.masters.iter().map(|master| (master.id.clone(), None)).collect();
    let glyphs = ["a".to_string()];
    let mut out = Vec::new();
    for step in steps {
        let mut of_step: Vec<Value> = Vec::new();
        for (id, mut params) in commands(step, font, None, &glyphs, &mut stems) {
            if let Some(map) = params.as_object_mut() {
                map.retain(|key, _| !TARGETS.contains(&key.as_str()));
            }
            let one = json!({ "command": id, "params": params });
            if !of_step.contains(&one) {
                of_step.push(one);
            }
        }
        out.extend(of_step);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

    use std::sync::Arc;

    use glyphcraft_engine::Session;
    use glyphcraft_model::Instance;

    use super::*;

    /// A step that does something, in the way an export can run it where there is one.
    fn some(kind: Kind) -> Step {
        let a = match kind {
            Kind::Size | Kind::Width => 80.0,
            Kind::OneWidth => 500.0,
            _ => 10.0,
        };
        let b = if matches!(kind, Kind::Roughen | Kind::Hatch) { 40.0 } else { 5.0 };
        Step { a, b, way: if matches!(kind, Kind::Size | Kind::Width) { Way::Along } else { Way::Units }, ..Step::new(kind, 0.0) }
    }

    /// Every kind the menu offers as one that runs at export is taken by the engine, on its own.
    #[test]
    fn the_engine_takes_every_step_that_runs_at_export() {
        for kind in Kind::ALL {
            let step = some(kind);
            if cannot_run(std::slice::from_ref(&step)).is_some() || step.idle() {
                continue;
            }
            let mut s = Session::with_document();
            s.edit("a style", |font| {
                font.instances = Arc::new(vec![Instance { name: "Regular".into(), ..Instance::default() }]);
                Ok(())
            })
            .unwrap();
            let steps = export_steps(&[step], s.font().unwrap());
            let added = s.execute("filter.addToExport", &json!({ "instances": [0], "steps": steps }));
            let added = added.unwrap_or_else(|why| panic!("{kind:?}: {why}"));
            assert!(added["filters"].as_array().is_some_and(|all| !all.is_empty()), "{kind:?}");
        }
    }

    #[test]
    fn a_step_that_keeps_stems_or_needs_a_glyph_cannot_run() {
        let keeps = Step { way: Way::Keep, ..some(Kind::Size) };
        let steps = [Step::neutral(Kind::Thickness, 0.0), some(Kind::Corners), keeps.clone(), some(Kind::Thickness)];
        assert_eq!(cannot_run(&steps), Some(&keeps));
        assert_eq!(cannot_run(&steps[..2]), None);
    }
}
