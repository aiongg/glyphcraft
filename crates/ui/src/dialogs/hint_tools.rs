//! The dialogs of Glyph › PostScript Hinting and Glyph › TrueType Hinting that act on the whole font, and the TrueType
//! instructions of one glyph as text. Nothing runs until OK, one undo step each.
//!
//! | Dialog | Command | Asks |
//! |---|---|---|
//! | Autohint Whole Font (PostScript) | `autohint.ps.run` | whether glyphs that have hints get new ones, flex, hint replacement |
//! | Autohint Whole Font (TrueType) | `autohint.tt.run` | whether glyphs that have instructions get new ones |
//! | Widen Zones for the Grid | `hint.ps.fixZones` | nothing: it lists the zones and what each becomes |
//! | Remove Imported TrueType Hinting | `hint.tt.removeImportedHinting` | which parts go |
//! | TrueType Instructions as Text | `hint.tt.setProgramText` | the instructions, one per line |
//!
//! Widen Zones and Remove Imported Hinting say in the status line when the font has nothing for them, and do not open.

use glyphcraft_engine::Session;
use glyphcraft_engine::hinting::settings::{
    CVT_TABLE, FPGM_TABLE_ASSEMBLY, GASP_TABLE, IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY, PREP_TABLE_ASSEMBLY, is_hint_master,
};
use glyphcraft_engine::hinting::{PsZone, grid_step, needs_grid_widening, widen_zone};
use glyphcraft_engine::model::Font;
use serde_json::{Map, Value, json};

use super::fields::{Field, format_number};
use super::spec::{DialogSpec, Fields};
use crate::app::GlyphCraftApp;
use crate::shell::masters;

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new("dialog.autohintPostScript", "PostScript Autohint, Whole Font", "autohint.ps.run", Fields::Fixed(ps_fields))
        .run_on_ok()
        .buttons("Autohint", "")
        .message("Adds PostScript hints to every exporting glyph in every master."),
    DialogSpec::new("dialog.autohintTrueType", "TrueType Autohint, Whole Font", "autohint.tt.run", Fields::Fixed(tt_fields))
        .run_on_ok()
        .buttons("Autohint", "")
        .message("Adds TrueType instructions to every exporting glyph."),
    DialogSpec::new("dialog.widenZones", "Widen Zones for the Grid", "hint.ps.fixZones", Fields::Targeted(zone_fields))
        .run_on_ok()
        .buttons("Widen", "")
        .message("These alignment zones end exactly on the font's grid. Each grows by one unit at both ends, so rounded points stay inside."),
    DialogSpec::new(
        "dialog.removeImportedHinting",
        "Remove Imported TrueType Hinting",
        "hint.tt.removeImportedHinting",
        Fields::Targeted(imported_fields),
    )
    .run_on_ok()
    .buttons("Remove", "")
    .message("Removes the hinting this font had when it was opened from a TrueType file."),
    DialogSpec::new("dialog.trueTypeProgram", "TrueType Instructions as Text", "hint.tt.setProgramText", Fields::Targeted(program_fields))
        .run_on_ok()
        .buttons("Apply", "")
        .message("One instruction per line, such as: Snap 0.3 zone \"x-height\", or Stem 0.3 0.5. A point is path.node, lsb or rsb.")
        .from_window(program_target),
];

/// Most characters of instructions the text field takes; the command takes longer texts.
const MAX_PROGRAM_CHARS: usize = 100_000;
/// The height of the text field, in lines.
const PROGRAM_LINES: usize = 14;

fn ps_fields(_: &Session) -> Vec<Field> {
    vec![
        Field::bool("hintAll", "Replace Existing Hints", false, "On: glyphs that have PostScript hints get new ones; off: they keep theirs"),
        Field::bool("flex", "Flex", true, "Mark shallow curves, such as cupped serifs, to be drawn straight at small sizes"),
        Field::bool("hintSubstitution", "Hint Replacement", true, "Switch between groups of hints inside a glyph whose stems overlap"),
    ]
}

