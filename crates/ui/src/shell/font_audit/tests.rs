#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use craft::host::Host;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use crate::app::{APP, GlyphCraftApp, Msg};
use crate::testing::TestApp;

/// Glyph A: one closed curve whose rightmost point lies between its nodes (a missing extreme, a warning with a
/// safe fix). Glyph B: an open line (a failure whose fix is not safe).
fn audited_session() -> Session {
    let mut session = Session::with_document();
    let nodes = json!([
        {"x": 100, "y": 100}, {"x": 300, "y": 100, "type": "offcurve"}, {"x": 300, "y": 300, "type": "offcurve"}, {"x": 100, "y": 300, "type": "curve"}
    ]);
    session.execute("path.addPath", &json!({"glyph": "A", "closed": true, "nodes": nodes})).unwrap();
    session.execute("path.addPath", &json!({"glyph": "B", "closed": false, "nodes": [{"x": 400, "y": 0}, {"x": 500, "y": 0}]})).unwrap();
    session
}

fn audited_app() -> GlyphCraftApp {
    GlyphCraftApp::with_edit_tab(audited_session(), Arc::new(Host::builder(APP).build()))
}

fn call(app: &mut GlyphCraftApp, id: &str, params: Value) {
    if let Err(e) = app.run_now(Msg::Shell(CommandRef::with_params(id, params)), false) {
        panic!("{id}: {e}");
    }
}

fn refused(app: &mut GlyphCraftApp, id: &str, params: Value) -> String {
    app.run_now(Msg::Shell(CommandRef::with_params(id, params)), false).expect_err(id)
}

fn panel(app: &GlyphCraftApp) -> Value {
    super::panel_json(app)
}

fn id_of(app: &GlyphCraftApp, check: &str, glyph: &str) -> String {
    let run = app.view.font_audit.run.clone().unwrap();
    run.items.iter().find(|i| i.check == check && i.glyph.as_deref() == Some(glyph)).unwrap_or_else(|| panic!("no {check} on {glyph}")).id.clone()
}

fn has(app: &GlyphCraftApp, check: &str, glyph: &str) -> bool {
    let run = app.view.font_audit.run.clone().unwrap();
    run.items.iter().any(|i| i.check == check && i.glyph.as_deref() == Some(glyph) && !i.ignored)
}

fn undo_len(app: &GlyphCraftApp) -> usize {
    app.session.doc().unwrap().history.undo.len()
}

