//! View › Audit › Check Outlines… (`dialog.checkOutlines`): the classic outline check, with or without the repair, over
//! `audit.checkOutlines`.
//!
//! OK runs the command once. The Font Audit panel then lists what it found, or what is left after a repair
//! (`shell::font_audit::after_run`). A repair is one undo step.

use glyphcraft_engine::Session;
use serde_json::{Map, Value};

use super::fields::Field;
use super::scope;
use super::spec::{DialogSpec, Fields, Shaped};

pub const SPECS: &[DialogSpec] = &[DialogSpec::new(
    "dialog.checkOutlines",
    "Check Outlines",
    "audit.checkOutlines",
    Fields::Shaped(Shaped { fields, given: |_, given| Ok(given.clone()), params, link: |_, _| {} }),
)
.run_on_ok()
.buttons("Check", "")
.message("The Font Audit panel lists what is found, or what is left after a repair.")
.from_window(scope::from_window)];

fn fields(_: &Session) -> Vec<Field> {
    vec![
        Field::bool(
            "overlapChecks",
            "Overlaps and Tiny Paths",
            true,
            "Look for overlapping paths, holes that fill in and paths smaller than the area below",
        ),
        Field::number("minArea", "Smallest Path Area", 0.0, 1_000_000.0, 25.0, "A path that covers less than this many square units is tiny"),
        Field::bool("basicChecks", "Points and Segments", true, "Look for points on top of each other, flat curves and points on a straight line"),
        Field::number("tolerance", "Tolerance", 0.0, 100.0, 0.0, "How many units a curve or point may be off the line and still count as flat"),
        scope::field(),
        Field::bool("fix", "Repair", false, "Repair everything found, also where that changes the design a little").in_group("Repair"),
        Field::bool("keepContourOrder", "Keep Path Order", true, "Keep the order of the paths and their start points after removing overlaps")
            .in_group("Repair"),
        Field::bool("decimal", "Keep Decimals", false, "Round repaired points to three decimals instead of whole units").in_group("Repair"),
        Field::choice(
            "keepOriginal",
            "Original Outlines",
            &[("backupLayer", "Keep in a Backup Layer"), ("none", "Do Not Keep")],
            "backupLayer",
            "Whether each repaired layer is first copied to a backup layer",
        )
        .in_group("Repair"),
    ]
}

fn params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out: Map<String, Value> = values.iter().filter(|(key, _)| *key != "selectedGlyphs").map(|(k, v)| (k.clone(), v.clone())).collect();
    scope::apply(values, &mut out);
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp};
    use crate::dialogs::form;
    use crate::shell::font_audit::shows;

    /// The menu item opens the dialog; Check lists the double point in the Font Audit panel and changes nothing; with
    /// Repair the panel lists the rest, and running the audit again there keeps the same checks.
    #[test]
    fn check_lists_the_findings_in_the_panel_and_repair_removes_them() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let nodes = json!([{"x": 0, "y": 0}, {"x": 300, "y": 0}, {"x": 300, "y": 0}, {"x": 300, "y": 300}, {"x": 0, "y": 300}]);
        app.session.execute("path.addPath", &json!({"glyph": "A", "closed": true, "nodes": nodes})).unwrap();
        let found = |app: &GlyphCraftApp| {
            let run = app.view.font_audit.run.clone().unwrap();
            run.items.iter().filter(|i| i.check == "check.outlines.coincidentPoints" && i.glyph.as_deref() == Some("A")).count()
        };
        let before = app.session.doc().unwrap().font.clone();

        app.fire(CommandRef::new("audit.checkOutlines"));
        assert_eq!(form::inspect(&app)["dialog"], "dialog.checkOutlines", "{}", app.status);
        form::confirm(&mut app).unwrap();
        assert!(shows(&app), "the Font Audit panel shows");
        assert_eq!(found(&app), 1);
        let checks = |app: &GlyphCraftApp| app.view.font_audit.run.clone().unwrap().params["checks"].clone();
        let first = checks(&app);
        assert!(first.as_array().unwrap().contains(&json!("check.outlines.coincidentPoints")), "{first}");
        assert!(Arc::ptr_eq(&before, &app.session.doc().unwrap().font), "a check changes nothing");

        app.fire(CommandRef::new("audit.checkOutlines"));
        form::set(&mut app, "fix", &json!(true)).unwrap();
        form::confirm(&mut app).unwrap();
        assert_eq!(found(&app), 0, "repaired");
        assert_eq!(checks(&app), first);
    }
}