fn tt_fields(_: &Session) -> Vec<Field> {
    vec![Field::bool(
        "hintAll",
        "Replace Existing Instructions",
        false,
        "On: glyphs that have TrueType instructions get new ones; off: they keep theirs",
    )]
}

/// The masters' own zones the command widens, each with what it becomes.
fn zones_to_widen(font: &Font) -> Vec<String> {
    let Some(step) = grid_step(font) else { return Vec::new() };
    let text = |z: PsZone| format!("{} / {}", format_number(z.position), format_number(z.size));
    let mut rows = Vec::new();
    for master in font.masters.iter() {
        for zone in &master.zones {
            let zone = PsZone { position: zone.pos, size: zone.size };
            if needs_grid_widening(zone, step) {
                rows.push(format!("{}: {} → {}", master.name, text(zone), text(widen_zone(zone))));
            }
        }
    }
    rows
}

fn zone_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let rows = zones_to_widen(session.font().map_err(|e| e.to_string())?);
    if rows.is_empty() {
        return Err("Widen Zones for the Grid: no alignment zone needs it".into());
    }
    Ok(vec![Field::rows("zones", "Position / Size", rows, "The zones that change, by master")])
}

/// Whether `font` holds anything the command can remove.
fn has_imported_hinting(font: &Font) -> bool {
    let names = [CVT_TABLE, PREP_TABLE_ASSEMBLY, FPGM_TABLE_ASSEMBLY, GASP_TABLE];
    let mut lists = std::iter::once(&font.info.params).chain(font.masters.iter().map(|m| &m.params)).chain(font.instances.iter().map(|i| &i.params));
    let programs = [IMPORTED_GLYPH_PROGRAM_KEY, IMPORTED_OUTLINE_KEY];
    lists.any(|list| names.iter().any(|name| list.all(name).next().is_some()))
        || font.glyphs.iter().any(|g| g.layers.iter().any(|l| programs.iter().any(|key| l.info.user_data.get(key).is_some())))
}

fn imported_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Vec<Field>, String> {
    if !has_imported_hinting(session.font().map_err(|e| e.to_string())?) {
        return Err("Remove Imported TrueType Hinting: the font has none".into());
    }
    Ok(vec![
        Field::bool("glyphPrograms", "Glyph Programs", true, "The instructions each glyph came with"),
        Field::bool(
            "controlValueProgram",
            "Font Programs and Control Values",
            true,
            "The programs and values the glyph programs share (cvt, prep and fpgm)",
        ),
        Field::bool("gasp", "Smoothing Ranges", false, "The sizes at which text is smoothed or fitted to pixels (gasp)"),
    ])
}

/// The glyph the window shows, and its master when that one has instructions of its own; the command takes the main
/// master otherwise.
fn program_target(app: &GlyphCraftApp) -> Map<String, Value> {
    let mut out = Map::new();
    let Ok(font) = app.session.font() else { return out };
    let Some(glyph) = masters::shown_glyph(font, &app.view) else { return out };
    out.insert("glyph".into(), json!(glyph.name));
    if let Some(master) = masters::panel_master(font, &app.view).filter(|m| is_hint_master(font, &m.id)) {
        out.insert("master".into(), json!(master.id));
    }
    out
}