#[test]
fn show_panel_and_panel_run_list_what_audit_run_returns_and_filter_results_narrows_it() {
    let mut app = audited_app();
    assert!(crate::shell::commands::find("audit.showPanel").is_some_and(|(_, c)| c.menu == ["Window"]), "Window › Font Audit");
    call(&mut app, "audit.showPanel", json!({}));
    assert_eq!(panel(&app)["open"], true);

    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let out = panel(&app);
    assert_eq!((out["profile"].clone(), out["run"]["kept"].clone()), (json!("outlines"), json!(true)));
    let kept = app.session.query("audit.results", &json!({"includeIgnored": true})).unwrap();
    let ids: Vec<&str> = kept["results"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    let run = app.view.font_audit.run.clone().unwrap();
    assert_eq!(run.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ids, "the panel lists the run the engine keeps");
    assert!(has(&app, "check.outlines.missingExtremes", "A") && has(&app, "check.outlines.openPath", "B"));
    assert!(!app.models.font_audit.list.groups.is_empty(), "the view model lists the results while the panel shows");

    call(&mut app, "audit.filterResults", json!({"minSeverity": "fail"}));
    let rows = panel(&app)["rows"].as_array().unwrap().clone();
    assert!(!rows.is_empty() && rows.iter().all(|r| r["severity"] == "fail"), "{rows:?}");
    call(&mut app, "audit.filterResults", json!({"minSeverity": "warn", "text": "MissingExtremes", "groupBy": "glyph"}));
    let out = panel(&app);
    assert_eq!(out["listed"], 1, "the search ignores case");
    assert_eq!(out["rows"][0]["glyph"], "A");

    let before = app.view.font_audit.filter.clone();
    refused(&mut app, "audit.filterResults", json!({"minSeverity": "worst"}));
    refused(&mut app, "audit.filterResults", json!({"groups": ["outlines", "colour"]}));
    refused(&mut app, "audit.showPanel", json!({"target": "everything"}));
    assert_eq!(app.view.font_audit.filter, before, "a refused command changes nothing");
    assert_eq!(app.view.font_audit.target, "font");
    call(&mut app, "audit.showPanel", json!({"visible": false}));
    assert_eq!(panel(&app)["open"], false);
}

#[test]
fn reveal_issue_shows_the_glyph_and_next_and_previous_issue_wrap() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    call(&mut app, "audit.filterResults", json!({"minSeverity": "warn"}));
    let extreme = id_of(&app, "check.outlines.missingExtremes", "A");
    call(&mut app, "audit.revealIssue", json!({"result": extreme}));
    assert_eq!(app.view.tab().glyph.as_deref(), Some("A"), "the glyph shows");
    assert_eq!(app.view.font_audit.current.as_deref(), Some(extreme.as_str()));
    assert_eq!(app.view.font_audit.selected, vec![extreme.clone()]);

    let listed = panel(&app)["listed"].as_u64().unwrap() as usize;
    assert!(listed >= 2);
    let mut seen = Vec::new();
    for _ in 0..listed {
        call(&mut app, "audit.nextIssue", json!({}));
        seen.push(app.view.font_audit.current.clone().unwrap());
    }
    assert_eq!(seen.last(), Some(&extreme), "Next comes back to the start after the last result");
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), listed, "Next visits every listed result once");
    call(&mut app, "audit.previousIssue", json!({}));
    call(&mut app, "audit.nextIssue", json!({}));
    assert_eq!(app.view.font_audit.current.as_deref(), Some(extreme.as_str()), "Previous and Next undo each other");

    call(&mut app, "audit.nextIssue", json!({"scope": "glyph"}));
    assert_eq!(app.view.tab().glyph.as_deref(), Some("A"), "the glyph scope stays in the shown glyph");
    let run_id = app.view.font_audit.run.as_ref().and_then(|r| r.run_id.clone());
    call(&mut app, "audit.revealIssue", json!({"result": extreme, "runId": run_id}));
    assert!(refused(&mut app, "audit.revealIssue", json!({"result": extreme, "runId": "run0"})).contains("lists run"));
    refused(&mut app, "audit.revealIssue", json!({"result": "r999999"}));
    refused(&mut app, "audit.nextIssue", json!({"scope": "everywhere"}));
    call(&mut app, "audit.filterResults", json!({"text": "nothing matches this"}));
    refused(&mut app, "audit.nextIssue", json!({}));
}

#[test]
fn fix_fixes_the_selected_result_after_another_run_replaced_the_kept_one() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let extreme = id_of(&app, "check.outlines.missingExtremes", "A");
    // Another run (live audit, an agent) replaces the engine's kept run.
    app.session.execute("audit.run", &json!({"profile": "universal"})).unwrap();
    let undo = undo_len(&app);
    call(&mut app, "audit.panel.setView", json!({"selected": [extreme], "current": extreme}));
    call(&mut app, "audit.panel.fix", json!({}));
    assert!(!has(&app, "check.outlines.missingExtremes", "A"), "the re-run no longer lists the fixed result");
    assert!(has(&app, "check.outlines.openPath", "B"), "other results stay");
    assert_eq!(undo_len(&app), undo + 1, "the fix is one undo step");
}

