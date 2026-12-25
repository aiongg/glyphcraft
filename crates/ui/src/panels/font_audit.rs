//! The Font Audit panel (`window.fontAudit`): runs audits and lists their results.
//!
//! | Control | Posts |
//! |---|---|
//! | profile and target pop-ups | `audit.showPanel {profile}`, `{target}` |
//! | Run; Cancel beside the progress bar | `audit.panel.run {inSteps: true}`; `audit.panel.cancel` |
//! | gear menu | `audit.editProfile`, `audit.profile.setDefault` with the chosen profile, Check Outlines (`dialog.checkOutlines`), the export row (`audit.panel.setView {exportOpen}`), `audit.clearCache` |
//! | export row: file, format, Export | `audit.panel.setView {exportPath, exportFormat}`, `audit.panel.exportReport` |
//! | severity choices, group menu, search, Fixable Only, Current Glyph Only, Show Ignored, group-by pop-up | `audit.filterResults` |
//! | the result tree: press, Cmd and Shift press, group disclosure | `audit.panel.setView {selected, current}`, `{groupOpen}` |
//! | double press or Enter on a result | `audit.revealIssue` |
//! | Preview Fix, Apply, Fix, Fix All Safe | `audit.panel.previewFix`, `audit.panel.fix` |
//! | reason field, Ignore, Stop Ignoring | `audit.panel.setView {reason}`, `audit.panel.ignore`, `audit.panel.unignore` |
//! | Previous, Next | `audit.previousIssue`, `audit.nextIssue` |

use std::borrow::Cow;

use craft::behavior::{ColumnKey, ColumnWidth, DisplayOrder, ItemSource, Selection};
use craft::ui::buttons::{Button, ToggleButton};
use craft::ui::choice::Segmented;
use craft::ui::contract::{
    Bind, CollectionEvent, ColumnSpec, Entry, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Tracked, Trigger,
};
use craft::ui::display::{Progress, Shade, Text};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::{List, ListRow, RowInk};
use craft::ui::menu::{Menu, MenuItem};
use craft::ui::pickers::Select;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::text::TextField;
use egui::Ui;
use serde_json::{Value, json};

use crate::app::Msg;
use crate::app::models::font_audit::{AuditGroup, AuditList, Entry as AuditEntry, FontAuditModel};
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::shell::font_audit::run::{GROUP_BY, GROUPS, SEVERITIES, TARGETS};
use crate::shell::font_audit::{EXPORT_FORMATS, MAX_TEXT};