fn program_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let glyph = targets.get("glyph").and_then(Value::as_str).ok_or("TrueType Instructions as Text: select one glyph first")?.to_string();
    let query: Map<String, Value> = ["glyph", "master"].iter().filter_map(|k| targets.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
    let shown = session.query("hint.tt.getProgramText", &Value::Object(query)).map_err(|e| e.to_string())?;
    let program = shown.get("program").and_then(Value::as_str).unwrap_or_default();
    if program.chars().count() > MAX_PROGRAM_CHARS {
        return Err(format!("TrueType Instructions as Text: the instructions of {glyph} are too long to edit here"));
    }
    let label = format!("Instructions of {glyph}");
    let doc = "Snap, Stem, Shift, Interpolate and Delta, one per line; a line without an instruction is ignored, and an empty text removes them all";
    Ok(vec![Field { default: json!(program), ..Field::text_area("program", &label, MAX_PROGRAM_CHARS, PROGRAM_LINES, doc) }])
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use glyphcraft_engine::model::AlignmentZone;
    use serde_json::{Value, json};

    use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};
    use crate::control;

    /// A font with a stem in `I`, which the window shows.
    fn app() -> GlyphCraftApp {
        let mut session = Session::with_document();
        session.execute("glyph.newGlyph", &json!({"name": "I"})).ok();
        let stem = json!({"glyph": "I", "x": 100, "y": 0, "width": 80, "height": 700});
        session.execute("path.addRectangle", &stem).unwrap();
        let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("I".into())));
        app.drain();
        app
    }

    fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
        control::dispatch(app, method, &params).unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// Each menu item opens its dialog, and OK does what the command does with the fields' values.
    #[test]
    fn the_autohint_items_open_a_dialog_that_hints_the_font() {
        let table =
            [("autohint.ps.run", json!({"hintAll": false, "flex": true, "hintSubstitution": true})), ("autohint.tt.run", json!({"hintAll": false}))];
        for (command, params) in table {
            let mut app = app();
            app.fire(CommandRef::new(command));
            app.drain();
            let open = call(&mut app, "ui.dialog.inspect", json!({}));
            assert_eq!(open["params"], params, "{command}: the whole font, not the shown glyph");
            call(&mut app, "ui.dialog.confirm", json!({}));
            let mut direct = self::app();
            direct.session.execute(command, &params).unwrap();
            assert!(app.session.font().unwrap().same_as(direct.session.font().unwrap()), "{command}");
        }
    }

    /// The text opens with the glyph's instructions, and a line that does not parse keeps the dialog open.
    #[test]
    fn the_instructions_are_edited_as_text() {
        let mut app = app();
        app.fire(CommandRef::new("hint.tt.setProgramText"));
        app.drain();
        assert_eq!(call(&mut app, "ui.dialog.inspect", json!({}))["params"]["glyph"], "I");
        call(&mut app, "ui.dialog.set", json!({"field": "program", "value": "Nonsense"}));
        assert!(control::dispatch(&mut app, "ui.dialog.confirm", &json!({})).is_err());
        assert!(app.dialogs.open.is_some());
        call(&mut app, "ui.dialog.set", json!({"field": "program", "value": "Snap 0.0"}));
        call(&mut app, "ui.dialog.confirm", json!({}));
        let text = app.session.query("hint.tt.getProgramText", &json!({"glyph": "I"})).unwrap();
        assert_eq!(text["instructions"], 1, "{text}");
    }

    /// With nothing to do the item says so; with a zone on the grid it lists the zone and widens it.
    #[test]
    fn widen_zones_lists_what_changes() {
        let mut app = app();
        for command in ["hint.ps.fixZones", "hint.tt.removeImportedHinting"] {
            app.fire(CommandRef::new(command));
            app.drain();
            assert!(app.dialogs.open.is_none() && !app.status.is_empty(), "{command}: {}", app.status);
        }
        app.session
            .edit("Zones", |font| {
                Arc::make_mut(&mut font.info).settings.grid_length = Some(10.0);
                Arc::make_mut(&mut font.masters)[0].zones = vec![AlignmentZone { pos: 700.0, size: 10.0 }];
                Ok(())
            })
            .unwrap();
        app.fire(CommandRef::new("hint.ps.fixZones"));
        app.drain();
        let open = call(&mut app, "ui.dialog.inspect", json!({}));
        assert!(open["fields"][0]["value"][0].as_str().unwrap().ends_with("700 / 10 → 699 / 12"), "{open}");
        call(&mut app, "ui.dialog.confirm", json!({}));
        let zone = &app.session.font().unwrap().masters[0].zones[0];
        assert_eq!((zone.pos, zone.size), (699.0, 12.0));
    }
}