/// Ids are positions, and the font changed since the panel's run: a button finds the chosen result in the new run, and
/// refuses when it is not there.
#[test]
fn a_button_takes_the_chosen_result_and_no_other_that_has_its_id_now() {
    for (button, check, glyph, done) in
        [("audit.panel.ignore", "check.outlines.openPath", "B", true), ("audit.panel.fix", "check.outlines.missingExtremes", "A", false)]
    {
        let mut app = audited_app();
        call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
        let chosen = id_of(&app, check, glyph);
        app.session.execute("path.addExtremes", &json!({"glyphs": ["A"]})).unwrap();
        app.session.execute("audit.run", &json!({"profile": "outlines"})).unwrap();
        let before = app.session.font().unwrap().clone();
        if done {
            call(&mut app, button, json!({"results": [chosen]}));
            let entries = app.session.query("audit.listIgnored", &json!({})).unwrap()["entries"].clone();
            assert_eq!((entries.as_array().map(Vec::len), &entries[0]["check"]), (Some(1), &json!(check)), "{entries}");
        } else {
            let why = refused(&mut app, button, json!({"results": [chosen]}));
            assert!(why.contains("choose from the new results"), "{why}");
            assert!(app.session.font().unwrap().same_as(&before), "no other result was fixed");
        }
    }
}

/// A run a confined agent asked for shows to the person, who can work with it: it is no changed one, and Preview, Ignore and
/// Fix run it again for them first.
#[test]
fn the_person_works_with_the_results_of_a_requests_run() {
    use glyphcraft_engine::file_access::{AutomationRoots, Scope};
    let dir = std::env::temp_dir().join(format!("glyphcraft-audit-request-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.fea"), "sub a by b;\n").unwrap();
    let request = Scope::request(AutomationRoots::new(Some(&dir), None).unwrap());
    for button in ["audit.panel.previewFix", "audit.panel.fix", "audit.panel.ignore"] {
        let mut session = Session::new();
        session.add_document(audited_session().font().unwrap().clone(), Some(dir.join("Font.glyphcraft"))).unwrap();
        session.execute("font.features.addFeature", &json!({"tag": "liga", "code": "include(rules.fea);"})).unwrap();
        let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
        request.run(|| call(&mut app, "audit.panel.run", json!({"profile": "outlines"})));
        let extreme = id_of(&app, "check.outlines.missingExtremes", "A");
        call(&mut app, "audit.panel.setView", json!({"selected": [extreme], "current": extreme}));
        assert_eq!(app.models.font_audit.blocked, "", "{button}");
        call(&mut app, button, json!({}));
        if button == "audit.panel.previewFix" {
            let preview = app.view.font_audit.preview.clone().unwrap();
            assert!(preview.planned.iter().any(|p| p.contains("path.addExtremes")), "{preview:?}");
            assert_eq!(app.view.font_audit.selected, preview.ids, "the chosen result stays chosen");
            call(&mut app, "audit.panel.fix", json!({"preview": true}));
        }
        assert!(!has(&app, "check.outlines.missingExtremes", "A"), "{button}");
        assert!(has(&app, "check.outlines.openPath", "B"), "{button}: other results stay");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The panel lists the person's run. A request that reveals a result of its own run leaves that list and what is chosen in
/// it.
#[test]
fn a_request_reveals_its_result_beside_the_persons_run() {
    use glyphcraft_engine::file_access::{AutomationRoots, Scope};
    let request = Scope::request(AutomationRoots::new(Some(&std::env::temp_dir()), None).unwrap());
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let open = id_of(&app, "check.outlines.openPath", "B");
    call(&mut app, "audit.panel.setView", json!({"selected": [open], "current": open}));
    let kept = |app: &GlyphCraftApp| {
        let st = &app.view.font_audit;
        (st.run.clone(), st.selected.clone(), st.current.clone())
    };
    let before = kept(&app);
    request.run(|| {
        let report = app.session.execute("audit.run", &json!({"profile": "outlines"})).unwrap();
        let on_a = report["results"].as_array().unwrap().iter().find(|r| r["location"]["glyph"] == "A").unwrap()["id"].clone();
        call(&mut app, "audit.revealIssue", json!({"result": on_a}));
        assert!(refused(&mut app, "audit.nextIssue", json!({})).contains("somebody else"));
    });
    assert!(kept(&app) == before);
}

/// The panel lists the run of the font it audited. Its buttons act on that one, which has a twin in front here.
#[test]
fn a_button_of_the_panel_acts_on_the_font_that_was_audited() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let (extreme, open) = (id_of(&app, "check.outlines.missingExtremes", "A"), id_of(&app, "check.outlines.openPath", "B"));
    let own = app.session.active().unwrap().id;
    let twin = glyphcraft_model::Font::clone(app.session.font().unwrap());
    app.session.add_document(twin, None).unwrap();
    let other = app.session.active().unwrap().id;
    assert_ne!(own, other);
    let font = |app: &GlyphCraftApp, id: u64| Arc::clone(&app.session.documents().iter().find(|doc| doc.id == id).unwrap().font);
    let before = font(&app, other);
    for (button, params) in [
        ("audit.panel.previewFix", json!({"results": [extreme.clone()]})),
        ("audit.panel.ignore", json!({"results": [open]})),
        ("audit.panel.fix", json!({"results": [extreme]})),
    ] {
        let index = app.session.documents().iter().position(|doc| doc.id == other).unwrap();
        app.session.execute("document.activate", &json!({"index": index})).unwrap();
        call(&mut app, button, params);
        assert_eq!(app.session.active().map(|doc| doc.id), Some(own), "{button}: the audited font is in front");
        assert!(Arc::ptr_eq(&before, &font(&app, other)), "{button}: the other font changed");
    }
    assert!(!has(&app, "check.outlines.missingExtremes", "A"), "the audited font is repaired");
}

#[test]
fn ignore_hides_the_selected_result_and_show_ignored_lists_it_again() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let open = id_of(&app, "check.outlines.openPath", "B");
    call(&mut app, "audit.panel.setView", json!({"selected": [open], "reason": "a stroke glyph"}));
    call(&mut app, "audit.panel.ignore", json!({}));
    assert!(!has(&app, "check.outlines.openPath", "B"), "the ignored result is hidden");
    call(&mut app, "audit.filterResults", json!({"showIgnored": true}));
    let out = panel(&app);
    let row = out["rows"].as_array().unwrap().iter().find(|r| r["check"] == "check.outlines.openPath").cloned().unwrap();
    assert_eq!(row["ignored"], true);
    let entries = app.session.query("audit.listIgnored", &json!({})).unwrap();
    assert_eq!(entries["entries"][0]["reason"], "a stroke glyph");

    call(&mut app, "audit.panel.setView", json!({"selected": [row["id"]]}));
    call(&mut app, "audit.panel.unignore", json!({}));
    assert!(has(&app, "check.outlines.openPath", "B"), "Stop Ignoring lists it again");
}