craft::ui::words! {
    /// The words of the Font Audit panel.
    pub struct FontAuditWords {
        profile: "glyphcraftFontAudit.profile" = "Profile";
        default_profile: template "glyphcraftFontAudit.defaultProfile" = "Default ({profile})";
        outlines: "glyphcraftFontAudit.outlines" = "Outlines";
        opentype: "glyphcraftFontAudit.opentype" = "OpenType";
        universal: "glyphcraftFontAudit.universal" = "Universal";
        strict: "glyphcraftFontAudit.strict" = "Strict";
        target: "glyphcraftFontAudit.target" = "Target";
        this_font: "glyphcraftFontAudit.thisFont" = "This Font";
        selected_glyphs: "glyphcraftFontAudit.selectedGlyphs" = "Selected Glyphs";
        current_glyph: "glyphcraftFontAudit.currentGlyph" = "Current Glyph";
        export_target: "glyphcraftFontAudit.exportTarget" = "Export of This Font";
        family: "glyphcraftFontAudit.family" = "Family of Open Fonts";
        run: "glyphcraftFontAudit.run" = "Run";
        run_tip: "glyphcraftFontAudit.runTip" = "Run the audit with this profile on this target";
        cancel: "glyphcraftFontAudit.cancel" = "Cancel";
        cancel_tip: "glyphcraftFontAudit.cancelTip" = "Stop the audit; what it found so far is listed, marked partial";
        progress: "glyphcraftFontAudit.progress" = "Audit progress";
        done_of: template "glyphcraftFontAudit.doneOf" = "{done} of {total}";
        options: "glyphcraftFontAudit.options" = "Options";
        edit_profiles: "glyphcraftFontAudit.editProfiles" = "Edit Profiles and Thresholds…";
        default_for_font: "glyphcraftFontAudit.defaultForFont" = "Make This Profile the Font's Default";
        default_for_app: "glyphcraftFontAudit.defaultForApp" = "Make This Profile the Default for All Fonts";
        clear_default: "glyphcraftFontAudit.clearDefault" = "Clear the Font's Default Profile";
        check_outlines: "glyphcraftFontAudit.checkOutlines" = "Check Outlines…";
        export_report: "glyphcraftFontAudit.exportReport" = "Export Report…";
        clear_cache: "glyphcraftFontAudit.clearCache" = "Clear Cache";
        report_file: "glyphcraftFontAudit.reportFile" = "Report file";
        format: "glyphcraftFontAudit.format" = "Format";
        export: "glyphcraftFontAudit.export" = "Export";
        html: "glyphcraftFontAudit.html" = "HTML";
        markdown: "glyphcraftFontAudit.markdown" = "Markdown";
        json: "glyphcraftFontAudit.json" = "JSON";
        text: "glyphcraftFontAudit.text" = "Text";
        hint: "glyphcraftFontAudit.hint" = "Choose a profile and a target, then press Run.";
        fail: "glyphcraftFontAudit.fail" = "Fail";
        warn: "glyphcraftFontAudit.warn" = "Warn";
        info: "glyphcraftFontAudit.info" = "Info";
        /// The counts of a run, in one line.
        fail_count: template "glyphcraftFontAudit.failCount" = "Fail {n}";
        warn_count: template "glyphcraftFontAudit.warnCount" = "Warn {n}";
        info_count: template "glyphcraftFontAudit.infoCount" = "Info {n}";
        passed_count: template "glyphcraftFontAudit.passedCount" = "Passed {n}";
        skipped_count: template "glyphcraftFontAudit.skippedCount" = "Skipped {n}";
        ignored_count: template "glyphcraftFontAudit.ignoredCount" = "Ignored {n}";
        error_count: template "glyphcraftFontAudit.errorCount" = "Errors {n}";
        partial: "glyphcraftFontAudit.partial" = "Partial results: the run was cancelled.";
        partial_after: template "glyphcraftFontAudit.partialAfter" = "Partial results: the run was cancelled after {done} of {total} steps.";
        severity: "glyphcraftFontAudit.severity" = "Severity";
        all: "glyphcraftFontAudit.all" = "All";
        warnings_failures: "glyphcraftFontAudit.warningsFailures" = "Warnings and Failures";
        failures: "glyphcraftFontAudit.failures" = "Failures";
        all_groups: "glyphcraftFontAudit.allGroups" = "All Groups";
        groups: "glyphcraftFontAudit.groups" = "Groups";
        /// How many groups the list is narrowed to.
        some_groups: count "glyphcraftFontAudit.someGroups" = "{n} Group" | "{n} Groups";
        search: "glyphcraftFontAudit.search" = "Search";
        fixable_only: "glyphcraftFontAudit.fixableOnly" = "Fixable Only";
        current_glyph_only: "glyphcraftFontAudit.currentGlyphOnly" = "Current Glyph Only";
        show_ignored: "glyphcraftFontAudit.showIgnored" = "Show Ignored";
        group_by: "glyphcraftFontAudit.groupBy" = "Group By";
        by_check: "glyphcraftFontAudit.byCheck" = "By Check";
        by_glyph: "glyphcraftFontAudit.byGlyph" = "By Glyph";
        by_severity: "glyphcraftFontAudit.bySeverity" = "By Severity";
        results: "glyphcraftFontAudit.results" = "Results";
        place: "glyphcraftFontAudit.place" = "Place";
        master: "glyphcraftFontAudit.master" = "Master";
        message: "glyphcraftFontAudit.message" = "Message";
        no_issues: "glyphcraftFontAudit.noIssues" = "No issues found.";
        no_match: "glyphcraftFontAudit.noMatch" = "No result matches the filters.";
        font_wide: "glyphcraftFontAudit.fontWide" = "Font-wide results";
        notes: "glyphcraftFontAudit.notes" = "Notes";
        warnings: "glyphcraftFontAudit.warnings" = "Warnings";
        /// A group and how many results it has.
        group_heading: template "glyphcraftFontAudit.groupHeading" = "{name} ({n})";
        ignored_mark: template "glyphcraftFontAudit.ignoredMark" = "{message} (ignored)";
        stale_mark: template "glyphcraftFontAudit.staleMark" = "{message} (changed since the run)";
        loc_glyph: template "glyphcraftFontAudit.locGlyph" = "glyph {value}";
        loc_master: template "glyphcraftFontAudit.locMaster" = "master {value}";
        loc_layer: template "glyphcraftFontAudit.locLayer" = "layer {value}";
        loc_table: template "glyphcraftFontAudit.locTable" = "table {value}";
        loc_field: template "glyphcraftFontAudit.locField" = "field {value}";
        loc_instance: template "glyphcraftFontAudit.locInstance" = "instance {value}";
        loc_source_field: template "glyphcraftFontAudit.locSourceField" = "Font Info field {value}";
        loc_fonts: template "glyphcraftFontAudit.locFonts" = "{value} fonts";
        /// What a fix does, and whether it is safe.
        fix_line: template "glyphcraftFontAudit.fixLine" = "Fix: {what} ({kind})";
        automatic_fix: "glyphcraftFontAudit.automaticFix" = "an automatic fix";
        safe: "glyphcraftFontAudit.safe" = "safe";
        changes_design: "glyphcraftFontAudit.changesDesign" = "changes the design";
        no_fix: "glyphcraftFontAudit.noFix" = "No automatic fix.";
        fix_preview: template "glyphcraftFontAudit.fixPreview" = "Fix preview ({n})";
        nothing_changes: "glyphcraftFontAudit.nothingChanges" = "Nothing would change.";
        skipped_step: template "glyphcraftFontAudit.skippedStep" = "Skipped: {why}";
        preview_fix: "glyphcraftFontAudit.previewFix" = "Preview Fix";
        preview_fix_tip: "glyphcraftFontAudit.previewFixTip" = "Show what fixing the selected results would change";
        apply: "glyphcraftFontAudit.apply" = "Apply";
        apply_tip: "glyphcraftFontAudit.applyTip" = "Make the changes the preview lists";
        fix: "glyphcraftFontAudit.fix" = "Fix";
        fix_tip: "glyphcraftFontAudit.fixTip" = "Fix the selected results";
        fix_all_safe: "glyphcraftFontAudit.fixAllSafe" = "Fix All Safe";
        fix_all_safe_tip: "glyphcraftFontAudit.fixAllSafeTip" = "Fix every listed result whose fix keeps the design";
        reason: "glyphcraftFontAudit.reason" = "Reason";
        ignore: "glyphcraftFontAudit.ignore" = "Ignore";
        ignore_tip: "glyphcraftFontAudit.ignoreTip" = "Hide the selected results from now on, with this reason";
        unignore: "glyphcraftFontAudit.unignore" = "Stop Ignoring";
        unignore_tip: "glyphcraftFontAudit.unignoreTip" = "List the selected ignored results again";
        previous: "glyphcraftFontAudit.previous" = "Previous";
        previous_tip: "glyphcraftFontAudit.previousTip" = "Reveal the listed result before this one";
        next: "glyphcraftFontAudit.next" = "Next";
        next_tip: "glyphcraftFontAudit.nextTip" = "Reveal the listed result after this one";
        why_partial: "glyphcraftFontAudit.whyPartial" = "Partial results of a cancelled run cannot be fixed or ignored: press Run again";
        why_files: "glyphcraftFontAudit.whyFiles" = "Results of font files are fixed and ignored in the files themselves";
        why_inactive: "glyphcraftFontAudit.whyInactive" = "The font of this run is not the active font";
        why_changed: "glyphcraftFontAudit.whyChanged" = "The font changed since this run: press Run again";
    }
}