/// Stop Ignoring on a result of the whole font leaves what single glyphs have ignored.
#[test]
fn a_result_without_a_glyph_takes_back_the_whole_fonts_entry() {
    let item = |location: Value| super::run::Item::from_result(json!({"id": "r1", "check": "c", "location": location})).unwrap();
    for (location, params) in [
        (json!({}), json!({"check": "c", "fontWide": true})),
        (json!({"master": "m"}), json!({"check": "c", "master": "m", "fontWide": true})),
        (json!({"glyph": "A", "master": "m"}), json!({"check": "c", "glyph": "A", "master": "m"})),
    ] {
        assert_eq!(super::unignore_params(&item(location)), params);
    }
    let (wide, master) = (json!({"check": "c", "fontWide": true}), json!({"check": "c", "master": "m", "fontWide": true}));
    assert_eq!(super::once(vec![master.clone(), wide.clone(), wide.clone()]), vec![wide]);
    assert_eq!(super::once(vec![master.clone()]), vec![master]);
}

#[test]
fn a_run_in_steps_goes_on_once_a_frame_and_lists_what_audit_run_returns() {
    let mut session = audited_session();
    let whole = session.execute("audit.run", &json!({"profile": "outlines", "includeIgnored": true})).unwrap();
    let mut t = TestApp::with(session);
    t.ok("engine.execute", json!({"command": "audit.panel.run", "params": {"profile": "outlines", "inSteps": true}}));
    let started = t.ok("ui.inspect", json!({}))["fontAudit"].clone();
    assert!(started["progress"]["total"].as_u64().unwrap() > 3, "{started}");
    assert!(started["open"] == true, "the panel shows the run");
    t.frames(12);
    let done = t.ok("ui.inspect", json!({}))["fontAudit"].clone();
    assert_eq!(done["progress"], Value::Null, "the frames finished the run");
    assert_eq!(done["run"]["kept"], true);
    assert_eq!(done["run"]["results"].as_u64().unwrap() as usize, whole["results"].as_array().unwrap().len(), "the same results as one audit.run");
}