/// Rows the result list shows before it scrolls: the panel body around it scrolls too.
const LIST_ROWS: u16 = 16;

/// The widths of the columns, in points. A column as wide as its widest cell would have every result laid out.
const SEVERITY_WIDTH: f32 = 90.0;
const NAME_WIDTH: f32 = 130.0;

const SEVERITY: ColumnKey = ColumnKey::new("severity");
const PLACE: ColumnKey = ColumnKey::new("place");
const MASTER: ColumnKey = ColumnKey::new("master");
const MESSAGE: ColumnKey = ColumnKey::new("message");

pub struct Props<'a> {
    pub model: &'a Tracked<FontAuditModel>,
    pub sent: &'a mut Vec<Msg>,
}

pub fn show(ui: &mut Ui, mut props: Props<'_>) {
    view(&mut props, ui);
}

fn shell(id: &str, params: Value) -> Msg {
    Msg::Shell(CommandRef::with_params(id, params))
}

fn view(props: &mut Props<'_>, ui: &mut Ui) {
    let model: &FontAuditModel = props.model;
    let sent = &mut *props.sent;
    let words = Env::of(ui).words::<FontAuditWords>();
    let _ = Stack::new().fill_width().show(ui, |ui, _| {
        header(ui, &words, model, sent);
        if model.export_open && model.has_run {
            export_row(ui, &words, model, sent);
        }
        if !model.has_run {
            Text::new(words.hint.clone()).shade(Shade::Muted).show(ui);
            return;
        }
        summary(ui, &words, model);
        filters(ui, &words, model, sent);
        results(ui, &words, model, sent);
        details(ui, &words, model);
        buttons(ui, &words, model, sent);
    });
}

fn profile_name(words: &FontAuditWords, id: &str, label: Option<&String>) -> Label {
    match (label, id) {
        (Some(l), _) => l.clone().into(),
        (None, "outlines") => words.outlines.clone(),
        (None, "opentype") => words.opentype.clone(),
        (None, "universal") => words.universal.clone(),
        (None, "strict") => words.strict.clone(),
        (None, other) => other.to_string().into(),
    }
}

fn header(ui: &mut Ui, words: &FontAuditWords, model: &FontAuditModel, sent: &mut Vec<Msg>) {
    let default_label = model.profiles.iter().find(|p| p.id == model.default_profile).map(|p| profile_name(words, &p.id, p.label.as_ref()));
    let default_text = words.default_profile.fill(&[("profile", default_label.as_ref().map_or(model.default_profile.as_str(), Label::as_str))]);
    let profiles: Vec<Entry<String>> = std::iter::once(Entry::new(String::new(), default_text))
        .chain(model.profiles.iter().map(|p| Entry::new(p.id.clone(), profile_name(words, &p.id, p.label.as_ref()))))
        .collect();
    let target_words = [&words.this_font, &words.selected_glyphs, &words.current_glyph, &words.export_target, &words.family];
    let targets: Vec<Entry<String>> = TARGETS.iter().zip(target_words).map(|(id, label)| Entry::new(id.to_string(), label.clone())).collect();
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        let current = model.profile.clone().unwrap_or_default();
        if let Some(picked) = Select::new(words.profile.clone(), Bind::given(current.clone()), &profiles).show(ui).events.committed()
            && *picked != current
        {
            let profile = if picked.is_empty() { Value::Null } else { json!(picked) };
            sent.push(shell("audit.showPanel", json!({ "visible": true, "profile": profile })));
        }
        if let Some(picked) = Select::new(words.target.clone(), Bind::given(model.target.clone()), &targets).show(ui).events.committed()
            && *picked != model.target
        {
            sent.push(shell("audit.showPanel", json!({ "visible": true, "target": picked })));
        }
        match model.progress {
            Some(p) => {
                let t = Tongue::of(ui);
                let fraction = if p.total == 0 { 0.0 } else { (p.done as f32 / p.total as f32).clamp(0.0, 1.0) };
                Progress::new(fraction).label(words.done_of.fill(&[("done", &count(&t, p.done)), ("total", &count(&t, p.total))])).show(ui);
                if Button::new(words.cancel.clone()).tooltip(words.cancel_tip.clone()).show(ui).clicked() {
                    sent.push(shell("audit.panel.cancel", json!({})));
                }
            }
            None => {
                if Button::new(words.run.clone()).tooltip(words.run_tip.clone()).show(ui).clicked() {
                    sent.push(shell("audit.panel.run", json!({ "inSteps": true })));
                }
            }
        }
        let opener = Button::new(words.options.clone()).show(ui);
        Menu::new(words.options.clone()).opened_by(&opener, Trigger::Click).show(ui, |ui, _| {
            if MenuItem::new(words.edit_profiles.clone()).show(ui).ran {
                let profile = model.profile.clone().map_or(Value::Null, Value::String);
                sent.push(shell("audit.editProfile", if profile.is_null() { json!({}) } else { json!({ "profile": profile }) }));
            }
            // Without a choice the pop-up shows the default itself.
            for (label, target) in [(&words.default_for_font, "document"), (&words.default_for_app, "application")] {
                if MenuItem::new(label.clone()).enabled(model.profile.is_some()).show(ui).ran {
                    sent.push(Msg::run("audit.profile.setDefault", json!({ "profile": model.profile, "target": target })));
                }
            }
            if MenuItem::new(words.clear_default.clone()).show(ui).ran {
                sent.push(Msg::run("audit.profile.setDefault", json!({ "profile": null, "target": "document" })));
            }
            if MenuItem::new(words.check_outlines.clone()).show(ui).ran {
                sent.push(shell("dialog.open", json!({ "command": "audit.checkOutlines" })));
            }
            if MenuItem::new(words.export_report.clone()).enabled(model.has_run).show(ui).ran {
                sent.push(shell("audit.panel.setView", json!({ "exportOpen": !model.export_open })));
            }
            if MenuItem::new(words.clear_cache.clone()).show(ui).ran {
                sent.push(Msg::run("audit.clearCache", json!({})));
            }
        });
    });
}

fn export_row(ui: &mut Ui, words: &FontAuditWords, model: &FontAuditModel, sent: &mut Vec<Msg>) {
    let format_words = [&words.html, &words.markdown, &words.json, &words.text];
    let formats: Vec<Entry<String>> = EXPORT_FORMATS.iter().zip(format_words).map(|(id, label)| Entry::new(id.to_string(), label.clone())).collect();
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        let mut path = model.export_path.clone();
        let field = TextField::new(words.report_file.clone(), Bind::bound(&mut path)).placeholder(words.report_file.clone()).show(ui);
        if field.events.committed().is_some() && path != model.export_path {
            sent.push(shell("audit.panel.setView", json!({ "exportPath": path })));
        }
        if let Some(picked) = Select::new(words.format.clone(), Bind::given(model.export_format.clone()), &formats).show(ui).events.committed() {
            sent.push(shell("audit.panel.setView", json!({ "exportFormat": picked })));
        }
        let ready = !path.trim().is_empty();
        if Button::new(words.export.clone()).enabled(ready).show(ui).clicked() {
            sent.push(shell("audit.panel.exportReport", json!({ "path": path.trim(), "format": model.export_format })));
        }
    });
}

/// `n` as the region writes it.
fn count(t: &Tongue, n: u64) -> String {
    t.count(usize::try_from(n).unwrap_or(usize::MAX))
}