#[test]
fn cancel_lists_partial_results_and_changes_nothing() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let kept = panel(&app)["run"]["runId"].clone();
    let revision = app.session.doc().unwrap().revision;
    call(&mut app, "audit.panel.run", json!({"profile": "outlines", "inSteps": true}));
    // A new font's glyphs start .notdef, space, A: three layers reach A and stop before B.
    call(&mut app, "audit.panel.continue", json!({"budget": 3}));
    assert_eq!(panel(&app)["progress"]["done"], json!(3));
    call(&mut app, "audit.panel.cancel", json!({}));
    let out = panel(&app);
    assert_eq!(out["progress"], Value::Null);
    assert_eq!((out["run"]["partial"].clone(), out["run"]["kept"].clone()), (json!(true), json!(false)));
    let run = app.view.font_audit.run.clone().unwrap();
    assert!(!run.items.is_empty() && run.items.iter().all(|i| i.glyph.as_deref() != Some("B")), "only the first three layers were examined");
    assert_eq!(app.session.query("audit.results", &json!({})).unwrap()["runId"], kept, "the kept run is unchanged");
    assert_eq!(app.session.doc().unwrap().revision, revision, "the font is unchanged");
    assert!(refused(&mut app, "audit.panel.previewFix", json!({"results": [run.items[0].id]})).contains("engine keeps"));
    assert!(refused(&mut app, "audit.panel.cancel", json!({})).contains("in progress"));
    assert!(refused(&mut app, "audit.panel.continue", json!({})).contains("in progress"));
}

#[test]
fn preview_fix_lists_the_planned_edits_and_apply_makes_them() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let extreme = id_of(&app, "check.outlines.missingExtremes", "A");
    let revision = app.session.doc().unwrap().revision;
    let undo = undo_len(&app);
    call(&mut app, "audit.panel.previewFix", json!({"results": [extreme]}));
    let preview = app.view.font_audit.preview.clone().unwrap();
    assert!(preview.planned.iter().any(|p| p.contains("path.addExtremes")), "{preview:?}");
    assert_eq!(app.session.doc().unwrap().revision, revision, "a preview changes nothing");
    call(&mut app, "audit.panel.setView", json!({"selected": [extreme], "current": extreme}));
    assert!(app.models.font_audit.detail.as_ref().is_some_and(|d| d.previewed), "the detail area shows the preview");

    call(&mut app, "audit.panel.fix", json!({"preview": true}));
    assert!(!has(&app, "check.outlines.missingExtremes", "A"), "Apply fixed the previewed result");
    assert_eq!(undo_len(&app), undo + 1);
    assert!(app.view.font_audit.preview.is_none(), "the re-run drops the preview");
}

#[test]
fn export_report_writes_the_listed_run() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let listed = panel(&app)["run"].clone();
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-audit-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let js = dir.join("report.json");
    call(&mut app, "audit.panel.exportReport", json!({"path": js.to_string_lossy(), "format": "json"}));
    let written: Value = serde_json::from_slice(&std::fs::read(&js).unwrap()).unwrap();
    assert_eq!(written["runId"], listed["runId"]);
    assert_eq!(written["results"].as_array().unwrap().len(), listed["results"].as_u64().unwrap() as usize);
    assert!(refused(&mut app, "audit.panel.exportReport", json!({})).contains("`path`"));
    let _ = std::fs::remove_dir_all(&dir);
}