fn summary(ui: &mut Ui, words: &FontAuditWords, model: &FontAuditModel) {
    let t = Tongue::of(ui);
    let c = model.counts;
    let mut parts = vec![
        words.fail_count.fill(&[("n", &count(&t, c.fail))]),
        words.warn_count.fill(&[("n", &count(&t, c.warn))]),
        words.info_count.fill(&[("n", &count(&t, c.info))]),
        words.passed_count.fill(&[("n", &count(&t, c.passed))]),
        words.skipped_count.fill(&[("n", &count(&t, c.skipped))]),
    ];
    if c.ignored > 0 {
        parts.push(words.ignored_count.fill(&[("n", &count(&t, c.ignored))]));
    }
    if c.errors > 0 {
        parts.push(words.error_count.fill(&[("n", &count(&t, c.errors))]));
    }
    Text::new(parts.join(" · ")).show(ui);
    if model.partial {
        let text = match model.partial_steps {
            Some(s) => words.partial_after.fill(&[("done", &count(&t, s.done)), ("total", &count(&t, s.total))]),
            None => words.partial.as_str().to_string(),
        };
        Text::new(text).show(ui);
    }
    for w in &model.warnings {
        Text::new(plain_text::refusal(&t, w, None)).shade(Shade::Muted).show(ui);
    }
}

fn filters(ui: &mut Ui, words: &FontAuditWords, model: &FontAuditModel, sent: &mut Vec<Msg>) {
    let t = Tongue::of(ui);
    let f = &model.filter;
    let severity_words = [&words.all, &words.warnings_failures, &words.failures];
    let severities: Vec<Entry<String>> = SEVERITIES.iter().zip(severity_words).map(|(id, label)| Entry::new(id.to_string(), label.clone())).collect();
    let by_words = [&words.by_check, &words.by_glyph, &words.by_severity];
    let by: Vec<Entry<String>> = GROUP_BY.iter().zip(by_words).map(|(id, label)| Entry::new(id.to_string(), label.clone())).collect();
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        let mut min = f.min_severity.clone();
        Segmented::new(words.severity.clone(), Bind::bound(&mut min), &severities).show(ui);
        if min != f.min_severity {
            sent.push(shell("audit.filterResults", json!({ "minSeverity": min })));
        }
        let caption = match f.groups.as_slice() {
            [] => words.all_groups.as_str().to_string(),
            [one] => t.name(one).into_owned(),
            more => counted(&t, &words.some_groups, more.len()),
        };
        let opener = Button::new(caption).show(ui);
        let mut entries = vec![Entry::new(String::new(), words.all_groups.clone()).checked(f.groups.is_empty())];
        entries.extend(GROUPS.iter().map(|g| Entry::new(g.to_string(), t.name(g).into_owned()).checked(f.groups.iter().any(|x| x == g))));
        if let Some(picked) = Menu::new(words.groups.clone()).opened_by(&opener, Trigger::Click).pick(ui, &entries).picked {
            let groups: Vec<&str> = if picked.is_empty() {
                Vec::new()
            } else {
                let on = f.groups.contains(&picked);
                GROUPS.iter().copied().filter(|g| if *g == picked { !on } else { f.groups.iter().any(|x| x == g) }).collect()
            };
            sent.push(shell("audit.filterResults", json!({ "groups": groups })));
        }
        if let Some(picked) = Select::new(words.group_by.clone(), Bind::given(f.group_by.clone()), &by).show(ui).events.committed()
            && *picked != f.group_by
        {
            sent.push(shell("audit.filterResults", json!({ "groupBy": picked })));
        }
    });
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        let mut text = f.text.clone();
        TextField::search(words.search.clone(), Bind::bound(&mut text)).placeholder(words.search.clone()).show(ui);
        if text != f.text {
            let text: String = text.chars().take(MAX_TEXT).collect();
            sent.push(shell("audit.filterResults", json!({ "text": text })));
        }
        for (key, label, on) in [
            ("fixableOnly", &words.fixable_only, f.fixable_only),
            ("currentGlyphOnly", &words.current_glyph_only, f.current_glyph_only),
            ("showIgnored", &words.show_ignored, f.show_ignored),
        ] {
            let mut now = on;
            ToggleButton::new(label.clone(), Bind::bound(&mut now)).show(ui);
            if now != on {
                sent.push(shell("audit.filterResults", json!({ key: now })));
            }
        }
    });
}

/// Counts the entries a pass asks for, for the test of a long list.
#[cfg(test)]
pub mod asked {
    use std::cell::Cell;

    thread_local! {
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    pub fn one() {
        ASKED.set(ASKED.get() + 1);
    }

    pub fn take() -> usize {
        ASKED.replace(0)
    }
}

/// The result tree: each group's heading, then its results while it is open.
struct Tree<'a>(&'a AuditList, &'a Tongue);

impl Tree<'_> {
    fn entry(&self, at: usize) -> Option<AuditEntry> {
        #[cfg(test)]
        asked::one();
        self.0.entries.get(at).copied()
    }

    fn heading(&self, at: usize) -> Option<&AuditGroup> {
        self.entry(at).filter(|e| e.row.is_none()).and_then(|e| self.0.group(e))
    }
}

impl DisplayOrder<String> for Tree<'_> {
    fn len(&self) -> usize {
        self.0.entries.len()
    }

    fn key(&self, at: usize) -> String {
        #[cfg(test)]
        asked::one();
        self.0.keys.get(at).cloned().unwrap_or_default()
    }

    fn index_of(&self, key: &String) -> Option<usize> {
        self.0.index.get(key).copied()
    }

    fn depth(&self, at: usize) -> usize {
        self.entry(at).map_or(0, |e| usize::from(e.row.is_some()))
    }

    fn has_children(&self, at: usize) -> bool {
        self.heading(at).is_some()
    }

    fn open(&self, at: usize) -> bool {
        self.heading(at).is_some_and(|g| g.open)
    }

    fn is_section(&self, at: usize) -> bool {
        self.has_children(at)
    }

    fn section_stop(&self, at: usize) -> bool {
        self.has_children(at)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        let entry = self.entry(at)?;
        let message = self.0.row(entry).map(|r| Cow::Owned(plain_text::reason(&self.1, &r.message, None)));
        message.or_else(|| self.0.group(entry).map(|g| if g.by == "check" { self.1.name(&g.name) } else { Cow::Borrowed(g.name.as_str()) }))
    }

    fn revision(&self) -> Option<u64> {
        Some(self.0.number)
    }
}

impl ItemSource<String> for Tree<'_> {
    fn indexed_auto_rows(&self) -> bool {
        self.0.index.len() == self.0.keys.len()
    }
}

fn group_title(words: &FontAuditWords, t: &Tongue, g: &AuditGroup) -> String {
    let name = match (g.by.as_str(), g.name.as_str()) {
        ("glyph", "") => words.font_wide.as_str().to_string(),
        ("severity", "fail") => words.failures.as_str().to_string(),
        ("severity", "warn") => words.warnings.as_str().to_string(),
        ("severity", _) => words.notes.as_str().to_string(),
        ("check", name) => t.name(name).into_owned(),
        (_, name) => name.to_string(),
    };
    words.group_heading.fill(&[("name", &name), ("n", &t.count(g.rows.len()))])
}

fn severity_word(words: &FontAuditWords, severity: &str) -> Label {
    match severity {
        "fail" => words.fail.clone(),
        "warn" => words.warn.clone(),
        _ => words.info.clone(),
    }
}

fn results(ui: &mut Ui, words: &FontAuditWords, model: &FontAuditModel, sent: &mut Vec<Msg>) {
    if model.list.groups.is_empty() {
        Text::new(if model.no_results { words.no_issues.clone() } else { words.no_match.clone() }).shade(Shade::Muted).show(ui);
        return;
    }
    let t = Tongue::of(ui);
    let tree = Tree(&model.list, &t);
    let keys: Vec<String> = model.selected.iter().map(|id| format!("r:{id}")).collect();
    let lead = model.current.as_ref().map(|c| format!("r:{c}"));
    let before = Selection::new(keys, lead.clone(), lead.clone());
    let mut after = before.clone();
    let columns = vec![
        ColumnSpec::new(SEVERITY, words.severity.clone(), ColumnWidth::Fixed(SEVERITY_WIDTH)),
        ColumnSpec::new(PLACE, words.place.clone(), ColumnWidth::Fixed(NAME_WIDTH)),
        ColumnSpec::new(MASTER, words.master.clone(), ColumnWidth::Fixed(NAME_WIDTH)),
        ColumnSpec::new(MESSAGE, words.message.clone(), ColumnWidth::fill(1.0)),
    ];
    let out = List::<String>::new(words.results.clone())
        .tree(true)
        .columns(columns)
        .max_rows(LIST_ROWS)
        .selection(Bind::bound(&mut after))
        .show_items(ui, &tree, &mut |key, icx| {
            let Some(entry) = tree.index_of(key).and_then(|at| tree.entry(at)) else { return ListRow::new(String::new()) };
            let Some(r) = tree.0.row(entry) else {
                return tree
                    .0
                    .group(entry)
                    .map_or_else(|| ListRow::new(String::new()), |g| ListRow::new(group_title(words, &t, g)).section_heading().group(g.open));
            };
            // Many begin with the bare name of a glyph.
            let mut message = plain_text::reason(&t, &r.message, None);
            if r.ignored {
                message = words.ignored_mark.fill(&[("message", &message)]);
            }
            if r.stale {
                message = words.stale_mark.fill(&[("message", &message)]);
            }
            let mut row = ListRow::new(severity_word(words, &r.severity))
                .depth(1)
                .cells(icx.cells())
                .state(icx.row.clone())
                .cell(PLACE, r.place.clone())
                .cell(MASTER, r.master.clone())
                .cell(MESSAGE, message);
            if r.ignored || r.stale {
                row = row.ink(RowInk::Muted);
            }
            row
        });
    if after.items != before.items || after.lead != before.lead {
        let ids: Vec<&str> = after.items.iter().filter_map(|k| k.strip_prefix("r:")).collect();
        let current = after.lead.as_deref().and_then(|k| k.strip_prefix("r:")).map_or(Value::Null, |c| json!(c));
        sent.push(shell("audit.panel.setView", json!({ "selected": ids, "current": current })));
    }
    for event in &out.events {
        match event {
            CollectionEvent::Open(change) => {
                if let Some(group) = change.key.strip_prefix("g:") {
                    sent.push(shell("audit.panel.setView", json!({ "groupOpen": { "group": group, "open": change.open } })));
                }
            }
            CollectionEvent::Activate(key) => {
                if let Some(id) = key.strip_prefix("r:") {
                    sent.push(shell("audit.revealIssue", json!({ "result": id })));
                }
            }
            _ => {}
        }
    }
}