// ── The Audit Profile dialog ────────────────────────────────────────────────────────────────────

fn app_with_house() -> GlyphCraftApp {
    let mut app = audited_app();
    app.session.execute("audit.profile.save", &json!({"profile": "house", "label": "House", "include": ["outlines"]})).unwrap();
    app
}

fn shown(app: &mut GlyphCraftApp, id: &str) -> Value {
    app.session.query("audit.profile.show", &json!({"profile": id})).unwrap()
}

#[test]
fn edit_profile_and_close_profile_dialog_save_what_audit_profile_save_saves() {
    let mut app = app_with_house();
    call(&mut app, "audit.editProfile", json!({"profile": "house"}));
    let d = app.view.font_audit.draft.clone().unwrap();
    assert_eq!((d.id.as_str(), d.store.as_str(), d.read_only), ("house", "user", false));
    assert_eq!(d.include, vec!["outlines".to_string()]);
    assert_eq!(json!(d.count()), shown(&mut app, "outlines")["resolved"]["count"], "the draft runs what its include runs");

    let first = d.catalogue.iter().find(|c| d.runs(&c.id)).unwrap().id.clone();
    let mut edited = d.clone();
    edited.toggle(&first);
    app.view.font_audit.draft = Some(edited.clone());
    assert_eq!(shown(&mut app, "house")["exclude"], json!([]), "nothing is stored before Save");
    call(&mut app, "audit.closeProfileDialog", json!({"action": "save"}));
    assert!(app.view.font_audit.draft.is_none(), "Save closes the dialog");

    let mut direct = app_with_house();
    direct.session.execute("audit.profile.save", &edited.save_params()).unwrap();
    assert_eq!(shown(&mut app, "house"), shown(&mut direct, "house"), "the dialog saves what the command saves");
}

#[test]
fn a_built_in_profile_opens_read_only_and_duplicate_saves_a_user_profile_that_includes_it() {
    let mut app = audited_app();
    call(&mut app, "audit.editProfile", json!({"profile": "outlines"}));
    refused(&mut app, "audit.closeProfileDialog", json!({"action": "save"}));
    assert!(app.view.font_audit.draft.is_some(), "a refused save keeps the dialog open");

    let copy = app.view.font_audit.draft.as_ref().unwrap().duplicate();
    assert_eq!((copy.id.as_str(), copy.read_only, copy.store.as_str()), ("outlines-copy", false, "user"));
    app.view.font_audit.draft = Some(copy);
    call(&mut app, "audit.closeProfileDialog", json!({"action": "save"}));
    let saved = shown(&mut app, "outlines-copy");
    assert_eq!((saved["include"].clone(), saved["store"].clone()), (json!(["outlines"]), json!("user")));

    call(&mut app, "audit.editProfile", json!({"profile": "outlines-copy"}));
    call(&mut app, "audit.closeProfileDialog", json!({"action": "cancel"}));
    assert!(app.session.query("audit.profile.show", &json!({"profile": "outlines-copy"})).is_ok(), "Cancel changes nothing");
    call(&mut app, "audit.editProfile", json!({"profile": "outlines-copy"}));
    call(&mut app, "audit.closeProfileDialog", json!({"action": "delete"}));
    assert!(app.session.query("audit.profile.show", &json!({"profile": "outlines-copy"})).is_err());
}