/// One part of where a result is: `glyph A`.
fn location_text(words: &FontAuditWords, kind: &str, value: &str) -> String {
    let value = [("value", value)];
    match kind {
        "glyph" => words.loc_glyph.fill(&value),
        "master" => words.loc_master.fill(&value),
        "layer" => words.loc_layer.fill(&value),
        "table" => words.loc_table.fill(&value),
        "field" => words.loc_field.fill(&value),
        "instance" => words.loc_instance.fill(&value),
        "sourceField" => words.loc_source_field.fill(&value),
        _ => words.loc_fonts.fill(&value),
    }
}

fn details(ui: &mut Ui, words: &FontAuditWords, model: &FontAuditModel) {
    let Some(d) = &model.detail else { return };
    let t = Tongue::of(ui);
    Text::new(t.name(&d.label).into_owned()).show(ui);
    if !d.description.is_empty() {
        Text::new(plain_text::refusal(&t, &d.description, None)).shade(Shade::Muted).show(ui);
    }
    let place: Vec<String> = d.location.iter().map(|p| location_text(words, &p.kind, &p.value)).collect();
    if !place.is_empty() {
        Text::new(place.join(", ")).show(ui);
    }
    if !d.data.is_empty() {
        Text::new(d.data.clone()).shade(Shade::Muted).show(ui);
    }
    let fix = if d.fixable {
        let what = t.message(&d.fix);
        let what = if d.fix.is_empty() { words.automatic_fix.as_str() } else { &*what };
        let kind = if d.safe { words.safe.as_str() } else { words.changes_design.as_str() };
        words.fix_line.fill(&[("what", what), ("kind", kind)])
    } else {
        words.no_fix.as_str().to_string()
    };
    Text::new(fix).shade(Shade::Muted).show(ui);
    if d.previewed {
        Text::new(words.fix_preview.fill(&[("n", &t.count(d.preview_count))])).show(ui);
        if d.planned.is_empty() {
            Text::new(words.nothing_changes.clone()).shade(Shade::Muted).show(ui);
        }
        for line in &d.planned {
            Text::new(plain_text::refusal(&t, line, None)).show(ui);
        }
        for line in &d.skipped {
            Text::new(words.skipped_step.fill(&[("why", &plain_text::reason(&t, line, None))])).shade(Shade::Muted).show(ui);
        }
    }
}