#[test]
fn toggling_a_check_uses_checks_and_exclude_as_little_as_it_can() {
    let mut app = app_with_house();
    call(&mut app, "audit.editProfile", json!({"profile": "house"}));
    let mut d = app.view.font_audit.draft.clone().unwrap();
    let on = d.catalogue.iter().find(|c| d.runs(&c.id)).unwrap().id.clone();
    let off = d.catalogue.iter().find(|c| !d.runs(&c.id)).unwrap().id.clone();
    d.toggle(&on);
    d.toggle(&off);
    assert_eq!((d.exclude.clone(), d.checks.clone()), (vec![on.clone()], vec![off.clone()]));
    d.toggle(&on);
    d.toggle(&off);
    assert!(d.exclude.is_empty() && d.checks.is_empty(), "turning them back takes the entries out again");
    d.set_override(&on, "fail");
    assert_eq!(d.save_params()["overrides"], json!([{"check": on, "severity": "fail"}]));
    d.set_override(&on, "");
    assert_eq!(d.save_params()["overrides"], json!([]));
}

#[test]
fn the_profile_dialog_shows_in_the_window_and_closes_with_the_command() {
    let mut t = TestApp::with(audited_session());
    t.ok("engine.execute", json!({"command": "audit.editProfile", "params": {"profile": "outlines"}}));
    t.frames(3);
    let shown = t.ok("ui.inspect", json!({}));
    assert_eq!(shown["auditProfile"]["readOnly"], true, "{shown}");
    t.ok("engine.execute", json!({"command": "audit.closeProfileDialog", "params": {"action": "cancel"}}));
    t.frames(3);
    assert_eq!(t.ok("ui.inspect", json!({}))["auditProfile"], Value::Null);
}

/// The last step of a run was asked for before its panel closed: the panel stays closed and lists the results when it
/// opens again.
#[test]
fn a_run_that_ends_after_its_panel_closed_opens_nothing() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines", "inSteps": true}));
    call(&mut app, "audit.showPanel", json!({"visible": false}));
    for _ in 0..10_000 {
        if app.view.font_audit.progress.is_none() {
            break;
        }
        call(&mut app, "audit.panel.continue", json!({}));
    }
    assert!(app.view.font_audit.progress.is_none() && has(&app, "check.outlines.openPath", "B"));
    assert_eq!(panel(&app)["open"], false);
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    assert_eq!(panel(&app)["open"], true, "a run somebody asks for shows");
}

/// Passes that change nothing about the results keep the list they were given.
#[test]
fn the_list_is_made_once_for_a_run_and_a_filter() {
    let mut app = audited_app();
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    let list = |app: &GlyphCraftApp| Arc::clone(&app.models.font_audit.list);
    let first = list(&app);
    let extreme = id_of(&app, "check.outlines.missingExtremes", "A");
    call(&mut app, "audit.panel.setView", json!({"selected": [extreme], "current": extreme}));
    assert!(Arc::ptr_eq(&first, &list(&app)), "a selection leaves the list alone");
    call(&mut app, "audit.filterResults", json!({"minSeverity": "fail"}));
    assert!(!Arc::ptr_eq(&first, &list(&app)));
}

/// An included file that changed on disk makes the listed run one of another state of the font, as an edit does; run again
/// it is current.
#[test]
fn a_run_is_of_the_included_files_as_they_were() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-audit-include-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.fea"), "sub a by b;\n").unwrap();
    let font = audited_session().font().unwrap().clone();
    let mut session = Session::new();
    session.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
    session.execute("font.features.addFeature", &json!({"tag": "liga", "code": "include(rules.fea);"})).unwrap();
    let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
    let blocked = |app: &mut GlyphCraftApp| {
        call(app, "audit.panel.setView", json!({"selected": []}));
        app.models.font_audit.blocked.clone()
    };
    call(&mut app, "audit.panel.run", json!({"profile": "outlines"}));
    assert_eq!(blocked(&mut app), "");
    std::fs::write(dir.join("rules.fea"), "sub a by b;\nsub b by c;\n").unwrap();
    app.session.look_again();
    assert_eq!(blocked(&mut app), "changed");
    call(&mut app, "audit.panel.run", json!({"again": true}));
    assert_eq!(blocked(&mut app), "");
    std::fs::remove_dir_all(&dir).unwrap();
}