fn buttons(ui: &mut Ui, words: &FontAuditWords, model: &FontAuditModel, sent: &mut Vec<Msg>) {
    let editable = model.blocked.is_empty();
    let why = match model.blocked.as_str() {
        "partial" => Some(&words.why_partial),
        "files" => Some(&words.why_files),
        "inactive" => Some(&words.why_inactive),
        "changed" => Some(&words.why_changed),
        _ => None,
    };
    let tip = |label: &Label| why.unwrap_or(label).clone();
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        if Button::new(words.preview_fix.clone())
            .tooltip(tip(&words.preview_fix_tip))
            .enabled(editable && !model.fixable.is_empty())
            .show(ui)
            .clicked()
        {
            sent.push(shell("audit.panel.previewFix", json!({ "results": model.fixable })));
        }
        if model.preview && Button::new(words.apply.clone()).tooltip(tip(&words.apply_tip)).enabled(editable).show(ui).clicked() {
            sent.push(shell("audit.panel.fix", json!({ "preview": true })));
        }
        if Button::new(words.fix.clone()).tooltip(tip(&words.fix_tip)).enabled(editable && !model.fixable.is_empty()).show(ui).clicked() {
            sent.push(shell("audit.panel.fix", json!({ "results": model.fixable, "safeOnly": false })));
        }
        if Button::new(words.fix_all_safe.clone())
            .tooltip(tip(&words.fix_all_safe_tip))
            .enabled(editable && !model.list.safe.is_empty())
            .show(ui)
            .clicked()
        {
            sent.push(shell("audit.panel.fix", json!({ "results": model.list.safe, "safeOnly": true })));
        }
    });
    let _ = Row::new().fill_width().show(ui, |ui, _| {
        let mut reason = model.reason.clone();
        let field = TextField::new(words.reason.clone(), Bind::bound(&mut reason)).placeholder(words.reason.clone()).show(ui);
        if field.events.committed().is_some() && reason != model.reason {
            sent.push(shell("audit.panel.setView", json!({ "reason": reason })));
        }
        if Button::new(words.ignore.clone()).tooltip(tip(&words.ignore_tip)).enabled(editable && !model.to_ignore.is_empty()).show(ui).clicked() {
            sent.push(shell("audit.panel.ignore", json!({ "results": model.to_ignore, "reason": reason })));
        }
        if model.filter.show_ignored
            && Button::new(words.unignore.clone())
                .tooltip(words.unignore_tip.clone())
                .enabled(model.kept && !model.ignored.is_empty())
                .show(ui)
                .clicked()
        {
            sent.push(shell("audit.panel.unignore", json!({ "results": model.ignored })));
        }
        if Button::new(words.previous.clone()).tooltip(words.previous_tip.clone()).show(ui).clicked() {
            sent.push(shell("audit.previousIssue", json!({})));
        }
        if Button::new(words.next.clone()).tooltip(words.next_tip.clone()).show(ui).clicked() {
            sent.push(shell("audit.nextIssue", json!({})));
        }
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use craft::ui::testing::Fixture;

    use super::*;
    use crate::app::models::font_audit::{AuditRow, Counts};

    fn list(groups: Vec<AuditGroup>) -> Arc<AuditList> {
        Arc::new(AuditList::new(groups, Vec::new()))
    }

    fn model() -> FontAuditModel {
        let row = |id: &str, severity: &str, place: &str| AuditRow {
            id: id.into(),
            severity: severity.into(),
            place: place.into(),
            master: "Regular".into(),
            message: format!("{id} message"),
            ignored: false,
            stale: false,
        };
        FontAuditModel {
            target: "font".into(),
            default_profile: "universal".into(),
            has_run: true,
            counts: Counts { fail: 1, warn: 1, ..Counts::default() },
            filter: crate::shell::font_audit::run::Filter::default(),
            list: list(vec![AuditGroup {
                key: "check:check.outlines.openPath".into(),
                by: "check".into(),
                name: "Open paths".into(),
                open: true,
                rows: vec![row("r1", "fail", "B"), row("r2", "warn", "A")],
            }]),
            selected: vec!["r1".into()],
            current: Some("r1".into()),
            fixable: vec!["r1".into()],
            to_ignore: vec!["r1".into()],
            kept: true,
            export_format: "html".into(),
            ..FontAuditModel::default()
        }
    }

    #[test]
    fn the_buttons_post_the_panel_commands_on_the_selected_results() {
        let model = Tracked::new(model());
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, Props { model: &model, sent: &mut sent });
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        let fix = fixture.by_label("Fix").expect("the Fix button");
        fixture.click(&fix).settle();
        let run = fixture.by_label("Run").expect("the Run button");
        fixture.click(&run).settle();
        let next = fixture.by_label("Next").expect("the Next button");
        fixture.click(&next).settle();
        assert_eq!(
            *posted.borrow(),
            vec![
                shell("audit.panel.fix", json!({ "results": ["r1"], "safeOnly": false })),
                shell("audit.panel.run", json!({ "inSteps": true })),
                shell("audit.nextIssue", json!({})),
            ]
        );
    }

    /// Options makes the chosen profile the font's default, and opens Check Outlines.
    #[test]
    fn the_options_menu_sets_the_default_profile() {
        let model = Tracked::new(FontAuditModel { profile: Some("strict".into()), ..model() });
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, Props { model: &model, sent: &mut sent });
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        for item in ["Make This Profile the Font's Default", "Check Outlines…"] {
            let options = fixture.by_label("Options").expect("the Options button");
            fixture.click(&options).settle();
            let row = fixture.by_label(item).expect("the menu item");
            fixture.click(&row).settle();
        }
        assert_eq!(
            *posted.borrow(),
            vec![
                Msg::run("audit.profile.setDefault", json!({ "profile": "strict", "target": "document" })),
                shell("dialog.open", json!({ "command": "audit.checkOutlines" })),
            ]
        );
    }

    #[test]
    fn a_partial_run_turns_fix_and_ignore_off() {
        let mut m = model();
        m.blocked = "partial".into();
        m.partial = true;
        let model = Tracked::new(m);
        let posted = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&posted);
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, Props { model: &model, sent: &mut sent });
            seen.borrow_mut().extend(sent);
        });
        fixture.settle();
        for label in ["Fix", "Ignore"] {
            let button = fixture.by_label(label).expect("the button");
            fixture.click(&button).settle();
        }
        assert!(posted.borrow().is_empty(), "{:?}", posted.borrow());
    }

    /// Of 6,000 results only those that show are laid out, in the first pass and in every later one.
    #[test]
    fn a_long_list_costs_what_shows() {
        let row = |i: usize| AuditRow {
            id: format!("r{i}"),
            severity: "warn".into(),
            place: "A".into(),
            message: format!("message {i}"),
            ..AuditRow::default()
        };
        let group = |g: usize| AuditGroup {
            key: format!("check:{g}"),
            by: "check".into(),
            name: format!("Check {g}"),
            open: true,
            rows: (g * 1_000..(g + 1) * 1_000).map(row).collect(),
        };
        let model = Tracked::new(FontAuditModel { list: list((0..6).map(group).collect()), selected: vec!["r5999".into()], ..model() });
        let mut fixture = Fixture::new(move |ui| {
            let mut sent = Vec::new();
            show(ui, Props { model: &model, sent: &mut sent });
        });
        fixture.settle();
        asked::take();
        fixture.settle();
        let again = asked::take();
        assert!(again < 6_000, "a pass asked for {again} entries");
    }
}
